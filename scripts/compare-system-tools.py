#!/usr/bin/env python3
"""Compares what TMOP reads with what the system's own tools say on the same machine (#246).

    python3 scripts/compare-system-tools.py target/release/TMOP [--seconds 45] [--report report.md]

Made for the nightly CI run (.github/workflows/nightly-system-tools.yml) and its English runners;
Python's standard library is all it needs. It keeps the machine evenly busy (half the processors, a
slow writer, a slow download) and for that time starts `TMOP --dump --json` again and again, next to
typeperf on Windows, vmstat, free, ip, ps and df on Linux, top, iostat, vm_stat, netstat and ps on
macOS. Two programs never read at the same moment, so it compares the MEDIANS of both series, within
the tolerances in CHECKS, and measures a second time when something is off: only what is off both
times counts.

Exit code: 0 nothing large and persistent, 1 a difference, 2 the comparison could not be made.
The parsers and the comparison are checked by scripts/test-compare-system-tools.py.
"""
import argparse
import csv
import json
import os
import re
import statistics
import subprocess
import sys
import tempfile
import threading
import time
import urllib.request

PCT, BYTES, RATE, COUNT, SECONDS = "%", "bytes", "B/s", "", "s"
MIB = 1 << 20

# name: (path in the JSON document, unit, absolute tolerance, tolerance as a share of the tool's value).
# The larger of the two tolerances holds. They are wide on purpose: this looks for a wrong unit, a
# factor, a device counted twice or a counter that stands still, not for the last percent.
CHECKS = {
    "Logical processors": ("cpu.logical_processors", COUNT, 0, 0),
    "CPU usage": ("cpu.usage_pct", PCT, 12, 0),
    "CPU kernel time": ("cpu.kernel_pct", PCT, 10, 0),
    "Memory installed": ("memory.total_bytes", BYTES, 0, 0.01),
    "Memory available": ("memory.available_bytes", BYTES, 256 * MIB, 0.05),
    "Memory used": ("memory.used_bytes", BYTES, 256 * MIB, 0.1),
    "Commit charge": ("memory.commit_used_bytes", BYTES, 256 * MIB, 0.1),
    "Commit limit": ("memory.commit_limit_bytes", BYTES, 0, 0.02),
    "Swap size": ("memory.swap_total_bytes", BYTES, 16 * MIB, 0.01),
    "Swap used": ("memory.swap_used_bytes", BYTES, 128 * MIB, 0.1),
    "Disk reads": ("disks.read_bytes_per_s", RATE, 2 * MIB, 0.35),
    "Disk writes": ("disks.write_bytes_per_s", RATE, 2 * MIB, 0.35),
    "Disk reads and writes": ("disks.read_bytes_per_s+disks.write_bytes_per_s", RATE, 2 * MIB, 0.35),
    "Disk active time": ("disks.active_pct", PCT, 15, 0),
    "Volumes, size": ("disks.drives[].total_bytes", BYTES, 0, 0.02),
    "Volumes, used": ("disks.drives[].used_bytes", BYTES, 256 * MIB, 0.05),
    "Network received": ("network.rx_bytes_per_s", RATE, 256 * 1024, 0.35),
    "Network sent": ("network.tx_bytes_per_s", RATE, 256 * 1024, 0.35),
    "Processes": ("system.process_count", COUNT, 15, 0.05),
    "Threads": ("system.thread_count", COUNT, 50, 0.1),
    "Handles": ("system.handle_count", COUNT, 500, 0.1),
    "Uptime": ("system.uptime_seconds", SECONDS, 30, 0),
}


# --- TMOP's document -----------------------------------------------------------------------------


def figure(node):
    """The number of a `{"reading": ..., "value": ...}`, None without a reading."""
    value = node.get("value") if isinstance(node, dict) else None
    return value if isinstance(value, (int, float)) and not isinstance(value, bool) else None


def reading(doc, path):
    """The figure at `path`; `a+b` adds two, `list[].field` adds a field over a list's entries that
    have it. None when there is nothing to add."""
    if "+" in path:
        parts = [reading(doc, p) for p in path.split("+")]
        return None if None in parts else sum(parts)
    if "[]." in path:
        head, field = path.split("[].")
        for key in head.split("."):
            doc = doc[key]
        found = [v for v in (figure(e[field]) for e in doc["value"] or []) if v is not None]
        return sum(found) if found else None
    for key in path.split("."):
        doc = doc[key]
    return figure(doc)


# --- The tools' output ---------------------------------------------------------------------------


