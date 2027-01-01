#!/usr/bin/env python3
"""Checks scripts/compare-system-tools.py on sample output of the tools and made-up series (#246)."""
import importlib.util
import os
import unittest

sys_path = os.path.join(os.path.dirname(os.path.abspath(__file__)), "compare-system-tools.py")
spec = importlib.util.spec_from_file_location("compare_system_tools", sys_path)
c = importlib.util.module_from_spec(spec)
spec.loader.exec_module(c)

MIB = 1 << 20


def measured(value):
    return {"reading": "measured", "value": value}


class Document(unittest.TestCase):
    DOC = {
        "cpu": {"usage_pct": measured(12.5), "clock_mhz": {"reading": "not readable", "value": None}},
        "disks": {
            "read_bytes_per_s": measured(10.0),
            "write_bytes_per_s": measured(5.0),
            "drives": measured([{"total_bytes": measured(100)}, {"total_bytes": {"reading": "not readable", "value": None}}, {"total_bytes": measured(20)}]),
        },
    }

    def test_paths(self):
        self.assertEqual(c.reading(self.DOC, "cpu.usage_pct"), 12.5)
        self.assertIsNone(c.reading(self.DOC, "cpu.clock_mhz"))
        self.assertEqual(c.reading(self.DOC, "disks.read_bytes_per_s+disks.write_bytes_per_s"), 15)
        self.assertIsNone(c.reading(self.DOC, "disks.read_bytes_per_s+cpu.clock_mhz"))
        self.assertEqual(c.reading(self.DOC, "disks.drives[].total_bytes"), 120)

    def test_every_check_names_a_field_of_the_document(self):
        fields = os.path.join(os.path.dirname(sys_path), "..", "src", "snapshot_fields.txt")
        with open(fields, encoding="utf-8") as f:
            known = set(f.read().split())
        for name, (path, *_) in c.CHECKS.items():
            for part in path.split("+"):
                self.assertIn(part.replace("[]", ".value[]") + ".value", known, name)


class Tools(unittest.TestCase):
    def test_typeperf(self):
        text = (
            '\n"(PDH-CSV 4.0)","\\\\HOST\\Processor(_Total)\\% Processor Time","\\\\HOST\\Network Interface(A)\\Bytes Received/sec","\\\\HOST\\Network Interface(B)\\Bytes Received/sec"\n'
            '"01/01/2027 03:17:01.000"," ","1.000000","50.000000"\n'
            '"01/01/2027 03:17:02.000","51.500000","2.000000","70.000000"\n'
            "\nExiting, please wait...\nThe command completed successfully.\n"
        )
        found = c.parse_typeperf(text)
        self.assertEqual(found[r"\processor(_total)\% processor time"], [51.5])
        self.assertEqual(c.busiest(found, r"\network interface(", r")\bytes received/sec"), [50, 70])
        self.assertEqual(c.busiest(found, r"\network interface(", r")\bytes sent/sec"), [])

    def test_vmstat(self):
        text = (
            "procs -----------memory---------- ---swap-- -----io---- -system-- ------cpu-----\n"
            " r  b   swpd   free   buff  cache   si   so    bi    bo   in   cs us sy id wa st\n"
            " 1  0      0 100000  20000 300000    0    0   999   999    1    1 99  0  1  0  0\n"
            " 2  0      0 100000  20000 300000    0    0     0 16384  100  200 50  3 45  1  1\n"
        )
        v = c.parse_vmstat(text)
        self.assertEqual((v["bo"], v["id"], v["st"]), ([16384], [45], [1]))

    def test_free(self):
        text = (
            "               total        used        free      shared  buff/cache   available\n"
            "Mem:     16000000000  1000000000  9000000000    40000000  6000000000 14000000000\n"
            "Swap:     4000000000        4096  3999995904\n"
        )
        self.assertEqual(c.parse_free(text), {"Memory installed": 16000000000, "Memory available": 14000000000, "Swap size": 4000000000, "Swap used": 4096})

    def test_df(self):
        text = (
            "Filesystem       1B-blocks       Avail\n"
            "/dev/root       1000  400\n"
            "tmpfs           9999  9999\n"
            "/dev/loop0      50  0\n"
            "/dev/sda15      100  90\n"
            "/dev/root       1000  400\n"
        )
        self.assertEqual(c.parse_df(text), {"Volumes, size": 1100, "Volumes, used": 610})

    def test_top(self):
        sample = "Processes: {} total, 2 running, 400 sleeping, {} threads \n2027/01/01 03:17:01\nLoad Avg: 2.0, 2.0, 2.0 \nCPU usage: {}% user, {}% sys, 50.0% idle \n"
        found = c.parse_top(sample.format(1, 1, 1.0, 1.0) + "\n" + sample.format(402, 1999, 30.25, 4.5))
        self.assertEqual(found, {"CPU usage": [34.75], "CPU kernel time": [4.5], "Processes": [402], "Threads": [1999]})

    def test_iostat(self):
        text = (
            "              disk0               disk4 \n"
            "    KB/t  tps  MB/s     KB/t  tps  MB/s \n"
            "   20.00  100  9.99    10.00    1  9.99 \n"
            "  512.00   32 16.00    10.00    1  0.50 \n"
        )
        self.assertEqual(c.parse_iostat(text), [16.5 * MIB])

    def test_vm_stat(self):
        text = (
            "Mach Virtual Memory Statistics: (page size of 16384 bytes)\n"
            "Pages free:                                1000.\n"
            "Pages wired down:                           100.\n"
            "Pages purgeable:                             50.\n"
            '"Translation faults":                 123456789.\n'
            "Anonymous pages:                            450.\n"
            "Pages occupied by compressor:                25.\n"
        )
        self.assertEqual(c.parse_vm_stat(text), 525 * 16384)

    def test_swapusage(self):
        self.assertEqual(c.parse_swapusage("total = 1024.00M  used = 12.50M  free = 1011.50M  (encrypted)\n"), {"Swap size": 1024 * MIB, "Swap used": 12.5 * MIB})

    def test_netstat(self):
        text = (
            "Name       Mtu   Network       Address            Ipkts Ierrs     Ibytes    Opkts Oerrs     Obytes  Coll\n"
            "lo0        16384 <Link#1>                           10     0       1000       10     0       1000     0\n"
            "en0        1500  <Link#8>    aa:bb:cc:dd:ee:ff      20     0       5000       30     0       7000     0\n"
            "en0        1500  192.168.64  192.168.64.2           20     -       5000       30     -       7000     -\n"
        )
        self.assertEqual(c.parse_netstat(text, "en0"), (5000, 7000))
        self.assertEqual(c.parse_netstat(text, "lo0"), (1000, 1000))
        self.assertIsNone(c.parse_netstat(text, "en1"))

    def test_ip(self):
        text = '[{"ifname":"lo","stats64":{"rx":{"bytes":1},"tx":{"bytes":1}}},{"ifname":"eth0","stats64":{"rx":{"bytes":70},"tx":{"bytes":9}}}]'
        self.assertEqual(c.parse_ip(text, "eth0"), (70, 9))
        self.assertIsNone(c.parse_ip(text, "eth1"))

    def test_rates(self):
        self.assertEqual(c.rates([(0, 100), (2, 300), (4, 300)]), [100, 0])
        self.assertEqual(c.rates([(0, 100)]), [])