def parse_typeperf(text):
    """{counter path without the computer name, lower case: [values]}; empty cells are left out."""
    rows = [r for r in csv.reader(text.splitlines()) if len(r) > 1]
    names = [re.sub(r"^\\\\[^\\]+", "", n).lower() for n in rows[0]]
    out = {n: [] for n in names[1:]}
    for row in rows[1:]:
        for name, cell in zip(names[1:], row[1:]):
            try:
                out[name].append(float(cell))
            except ValueError:
                pass
    return out


def busiest(counters, prefix, suffix):
    """The series with the largest sum among the instances `prefix(...)suffix`: the adapter in use."""
    found = [v for n, v in counters.items() if n.startswith(prefix) and n.endswith(suffix) and v]
    return max(found, key=sum, default=[])


def parse_vmstat(text):
    """Series of `vmstat -n 1 <count>` by column name, without the first row (averages since boot)."""
    lines = [line.split() for line in text.splitlines()]
    names = next(line for line in lines if line[:1] == ["r"])
    rows = [line for line in lines if line and line[0].isdigit()][1:]
    return {n: [float(r[i]) for r in rows] for i, n in enumerate(names)}


def parse_free(text):
    """`free -b`: total and available memory, total and used swap."""
    rows = {line.split(":")[0]: line.split()[1:] for line in text.splitlines() if ":" in line}
    return {
        "Memory installed": int(rows["Mem"][0]),
        "Memory available": int(rows["Mem"][5]),
        "Swap size": int(rows["Swap"][0]),
        "Swap used": int(rows["Swap"][1]),
    }


def parse_df(text):
    """`df -B1 --output=source,size,avail`: size and used (size - available, as TMOP counts it) of the
    file systems on a block device, each device once, loop devices left out."""
    seen = {}
    for line in text.splitlines():
        cells = line.split()
        if len(cells) == 3 and cells[0].startswith("/dev/") and not cells[0].startswith("/dev/loop"):
            seen[cells[0]] = (int(cells[1]), int(cells[2]))
    return {"Volumes, size": sum(s for s, _ in seen.values()), "Volumes, used": sum(s - a for s, a in seen.values())}


def parse_top(text):
    """Series of macOS `top -l <count> -s 1 -n 0`, without the first sample (since boot)."""
    cpu = re.findall(r"^CPU usage: ([\d.]+)% user, ([\d.]+)% sys", text, re.M)[1:]
    procs = re.findall(r"^Processes: (\d+) total.*?(\d+) threads", text, re.M)[1:]
    return {
        "CPU usage": [float(u) + float(s) for u, s in cpu],
        "CPU kernel time": [float(s) for _, s in cpu],
        "Processes": [int(p) for p, _ in procs],
        "Threads": [int(t) for _, t in procs],
    }


def parse_iostat(text):
    """Bytes/s over all disks of macOS `iostat -d -w 1 -c <count>` (KB/t, tps, MB/s for each disk),
    without the first sample (since boot)."""
    rows = [line.split() for line in text.splitlines()]
    rows = [r for r in rows if r and all(re.fullmatch(r"[\d.]+", c) for c in r)]
    return [sum(float(v) for v in r[2::3]) * MIB for r in rows[1:]]


def parse_vm_stat(text):
    """Bytes in use as Activity Monitor counts them: app memory, wired and compressed."""
    page = int(re.search(r"page size of (\d+) bytes", text).group(1))
    pages = {k.strip('" '): int(v) for k, v in re.findall(r"^(.+?):\s+(\d+)\.?$", text, re.M)}
    return page * (pages["Anonymous pages"] - pages["Pages purgeable"] + pages["Pages wired down"] + pages["Pages occupied by compressor"])


def parse_swapusage(text):
    """`sysctl -n vm.swapusage` ("total = 1024.00M  used = 12.50M ..."): size and used."""
    found = dict(re.findall(r"(\w+) = ([\d.]+)M", text))
    return {"Swap size": float(found["total"]) * MIB, "Swap used": float(found["used"]) * MIB}


def parse_netstat(text, interface):
    """(received, sent) bytes of `interface` in `netstat -ibn`; its link line has no IP address. The
    columns are counted from the right, as an interface may have no address."""
    for line in text.splitlines():
        cells = line.split()
        if len(cells) > 7 and cells[0].rstrip("*") == interface and cells[2].startswith("<Link"):
            return int(cells[-5]), int(cells[-2])
    return None


def parse_ip(text, interface):
    """(received, sent) bytes of `interface` in `ip -j -s link`."""
    for link in json.loads(text):
        if link["ifname"] == interface:
            stats = link.get("stats64") or link["stats"]
            return stats["rx"]["bytes"], stats["tx"]["bytes"]
    return None


def rates(marks):
    """Per-second rates between neighbouring (time, counter) marks."""
    return [(b - a) / (t2 - t1) for (t1, a), (t2, b) in zip(marks, marks[1:]) if t2 > t1]


# --- The comparison ------------------------------------------------------------------------------


def compare(tmop, tools):
    """One row per check the tools gave a value for: (name, TMOP's median or None, the tools' median,
    tolerance, off?). `tmop` holds None for a run without a reading; a figure the tool has and TMOP
    lacks in most of its runs is off."""
    rows = []
    for name, (_, _, absolute, share) in CHECKS.items():
        if not tools.get(name):
            continue
        reference = statistics.median(tools[name])
        tolerance = max(absolute, share * abs(reference))
        runs = tmop.get(name, [])
        known = [v for v in runs if v is not None]
        value = statistics.median(known) if known and 2 * len(known) > len(runs) else None
        rows.append((name, value, reference, tolerance, value is None or abs(value - reference) > tolerance))
    return rows


def persistent(first, second):
    """The names off in both measurements."""
    off = {row[0] for row in first if row[4]}
    return [row[0] for row in second if row[4] and row[0] in off]


def shown(value, unit):
    if value is None:
        return "no reading"
    if unit in (BYTES, RATE):
        return f"{value / MIB:,.1f} MiB" + ("/s" if unit == RATE else "")
    if unit == PCT:
        return f"{value:.1f} %"
    return f"{value:,.0f} {unit}".strip()


def table(rows):
    lines = ["| Value | TMOP | System tool | Difference | Tolerance | |", "|---|--:|--:|--:|--:|---|"]
    for name, value, reference, tolerance, off in rows:
        unit = CHECKS[name][1]
        difference = "" if value is None else shown(value - reference, unit)
        lines.append(f"| {name} | {shown(value, unit)} | {shown(reference, unit)} | {difference} | {shown(tolerance, unit)} | {'**off**' if off else 'ok'} |")
    return "\n".join(lines)


def report(platform, measurements, off, seconds):
    """The Markdown text for the job summary and the issue."""
    if off:
        verdict = f"Off in both measurements: **{', '.join(off)}**."
    elif len(measurements) > 1:
        verdict = "Something was off in the first measurement, but nothing in both."
    else:
        verdict = "Every value is within its tolerance."
    text = [f"### {platform}", "", verdict, "", f"Medians of {seconds} seconds under an even load."]
    for i, rows in enumerate(measurements, 1):
        text += ["", f"Measurement {i}:", "", table(rows)] if len(measurements) > 1 else ["", table(rows)]
    return "\n".join(text) + "\n"


# --- Measuring -----------------------------------------------------------------------------------


def run(*args, timeout=120):
    """The output of a command, in the C locale; an error when it fails."""
    done = subprocess.run(args, capture_output=True, timeout=timeout, env={**os.environ, "LC_ALL": "C"}, check=False)
    if done.returncode != 0:
        raise RuntimeError(f"{args[0]} exited with {done.returncode}: {done.stderr.decode(errors='replace')[:500]}")
    return done.stdout.decode("utf-8", errors="replace")


def count_lines(text):
    return sum(1 for line in text.splitlines() if line.strip())


class Linux:
    name = "Linux"

    def __init__(self, seconds):
        self.streams = {"vmstat": ["vmstat", "-n", "1", str(seconds)]}
        self.interface = re.search(r"\bdev (\S+)", run("ip", "route", "show", "default")).group(1)
        self.fixed = {"Logical processors": int(run("nproc", "--all"))}

    def probe(self):
        with open("/proc/meminfo", encoding="ascii") as f:
            meminfo = dict(re.findall(r"^(\w+):\s+(\d+) kB", f.read(), re.M))
        with open("/proc/uptime", encoding="ascii") as f:
            uptime = float(f.read().split()[0])
        return {
            **parse_free(run("free", "-b")),
            **parse_df(run("df", "-B1", "--output=source,size,avail")),
            "Commit charge": int(meminfo["Committed_AS"]) * 1024,
            "Commit limit": int(meminfo["CommitLimit"]) * 1024,
            "Processes": count_lines(run("ps", "-e", "--no-headers")),
            "Threads": count_lines(run("ps", "-eL", "--no-headers")),
            "Uptime": uptime,
        }

    def network(self):
        return parse_ip(run("ip", "-j", "-s", "link"), self.interface)

    def series(self, outputs):
        v = parse_vmstat(outputs["vmstat"])
        # TMOP counts stolen time as kernel time and waiting for the disk as idle; bi and bo are KiB.
        return {
            "CPU usage": [100 - i - w for i, w in zip(v["id"], v["wa"])],
            "CPU kernel time": [s + t for s, t in zip(v["sy"], v["st"])],
            "Disk reads": [b * 1024 for b in v["bi"]],
            "Disk writes": [b * 1024 for b in v["bo"]],
        }