class Comparison(unittest.TestCase):
    def row(self, name, tmop, tool):
        rows = c.compare({name: tmop}, {name: tool})
        self.assertEqual(len(rows), 1)
        return rows[0]

    def test_medians_within_the_tolerance(self):
        # One outlier on either side changes nothing.
        self.assertFalse(self.row("CPU usage", [50, 52, 100], [48, 49, 0, 50])[4])

    def test_a_factor_of_two_is_off(self):
        self.assertTrue(self.row("CPU usage", [25, 26, 25], [50, 51, 50])[4])
        self.assertTrue(self.row("Network received", [8 * MIB], [4 * MIB])[4])
        self.assertTrue(self.row("Memory installed", [8 << 30], [16 << 30])[4])

    def test_an_exact_figure(self):
        self.assertFalse(self.row("Logical processors", [4], [4])[4])
        self.assertTrue(self.row("Logical processors", [3], [4])[4])

    def test_little_of_something_is_not_a_difference(self):
        self.assertFalse(self.row("Disk reads", [0, 0], [300000, 4096])[4])

    def test_no_reading_where_the_tool_has_one(self):
        row = self.row("Uptime", [None, None, 100], [100])
        self.assertTrue(row[4])
        self.assertIsNone(row[1])
        self.assertIn("no reading", c.table([row]))

    def test_what_the_tools_do_not_have_is_left_out(self):
        self.assertEqual(c.compare({"Handles": [5]}, {}), [])

    def test_only_what_is_off_twice_counts(self):
        good, bad = ("Threads", 1, 1, 0, False), ("Threads", 9, 1, 0, True)
        other = ("Processes", 9, 1, 0, True)
        self.assertEqual(c.persistent([bad, other], [good, other]), ["Processes"])
        self.assertEqual(c.persistent([bad], [good]), [])

    def test_the_report(self):
        rows = c.compare({"CPU usage": [25.0]}, {"CPU usage": [50.0]})
        text = c.report("Linux", [rows, rows], ["CPU usage"], 45)
        self.assertIn("Off in both measurements: **CPU usage**", text)
        self.assertIn("| CPU usage | 25.0 % | 50.0 % | -25.0 % | 12.0 % | **off** |", text)
        self.assertIn("Measurement 2:", text)
        fine = c.report("Linux", [c.compare({"Uptime": [60]}, {"Uptime": [61]})], [], 45)
        self.assertIn("within its tolerance", fine)
        self.assertNotIn("Measurement", fine)


if __name__ == "__main__":
    unittest.main()