class MacOS:
    name = "macOS"

    def __init__(self, seconds):
        self.streams = {
            "top": ["top", "-l", str(seconds), "-s", "1", "-n", "0"],
            "iostat": ["iostat", "-d", "-w", "1", "-c", str(seconds)],
        }
        self.interface = re.search(r"interface: (\S+)", run("route", "-n", "get", "default")).group(1)
        self.installed = int(run("sysctl", "-n", "hw.memsize"))
        self.booted = int(re.search(r"sec = (\d+)", run("sysctl", "-n", "kern.boottime")).group(1))
        self.fixed = {"Logical processors": int(run("sysctl", "-n", "hw.logicalcpu")), "Memory installed": self.installed}

    def probe(self):
        used = parse_vm_stat(run("vm_stat"))
        return {
            **parse_swapusage(run("sysctl", "-n", "vm.swapusage")),
            "Memory used": used,
            "Memory available": self.installed - used,
            "Uptime": time.time() - self.booted,
        }

    def network(self):
        return parse_netstat(run("netstat", "-ibn"), self.interface)

    def series(self, outputs):
        return {**parse_top(outputs["top"]), "Disk reads and writes": parse_iostat(outputs["iostat"])}


class Windows:
    name = "Windows"
    COUNTERS = {
        "CPU usage": r"\Processor(_Total)\% Processor Time",
        "CPU kernel time": r"\Processor(_Total)\% Privileged Time",
        "Memory available": r"\Memory\Available Bytes",
        "Commit charge": r"\Memory\Committed Bytes",
        "Commit limit": r"\Memory\Commit Limit",
        "Disk reads": r"\PhysicalDisk(_Total)\Disk Read Bytes/sec",
        "Disk writes": r"\PhysicalDisk(_Total)\Disk Write Bytes/sec",
        "Disk idle time": r"\PhysicalDisk(_Total)\% Idle Time",
        "Processes": r"\System\Processes",
        "Threads": r"\System\Threads",
        "Handles": r"\Process(_Total)\Handle Count",
        "Uptime": r"\System\System Up Time",
    }
    ADAPTERS = [r"\Network Interface(*)\Bytes Received/sec", r"\Network Interface(*)\Bytes Sent/sec"]

    def __init__(self, seconds):
        self.streams = {"typeperf": ["typeperf", *self.COUNTERS.values(), *self.ADAPTERS, "-si", "1", "-sc", str(seconds)]}
        # Local disks with a letter; size and free space as Windows gives them.
        facts = json.loads(run("powershell", "-NoProfile", "-NonInteractive", "-Command", """
            $d = Get-CimInstance Win32_LogicalDisk -Filter 'DriveType=3 and Size>0'
            @{ cpus = (Get-CimInstance Win32_ComputerSystem).NumberOfLogicalProcessors
               memory = (Get-CimInstance Win32_OperatingSystem).TotalVisibleMemorySize * 1KB
               size = ($d | Measure-Object Size -Sum).Sum
               free = ($d | Measure-Object FreeSpace -Sum).Sum } | ConvertTo-Json"""))
        self.fixed = {
            "Logical processors": facts["cpus"],
            "Memory installed": facts["memory"],
            "Volumes, size": facts["size"],
            "Volumes, used": facts["size"] - facts["free"],
        }

    def probe(self):
        return {}

    def network(self):
        return None

    def series(self, outputs):
        counters = parse_typeperf(outputs["typeperf"])
        out = {name: counters.get(path.lower(), []) for name, path in self.COUNTERS.items()}
        out["Disk active time"] = [100 - min(idle, 100) for idle in out.pop("Disk idle time")]
        out["Network received"] = busiest(counters, r"\network interface(", r")\bytes received/sec")
        out["Network sent"] = busiest(counters, r"\network interface(", r")\bytes sent/sec")
        return out


# An even load, so that two programs that look at different seconds see the same.


def busy(stop):
    """A processor at work. A process of its own: threads of Python share one processor."""
    while time.monotonic() < stop:
        sum(range(10000))


def write(stop, folder):
    """About 16 MiB/s to the disk, a part every quarter of a second."""
    block = os.urandom(4 * MIB)
    with open(os.path.join(folder, "load.bin"), "wb", buffering=0) as f:
        while time.monotonic() < stop:
            began = time.monotonic()
            f.seek(0)
            f.write(block)
            os.fsync(f.fileno())
            time.sleep(max(0, began + 0.25 - time.monotonic()))


def download(stop, url):
    """About 4 MiB/s from `url`. Without the network the load is missing, which is no failure: both
    sides then show next to nothing."""
    while time.monotonic() < stop:
        try:
            with urllib.request.urlopen(url, timeout=20) as response:
                while time.monotonic() < stop:
                    began = time.monotonic()
                    if not response.read(MIB // 2):
                        break
                    time.sleep(max(0, began + 0.125 - time.monotonic()))
        except OSError as e:
            print(f"download: {e}", file=sys.stderr)
            time.sleep(5)


def measure(program, tools, seconds, url, folder):
    """Runs TMOP and the tools side by side for `seconds`: (TMOP's series, the tools' series)."""
    stop = time.monotonic() + seconds + 5
    half = max(1, (os.cpu_count() or 2) // 2)
    load = [subprocess.Popen([sys.executable, os.path.abspath(__file__), "--busy", str(seconds + 5)]) for _ in range(half)]
    threading.Thread(target=write, args=(stop, folder), daemon=True).start()
    if url:
        threading.Thread(target=download, args=(stop, url), daemon=True).start()
    outputs, streams = {}, []
    try:
        time.sleep(4)  # the load settles
        for name, args in tools.streams.items():
            def read(name=name, args=args):
                outputs[name] = run(*args, timeout=seconds * 3)

            streams.append(threading.Thread(target=read, daemon=True))
            streams[-1].start()
        ours = {name: [] for name in CHECKS}
        theirs = {name: [value] for name, value in tools.fixed.items()}
        received, sent = [], []
        end = time.monotonic() + seconds - 2
        while time.monotonic() < end:
            doc = json.loads(run(program, "--dump", "--json", "--json-level=numbers"))
            for name, check in CHECKS.items():
                ours[name].append(reading(doc, check[0]))
            for name, value in tools.probe().items():
                theirs.setdefault(name, []).append(value)
            counters, now = tools.network(), time.monotonic()
            if counters:
                received.append((now, counters[0]))
                sent.append((now, counters[1]))
            time.sleep(1)
        for stream in streams:
            stream.join(seconds * 3)
        missing = set(tools.streams) - set(outputs)
        if missing:
            raise RuntimeError(f"no output from {', '.join(sorted(missing))}")
        theirs.update(tools.series(outputs))
        if received:
            theirs["Network received"], theirs["Network sent"] = rates(received), rates(sent)
        print(f"{len(ours['Uptime'])} runs of TMOP")
        return ours, theirs
    finally:
        for process in load:
            process.kill()
            process.wait()


def main():
    parser = argparse.ArgumentParser(description="Compares TMOP's readings with the system's own tools.")
    parser.add_argument("program", nargs="?")
    parser.add_argument("--seconds", type=int, default=45)
    parser.add_argument("--report", help="write the Markdown report here")
    parser.add_argument("--url", default="", help="a large file to download slowly as network load")
    parser.add_argument("--busy", type=float, help=argparse.SUPPRESS)
    args = parser.parse_args()
    if args.busy:
        busy(time.monotonic() + args.busy)
        return 0
    if not args.program:
        parser.error("which program?")
    kind = {"linux": Linux, "darwin": MacOS, "win32": Windows}[sys.platform]
    off, measurements = [], []
    try:
        tools = kind(args.seconds)
        with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as folder:
            for _ in range(2):
                ours, theirs = measure(os.path.abspath(args.program), tools, args.seconds, args.url, folder)
                absent = [name for name, values in theirs.items() if not values]
                if absent:
                    raise RuntimeError(f"the tools gave no value for {', '.join(absent)}")
                measurements.append(compare(ours, theirs))
                if not any(row[4] for row in measurements[-1]):
                    break
        off = persistent(*measurements) if len(measurements) == 2 else []
        text, code = report(kind.name, measurements, off, args.seconds), 1 if off else 0
    except Exception as e:  # noqa: BLE001 - any failure ends up in the report
        text, code = f"### {kind.name}\n\nThe comparison could not be made: `{type(e).__name__}: {e}`\n", 2
    print(text)
    if args.report:
        with open(args.report, "w", encoding="utf-8", newline="\n") as f:
            f.write(text)
    return code


if __name__ == "__main__":
    sys.stdout.reconfigure(encoding="utf-8")
    sys.exit(main())
