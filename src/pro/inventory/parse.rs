//! Pure parsers behind the Linux and macOS inventory readers (tested on every host).

use super::{CpuDetails, StartupApp};
use crate::pro::sysfmt::Plist;
use std::collections::HashSet;

/// The first processor block of `/proc/cpuinfo` plus the processor count.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CpuInfo {
    pub model: String,
    pub vendor: String,
    pub family: String,
    pub model_no: String,
    pub stepping: String,
    pub flags: HashSet<String>,
    pub processors: usize,
}

impl CpuInfo {
    /// `"AuthenticAMD Family 25 Model 33 Stepping 0"`, like the Windows identifier.
    pub fn identifier(&self) -> String {
        if self.vendor.is_empty() || self.family.is_empty() {
            return String::new();
        }
        format!("{} Family {} Model {} Stepping {}", self.vendor, self.family, self.model_no, self.stepping)
    }
}

pub fn parse_cpuinfo(text: &str) -> CpuInfo {
    let mut c = CpuInfo::default();
    let mut first = true;
    for line in text.lines() {
        let Some((k, v)) = line.split_once(':') else { continue };
        let (k, v) = (k.trim(), v.trim());
        if k == "processor" {
            c.processors += 1;
            first = c.processors == 1;
            continue;
        }
        if !first {
            continue;
        }
        match k {
            "model name" | "Processor" if c.model.is_empty() => c.model = v.to_string(),
            "vendor_id" => c.vendor = v.to_string(),
            "cpu family" => c.family = v.to_string(),
            "model" => c.model_no = v.to_string(),
            "stepping" => c.stepping = v.to_string(),
            "flags" | "Features" => c.flags = v.split_whitespace().map(String::from).collect(),
            _ => {}
        }
    }
    c
}

/// `/proc/meminfo` value of `key` in bytes.
pub fn meminfo_bytes(text: &str, key: &str) -> Option<u64> {
    text.lines().find_map(|l| {
        let (k, v) = l.split_once(':')?;
        (k.trim() == key).then(|| v.split_whitespace().next()?.parse::<u64>().ok().map(|kb| kb * 1024))?
    })
}

/// `"32K"`, `"1024K"`, `"16M"` (sysfs cache sizes) to bytes; none for an empty or missing file
/// and for text that is not such a size (never 0 for "could not read", #313).
pub fn parse_cache_size(s: &str) -> Option<u64> {
    let s = s.trim();
    let (num, mul) = match s.as_bytes().last() {
        Some(b'K') | Some(b'k') => (&s[..s.len() - 1], 1024),
        Some(b'M') | Some(b'm') => (&s[..s.len() - 1], 1024 * 1024),
        Some(b'G') | Some(b'g') => (&s[..s.len() - 1], 1024 * 1024 * 1024),
        _ => (s, 1),
    };
    num.trim().parse::<u64>().ok()?.checked_mul(mul)
}

/// One cache of one logical processor, from `cpuN/cache/indexM/`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CacheInfo {
    /// 0 when `level` could not be read or did not parse.
    pub level: u8,
    /// "Data", "Instruction" or "Unified".
    pub kind: String,
    /// None when `size` could not be read or did not parse ([`parse_cache_size`]).
    pub size: Option<u64>,
    pub shared: String,
}

/// One online logical processor from `/sys/devices/system/cpu/cpuN/`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SysCpu {
    /// N of `cpuN`.
    pub cpu: u32,
    pub package: String,
    /// `topology/thread_siblings_list` (or `core_cpus_list`): equal for the threads of a core.
    pub siblings: String,
    /// The `indexM` entries of its `cache/` folder; none when the folder could not be listed.
    pub caches: Option<Vec<CacheInfo>>,
}

/// Whether a kernel CPU list (`shared_cpu_list`: "0-3,8,10-11") names CPU `n`. Text that is not
/// such a list names none.
pub fn cpu_list_has(list: &str, n: u32) -> bool {
    list.trim().split(',').any(|part| {
        let part = part.trim();
        match part.split_once('-') {
            Some((a, b)) => matches!((a.trim().parse::<u32>(), b.trim().parse::<u32>()), (Ok(a), Ok(b)) if a <= n && n <= b),
            None => part.parse::<u32>() == Ok(n),
        }
    })
}

/// Sockets, cores, logical processors and cache totals (each shared cache counted once).
///
/// Caches, per level ([`super::CacheSize::of`]):
/// * Size: the sum of the distinct caches of that level over the processors whose `cache/` folder
///   was listed. It is no reading when one of them has no size that parses, and when a processor
///   whose folder could not be listed is not named in the `shared_cpu_list` of a listed cache of
///   that level (its caches of that level could be missing from the sum). So an unreadable SMT
///   sibling changes nothing (its sibling lists every cache it has), and an unreadable core of
///   its own leaves the L1 and L2 without a reading but keeps a shared L3.
/// * "None listed": the kernel answered when the first processor's (cpu0's) `cache/` folder was
///   listed and holds index entries, every entry's level was read (an entry of an unknown level
///   could be the missing one), every entry of levels 1-3 has a size (a kernel that cannot size
///   the L1 has not described the caches), and every processor whose folder could not be listed
///   is named at each level that has entries (it shares all listed caches). Then a level without
///   an entry is "none listed": the kernel's list has none, which does not prove the processor has
///   none (some ARM kernels describe only some levels).
/// * No reading otherwise: also a kernel that describes no caches at all (an empty folder) and a
///   list without processors.
pub fn summarize_cpus(cpus: &[SysCpu]) -> CpuDetails {
    let mut d = CpuDetails { logical: cpus.len(), ..Default::default() };
    d.sockets = cpus.iter().map(|c| c.package.as_str()).collect::<HashSet<_>>().len();
    d.cores = cpus.iter().enumerate().map(|(i, c)| if c.siblings.is_empty() { i.to_string() } else { c.siblings.clone() }).collect::<HashSet<_>>().len();
    let listed: Vec<&CacheInfo> = cpus.iter().flat_map(|c| c.caches.iter().flatten()).collect();
    let unread: Vec<u32> = cpus.iter().filter(|c| c.caches.is_none()).map(|c| c.cpu).collect();
    // Every unreadable processor is named by a listed cache of `level`.
    let covered = |level: u8| unread.iter().all(|&u| listed.iter().any(|k| k.level == level && cpu_list_has(&k.shared, u)));
    let first_lists = cpus.first().and_then(|c| c.caches.as_ref()).is_some_and(|k| !k.is_empty());
    let levels_known = listed.iter().all(|k| k.level != 0);
    let sizes_known = listed.iter().filter(|k| (1..=3).contains(&k.level)).all(|k| k.size.is_some());
    let shares_all = listed.iter().filter(|k| (1..=3).contains(&k.level)).all(|k| covered(k.level));
    let answered = first_lists && levels_known && sizes_known && shares_all;
    // Per level 1-3: (distinct caches, their bytes added up or none).
    let mut levels = [(0usize, Some(0u64)); 3];
    let mut seen = HashSet::new();
    for k in &listed {
        if !seen.insert((k.level, k.kind.clone(), k.shared.clone())) {
            continue;
        }
        if let 1..=3 = k.level {
            let l = &mut levels[k.level as usize - 1];
            l.0 += 1;
            l.1 = l.1.zip(k.size).map(|(a, b)| a.saturating_add(b));
        }
    }
    let mut out = [super::CacheSize::NoReading; 3];
    for (i, (n, t)) in levels.into_iter().enumerate() {
        out[i] = super::CacheSize::of(n, t.filter(|_| covered(i as u8 + 1)), answered);
    }
    [d.l1, d.l2, d.l3] = out;
    d
}

/// True when the DMI vendor or model names a hypervisor (the list Windows uses too).
pub fn looks_virtual(maker: &str, model: &str) -> bool {
    let (maker, model) = (maker.to_lowercase(), model.to_lowercase());
    ["vmware", "qemu", "innotek", "virtualbox", "xen", "parallels", "kvm"].iter().any(|v| maker.contains(v) || model.contains(v)) || model.contains("virtual machine")
}

/// `/usr/share/zoneinfo/Europe/Berlin` (the `/etc/localtime` link) to `Europe/Berlin`.
pub fn zone_from_link(target: &str) -> String {
    match target.find("zoneinfo/") {
        Some(p) => target[p + "zoneinfo/".len()..].to_string(),
        None => String::new(),
    }
}

/// The vendor and device names of a PCI id in a `pci.ids` database.
pub fn pci_name(ids: &str, vendor: u16, device: u16) -> (Option<String>, Option<String>) {
    let (v, d) = (format!("{vendor:04x}"), format!("{device:04x}"));
    let mut vendor_name = None;
    for line in ids.lines() {
        if line.starts_with('#') || line.is_empty() {
            continue;
        }
        if !line.starts_with('\t') {
            if vendor_name.is_some() {
                break;
            }
            if line.len() > 6 && line[..4].eq_ignore_ascii_case(&v) && line.as_bytes()[4] == b' ' {
                vendor_name = Some(line[4..].trim().to_string());
            }
            continue;
        }
        if vendor_name.is_some() && !line.starts_with("\t\t") {
            let l = &line[1..];
            if l.len() > 6 && l[..4].eq_ignore_ascii_case(&d) && l.as_bytes()[4] == b' ' {
                return (vendor_name, Some(l[4..].trim().to_string()));
            }
        }
    }
    (vendor_name, None)
}

/// `0x1002` (sysfs PCI ids) to a number.
pub fn hex_id(s: &str) -> Option<u16> {
    u16::from_str_radix(s.trim().trim_start_matches("0x"), 16).ok()
}

/// `systemctl --user show -p Id,Description,ExecStart <units>` to (unit, description, command).
pub fn parse_systemd_show(text: &str) -> Vec<(String, String, String)> {
    let mut out = Vec::new();
    for block in text.split("\n\n") {
        let (mut id, mut desc, mut cmd) = (String::new(), String::new(), String::new());
        for line in block.lines() {
            if let Some(v) = line.strip_prefix("Id=") {
                id = v.trim().to_string();
            } else if let Some(v) = line.strip_prefix("Description=") {
                desc = v.trim().to_string();
            } else if let Some(v) = line.strip_prefix("ExecStart=") {
                // `{ path=/usr/bin/x ; argv[]=/usr/bin/x --a ; ignore_errors=no ; ... }`
                if let Some(p) = v.find("argv[]=") {
                    let rest = &v[p + "argv[]=".len()..];
                    cmd = rest.split(" ;").next().unwrap_or("").trim().to_string();
                }
            }
        }
        if !id.is_empty() {
            out.push((id, desc, cmd));
        }
    }
    out
}

/// Unit names from `systemctl list-unit-files --no-legend --plain` (first column).
pub fn unit_names(text: &str) -> Vec<String> {
    text.lines().filter_map(|l| l.split_whitespace().next()).filter(|u| u.ends_with(".service") && !u.contains('@')).map(String::from).collect()
}

/// macOS marketing name by major version.
pub fn macos_name(version: &str) -> &'static str {
    match version.split('.').next().and_then(|m| m.parse::<u32>().ok()).unwrap_or(0) {
        11 => "Big Sur",
        12 => "Monterey",
        13 => "Ventura",
        14 => "Sonoma",
        15 => "Sequoia",
        26 => "Tahoe",
        _ => "",
    }
}

/// A launchd job plist as a startup entry (location and the `launchctl` override come later).
pub fn launchd_job(p: &Plist, file_stem: &str) -> StartupApp {
    let label = p.text("Label").unwrap_or_else(|| file_stem.to_string());
    let args: Vec<String> = p.get("ProgramArguments").map(|a| a.array().iter().filter_map(Plist::str).map(quote_arg).collect()).unwrap_or_default();
    let command = match p.text("Program") {
        Some(prog) if args.len() > 1 => format!("{} {}", quote_arg(&prog), args[1..].join(" ")),
        Some(prog) => quote_arg(&prog),
        None => args.join(" "),
    };
    StartupApp { enabled: !p.get("Disabled").and_then(Plist::bool).unwrap_or(false), name: label, command, ..Default::default() }
}

/// Quotes an argument containing spaces so [`super::command_path`] finds the program.
fn quote_arg(a: &str) -> String {
    if a.contains(' ') {
        format!("\"{a}\"")
    } else {
        a.to_string()
    }
}

/// `launchctl print-disabled <domain>`: label and whether it is disabled.
pub fn parse_launchctl_disabled(text: &str) -> Vec<(String, bool)> {
    text.lines()
        .filter_map(|l| {
            let (k, v) = l.split_once("=>")?;
            let label = k.trim().trim_matches('"');
            let v = v.trim();
            (!label.is_empty()).then(|| (label.to_string(), v == "disabled" || v == "true"))
        })
        .collect()
}

/// Rows from `system_profiler SPHardwareDataType -json` (model, chip, firmware, memory).
pub fn profiler_hardware(json: &str) -> Vec<(&'static str, String)> {
    let v: serde_json::Value = serde_json::from_str(json).unwrap_or_default();
    let Some(hw) = v.get("SPHardwareDataType").and_then(|a| a.get(0)) else { return Vec::new() };
    let s = |k: &str| hw.get(k).and_then(|x| x.as_str()).unwrap_or("").trim().to_string();
    let model = match (s("machine_name"), s("machine_model")) {
        (n, m) if !n.is_empty() && !m.is_empty() => format!("{n} ({m})"),
        (n, m) => if n.is_empty() { m } else { n },
    };
    let chip = if s("chip_type").is_empty() { s("cpu_type") } else { s("chip_type") };
    vec![("Model", model), ("Chip", chip), ("Firmware version", s("boot_rom_version")), ("Memory", s("physical_memory"))]
}

/// (name, "VRAM, cores") rows from `system_profiler SPDisplaysDataType -json`.
pub fn profiler_displays(json: &str) -> Vec<(String, String)> {
    let v: serde_json::Value = serde_json::from_str(json).unwrap_or_default();
    let mut out = Vec::new();
    for g in v.get("SPDisplaysDataType").and_then(|a| a.as_array()).map(Vec::as_slice).unwrap_or(&[]) {
        let s = |k: &str| g.get(k).and_then(|x| x.as_str()).unwrap_or("").trim().to_string();
        let name = if s("sppci_model").is_empty() { s("_name") } else { s("sppci_model") };
        if name.is_empty() {
            continue;
        }
        let vram = if s("spdisplays_vram").is_empty() { s("spdisplays_vram_shared") } else { s("spdisplays_vram") };
        let mut parts = Vec::new();
        if !vram.is_empty() {
            parts.push(vram);
        }
        if !s("sppci_cores").is_empty() {
            parts.push(format!("{} GPU cores", s("sppci_cores")));
        }
        out.push((name, parts.join(", ")));
    }
    out
}

/// L1/L2/L3 totals from macOS `hw.*` sysctls: per performance level on Apple silicon
/// (`hw.perflevelN.*`), else the per-core sizes times the physical cores.
///
/// Each level is a [`super::CacheSize`]. On Apple silicon (`hw.nperflevels` > 0) the L3 is
/// [`super::CacheSize::KnownNone`] ("None"): Apple's chips have no L3 cache (their system level cache belongs to the whole chip and
/// is not listed in `hw.*`), so this is known, not read. L1 and L2 there need the core count and
/// the sizes of every performance level; one of them missing is no reading (a sum without it
/// would be too low). `cpusperl2` missing counts as one core per L2, as before. On an Intel Mac
/// every level needs its sysctls and `hw.physicalcpu` (L1 and L2 are per core): one missing is no
/// reading, never "none", since macOS does not say why a sysctl is missing. A total of 0 is
/// no reading on both ([`super::CacheSize::of`]).
pub fn mac_caches(get: &dyn Fn(&str) -> Option<u64>) -> [super::CacheSize; 3] {
    use super::CacheSize;
    let level = |t: Option<u64>| CacheSize::of(1, t, false);
    let mul = |a: Option<u64>, b: Option<u64>| a.zip(b).and_then(|(a, b)| a.checked_mul(b));
    let add = |a: Option<u64>, b: Option<u64>| a.zip(b).and_then(|(a, b)| a.checked_add(b));
    let levels = get("hw.nperflevels").unwrap_or(0);
    if levels > 0 {
        let (mut l1, mut l2) = (Some(0), Some(0));
        for n in 0..levels {
            let g = |k: &str| get(&format!("hw.perflevel{n}.{k}"));
            let cores = g("physicalcpu");
            l1 = add(l1, mul(add(g("l1icachesize"), g("l1dcachesize")), cores));
            let per_l2 = g("cpusperl2").unwrap_or(0).max(1);
            l2 = add(l2, mul(g("l2cachesize"), cores.map(|c| c.div_ceil(per_l2))));
        }
        return [level(l1), level(l2), CacheSize::KnownNone];
    }
    let cores = get("hw.physicalcpu");
    [level(mul(add(get("hw.l1icachesize"), get("hw.l1dcachesize")), cores)), level(mul(get("hw.l2cachesize"), cores)), level(get("hw.l3cachesize"))]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pro::inventory::CacheSize;
    use crate::pro::sysfmt::parse_plist_xml;

    const CPUINFO: &str = "processor\t: 0
vendor_id\t: AuthenticAMD
cpu family\t: 25
model\t\t: 33
model name\t: AMD Ryzen 9 5950X 16-Core Processor
stepping\t: 0
flags\t\t: fpu vme svm hypervisor sse2

processor\t: 1
vendor_id\t: AuthenticAMD
model name\t: should not win
";

    #[test]
    fn cpuinfo() {
        let c = parse_cpuinfo(CPUINFO);
        assert_eq!(c.processors, 2);
        assert_eq!(c.model, "AMD Ryzen 9 5950X 16-Core Processor");
        assert_eq!(c.identifier(), "AuthenticAMD Family 25 Model 33 Stepping 0");
        assert!(c.flags.contains("svm") && c.flags.contains("hypervisor"));
        let arm = parse_cpuinfo("processor\t: 0\nFeatures\t: fp asimd\nCPU implementer\t: 0x41\n");
        assert_eq!((arm.identifier(), arm.processors), (String::new(), 1));
        assert_eq!(meminfo_bytes("MemTotal:       16318504 kB\nMemFree: 1 kB\n", "MemTotal"), Some(16_318_504 * 1024));
        assert_eq!(meminfo_bytes("", "MemTotal"), None);
    }

    fn cache(level: u8, kind: &str, size: u64, shared: &str) -> CacheInfo {
        CacheInfo { level, kind: kind.into(), size: Some(size), shared: shared.into() }
    }

    fn cpu(n: u32, package: &str, siblings: &str, l2_shared: &str) -> SysCpu {
        SysCpu {
            cpu: n,
            package: package.into(),
            siblings: siblings.into(),
            caches: Some(vec![cache(1, "Data", 32 * 1024, siblings), cache(1, "Instruction", 32 * 1024, siblings), cache(2, "Unified", 512 * 1024, l2_shared), cache(3, "Unified", 32 << 20, "0-7")]),
        }
    }

    /// 1 socket, 4 cores with 2 threads each, a private L2 per core and one shared L3 (made up).
    fn eight_cpus() -> Vec<SysCpu> {
        (0..8)
            .map(|i| {
                let core = i % 4;
                let sib = format!("{core},{}", core + 4);
                cpu(i, "0", &sib, &sib)
            })
            .collect()
    }

    #[test]
    fn sysfs_topology() {
        let d = summarize_cpus(&eight_cpus());
        assert_eq!((d.sockets, d.cores, d.logical), (1, 4, 8));
        assert_eq!((d.l1, d.l2, d.l3), (CacheSize::Bytes(4 * 64 * 1024), CacheSize::Bytes(4 * 512 * 1024), CacheSize::Bytes(32 << 20)));
        assert_eq!(parse_cache_size("32K"), Some(32 * 1024));
        assert_eq!(parse_cache_size("16M"), Some(16 << 20));
        assert_eq!(parse_cache_size("1G"), Some(1 << 30));
        assert_eq!(parse_cache_size("512"), Some(512));
        assert_eq!(parse_cache_size(" 48K\n"), Some(48 * 1024));
        assert_eq!(parse_cache_size("0K"), Some(0), "a 0 that was read is a 0 here; CacheSize::of turns a 0 total into no reading");
    }

    /// A size file that is empty, missing or not a size is none, never 0 (#313).
    #[test]
    fn cache_size_that_does_not_parse_is_none() {
        for bad in ["", "K", "abc", "12X", "-4K", "1.5M", "99999999999999999999G"] {
            assert_eq!(parse_cache_size(bad), None, "{bad:?}");
        }
    }

    /// The states per level from sysfs (#313): a size, "none listed" when cpu0's folder was
    /// listed with entries of other levels, no reading when a folder could not be listed, a size
    /// did not parse, a level is unknown or the kernel describes no caches.
    #[test]
    fn sysfs_cache_states() {
        let no_l3 = |cpus: &mut Vec<SysCpu>| cpus.iter_mut().for_each(|c| c.caches.as_mut().unwrap().retain(|k| k.level != 3));
        // A processor without L3: the kernel lists L1 and L2 only.
        let mut cpus = eight_cpus();
        no_l3(&mut cpus);
        let d = summarize_cpus(&cpus);
        assert_eq!((d.l1, d.l2, d.l3), (CacheSize::Bytes(4 * 64 * 1024), CacheSize::Bytes(4 * 512 * 1024), CacheSize::NoneListed));
        // Only L1 listed: L2 and L3 are none listed.
        let mut cpus = eight_cpus();
        cpus.iter_mut().for_each(|c| c.caches.as_mut().unwrap().retain(|k| k.level == 1));
        let d = summarize_cpus(&cpus);
        assert_eq!((d.l1, d.l2, d.l3), (CacheSize::Bytes(4 * 64 * 1024), CacheSize::NoneListed, CacheSize::NoneListed));
        // cpu0's folder could not be listed: its sibling cpu4 lists its caches, so the sizes stay;
        // but cpu0 is the one asked, so no level is "none listed".
        let mut cpus = eight_cpus();
        no_l3(&mut cpus);
        cpus[0].caches = None;
        let d = summarize_cpus(&cpus);
        assert_eq!((d.l1, d.l2, d.l3), (CacheSize::Bytes(4 * 64 * 1024), CacheSize::Bytes(4 * 512 * 1024), CacheSize::NoReading));
        // Levels listed without size files: the kernel could not size the L1 and L2, so it has not
        // answered for the L3 either.
        let mut cpus = eight_cpus();
        no_l3(&mut cpus);
        cpus.iter_mut().for_each(|c| c.caches.as_mut().unwrap().iter_mut().for_each(|k| k.size = None));
        let d = summarize_cpus(&cpus);
        assert_eq!((d.l1, d.l2, d.l3), (CacheSize::NoReading, CacheSize::NoReading, CacheSize::NoReading));
        // Only the L1 sizes missing: the L2 keeps its size, the L3 is not "none listed".
        let mut cpus = eight_cpus();
        no_l3(&mut cpus);
        cpus.iter_mut().for_each(|c| c.caches.as_mut().unwrap().iter_mut().filter(|k| k.level == 1).for_each(|k| k.size = None));
        let d = summarize_cpus(&cpus);
        assert_eq!((d.l1, d.l2, d.l3), (CacheSize::NoReading, CacheSize::Bytes(4 * 512 * 1024), CacheSize::NoReading));
        // A kernel that describes no caches: every folder listed and empty.
        let mut cpus = eight_cpus();
        cpus.iter_mut().for_each(|c| c.caches = Some(Vec::new()));
        let d = summarize_cpus(&cpus);
        assert_eq!((d.l1, d.l2, d.l3), (CacheSize::NoReading, CacheSize::NoReading, CacheSize::NoReading));
        // cpu0's folder empty, others list caches without L3: cpu0 is the one asked, so no reading.
        let mut cpus = eight_cpus();
        no_l3(&mut cpus);
        cpus[0].caches = Some(Vec::new());
        assert_eq!(summarize_cpus(&cpus).l3, CacheSize::NoReading);
        // One L2 size that did not parse: that level is no reading, the others keep their size.
        let mut cpus = eight_cpus();
        cpus[2].caches.as_mut().unwrap()[2].size = None;
        let d = summarize_cpus(&cpus);
        assert_eq!((d.l1, d.l2, d.l3), (CacheSize::Bytes(4 * 64 * 1024), CacheSize::NoReading, CacheSize::Bytes(32 << 20)));
        // An entry whose level could not be read: it could be the L3, so not "none listed".
        let mut cpus = eight_cpus();
        no_l3(&mut cpus);
        cpus[3].caches.as_mut().unwrap().push(cache(0, "Unified", 8 << 20, "0-7"));
        let d = summarize_cpus(&cpus);
        assert_eq!((d.l1, d.l2, d.l3), (CacheSize::Bytes(4 * 64 * 1024), CacheSize::Bytes(4 * 512 * 1024), CacheSize::NoReading));
        // Sizes of 0 that were read: no cache has 0 bytes, so no reading.
        let mut cpus = eight_cpus();
        cpus.iter_mut().for_each(|c| c.caches.as_mut().unwrap().iter_mut().filter(|k| k.level == 3).for_each(|k| k.size = Some(0)));
        assert_eq!(summarize_cpus(&cpus).l3, CacheSize::NoReading);
        // No processors at all.
        let d = summarize_cpus(&[]);
        assert_eq!((d.l1, d.l2, d.l3, d.cores), (CacheSize::NoReading, CacheSize::NoReading, CacheSize::NoReading, 0));
    }

    #[test]
    fn cpu_lists() {
        for (list, n, has) in [("0-3,8,10-11", 0, true), ("0-3,8,10-11", 3, true), ("0-3,8,10-11", 4, false), ("0-3,8,10-11", 8, true), ("0-3,8,10-11", 11, true), ("0-3,8,10-11", 12, false), ("4,10", 10, true), ("7", 7, true), (" 2 - 5 \n", 4, true), ("", 0, false), ("x", 0, false), ("5-2", 3, false)] {
            assert_eq!(cpu_list_has(list, n), has, "{list:?} {n}");
        }
    }

    /// 12 CPUs, 6 cores with 2 threads each (cpu i and i + 6), a private L1 and L2 per core and one
    /// shared L3 (made-up sizes), as the kernel lists them.
    fn twelve_cpus() -> Vec<SysCpu> {
        (0..12)
            .map(|i| {
                let core = i % 6;
                let sib = format!("{core},{}", core + 6);
                SysCpu {
                    cpu: i,
                    package: "0".into(),
                    siblings: sib.clone(),
                    caches: Some(vec![cache(1, "Data", 48 << 10, &sib), cache(1, "Instruction", 32 << 10, &sib), cache(2, "Unified", 1 << 20, &sib), cache(3, "Unified", 32 << 20, "0-11")]),
                }
            })
            .collect()
    }

    /// A processor whose `cache/` folder cannot be listed (#313 review): its caches count when a
    /// listed cache of that level names it in `shared_cpu_list`, per level.
    #[test]
    fn unreadable_cpu_counts_where_a_listed_cache_names_it() {
        let all = (CacheSize::Bytes(6 * (80 << 10)), CacheSize::Bytes(6 << 20), CacheSize::Bytes(32 << 20));
        let d = summarize_cpus(&twelve_cpus());
        assert_eq!((d.l1, d.l2, d.l3), all);
        // cpu10's folder cannot be listed; its sibling cpu4 lists every cache it has.
        let mut cpus = twelve_cpus();
        cpus[10].caches = None;
        let d = summarize_cpus(&cpus);
        assert_eq!((d.l1, d.l2, d.l3), all, "an unreadable SMT sibling changes nothing");
        // Without SMT: 4 cores of one thread, cpu2 unreadable. Its L1 and L2 are its own, so they
        // are missing from the sums; the shared L3 names it.
        let single = |unread: Option<usize>, l3: bool| -> Vec<SysCpu> {
            (0..4u32)
                .map(|i| {
                    let me = i.to_string();
                    let mut caches = vec![cache(1, "Data", 32 << 10, &me), cache(1, "Instruction", 32 << 10, &me), cache(2, "Unified", 512 << 10, &me)];
                    if l3 {
                        caches.push(cache(3, "Unified", 8 << 20, "0-3"));
                    }
                    SysCpu { cpu: i, package: "0".into(), siblings: me, caches: (unread != Some(i as usize)).then_some(caches) }
                })
                .collect()
        };
        let d = summarize_cpus(&single(None, true));
        assert_eq!((d.l1, d.l2, d.l3), (CacheSize::Bytes(4 * (64 << 10)), CacheSize::Bytes(4 * (512 << 10)), CacheSize::Bytes(8 << 20)));
        let d = summarize_cpus(&single(Some(2), true));
        assert_eq!((d.l1, d.l2, d.l3), (CacheSize::NoReading, CacheSize::NoReading, CacheSize::Bytes(8 << 20)), "covered at L3 only");
        // The same without an L3: cpu2 could have one, so the L3 is no reading, not "none listed".
        let d = summarize_cpus(&single(None, false));
        assert_eq!(d.l3, CacheSize::NoneListed);
        let d = summarize_cpus(&single(Some(2), false));
        assert_eq!((d.l1, d.l2, d.l3), (CacheSize::NoReading, CacheSize::NoReading, CacheSize::NoReading));
        // An unreadable SMT sibling on a processor without L3: the L3 stays "none listed".
        let mut cpus = twelve_cpus();
        cpus.iter_mut().for_each(|c| c.caches.as_mut().unwrap().retain(|k| k.level != 3));
        cpus[7].caches = None;
        let d = summarize_cpus(&cpus);
        assert_eq!((d.l1, d.l2, d.l3), (all.0, all.1, CacheSize::NoneListed));
        // A CPU number that no list names (an odd folder name): never counted as covered.
        let mut cpus = twelve_cpus();
        cpus[3].caches = None;
        cpus[3].cpu = u32::MAX;
        let d = summarize_cpus(&cpus);
        assert_eq!((d.l1, d.l2, d.l3), (CacheSize::NoReading, CacheSize::NoReading, CacheSize::NoReading));
    }

    #[test]
    fn small_helpers() {
        assert!(looks_virtual("QEMU", "Standard PC (Q35 + ICH9, 2009)"));
        assert!(looks_virtual("Microsoft Corporation", "Virtual Machine"));
        assert!(!looks_virtual("LENOVO", "20XW"));
        assert_eq!(zone_from_link("/usr/share/zoneinfo/Europe/Berlin"), "Europe/Berlin");
        assert_eq!(zone_from_link("/var/db/timezone/zoneinfo/America/New_York"), "America/New_York");
        assert_eq!(zone_from_link("/etc/x"), "");
        assert_eq!(hex_id("0x10de\n"), Some(0x10de));
        assert_eq!(macos_name("15.1"), "Sequoia");
        assert_eq!(macos_name("26.0"), "Tahoe");
        assert_eq!(macos_name("x"), "");
    }

    #[test]
    fn pci_ids() {
        let ids = "# comment\n1002  Advanced Micro Devices, Inc. [AMD/ATI]\n\t73bf  Navi 21 [Radeon RX 6800/6800 XT / 6900 XT]\n\t\t1002 0e3a  Radeon RX 6900 XT\n10de  NVIDIA Corporation\n\t2684  AD102 [GeForce RTX 4090]\n";
        assert_eq!(pci_name(ids, 0x10de, 0x2684), (Some("NVIDIA Corporation".into()), Some("AD102 [GeForce RTX 4090]".into())));
        assert_eq!(pci_name(ids, 0x1002, 0x73bf).1.as_deref(), Some("Navi 21 [Radeon RX 6800/6800 XT / 6900 XT]"));
        assert_eq!(pci_name(ids, 0x1002, 0x0e3a), (Some("Advanced Micro Devices, Inc. [AMD/ATI]".into()), None));
        assert_eq!(pci_name(ids, 0x8086, 0x1), (None, None));
    }

    #[test]
    fn systemd_user_units() {
        let show = "Id=pipewire.service\nDescription=PipeWire Multimedia Service\nExecStart={ path=/usr/bin/pipewire ; argv[]=/usr/bin/pipewire -v ; ignore_errors=no ; start_time=[n/a] }\n\nId=syncthing.service\nDescription=Syncthing\nExecStart=\n";
        let units = parse_systemd_show(show);
        assert_eq!(units[0], ("pipewire.service".into(), "PipeWire Multimedia Service".into(), "/usr/bin/pipewire -v".into()));
        assert_eq!(units[1].2, "");
        assert_eq!(unit_names("pipewire.service enabled enabled\nfoo@.service enabled enabled\ndefault.target enabled -\n"), ["pipewire.service"]);
    }

    #[test]
    fn launchd_jobs() {
        let p = parse_plist_xml(r#"<plist version="1.0"><dict><key>Label</key><string>com.example.helper</string><key>ProgramArguments</key><array><string>/Applications/My App.app/Contents/MacOS/helper</string><string>--bg</string></array><key>Disabled</key><true/></dict></plist>"#).unwrap();
        let j = launchd_job(&p, "file");
        assert_eq!(j.name, "com.example.helper");
        assert_eq!(j.command, "\"/Applications/My App.app/Contents/MacOS/helper\" --bg");
        assert_eq!(super::super::command_path(&j.command), "/Applications/My App.app/Contents/MacOS/helper");
        assert!(!j.enabled);
        let p = parse_plist_xml(r#"<plist><dict><key>Program</key><string>/usr/local/bin/x</string></dict></plist>"#).unwrap();
        let j = launchd_job(&p, "org.x");
        assert_eq!((j.name.as_str(), j.command.as_str(), j.enabled), ("org.x", "/usr/local/bin/x", true));
        let disabled = parse_launchctl_disabled("disabled services = {\n\t\"com.apple.ScriptMenuApp\" => disabled\n\t\"com.docker.helper\" => enabled\n\t\"old.style\" => true\n}\n");
        assert_eq!(disabled, [("com.apple.ScriptMenuApp".to_string(), true), ("com.docker.helper".to_string(), false), ("old.style".to_string(), true)]);
    }

    #[test]
    fn system_profiler() {
        let hw = r#"{"SPHardwareDataType":[{"_name":"hardware_overview","boot_rom_version":"10151.1.1","chip_type":"Apple M1","machine_model":"MacBookAir10,1","machine_name":"MacBook Air","physical_memory":"16 GB","serial_number":"X"}]}"#;
        let rows = profiler_hardware(hw);
        assert_eq!(rows[0], ("Model", "MacBook Air (MacBookAir10,1)".to_string()));
        assert_eq!(rows[1].1, "Apple M1");
        assert_eq!(rows[2].1, "10151.1.1");
        assert!(profiler_hardware("not json").is_empty());
        let gpu = r#"{"SPDisplaysDataType":[{"_name":"Apple M1","sppci_cores":"8","sppci_model":"Apple M1"},{"_name":"kHW_AMDRadeonPro5500MItem","sppci_model":"AMD Radeon Pro 5500M","spdisplays_vram":"4 GB"}]}"#;
        assert_eq!(profiler_displays(gpu), [("Apple M1".to_string(), "8 GPU cores".to_string()), ("AMD Radeon Pro 5500M".to_string(), "4 GB".to_string())]);
    }

    #[test]
    fn mac_cache_totals() {
        let m1 = |k: &str| -> Option<u64> {
            Some(match k {
                "hw.nperflevels" => 2,
                "hw.perflevel0.physicalcpu" | "hw.perflevel1.physicalcpu" => 4,
                "hw.perflevel0.l1icachesize" => 192 << 10,
                "hw.perflevel0.l1dcachesize" => 128 << 10,
                "hw.perflevel0.l2cachesize" => 12 << 20,
                "hw.perflevel0.cpusperl2" | "hw.perflevel1.cpusperl2" => 4,
                "hw.perflevel1.l1icachesize" => 128 << 10,
                "hw.perflevel1.l1dcachesize" => 64 << 10,
                "hw.perflevel1.l2cachesize" => 4 << 20,
                _ => return None,
            })
        };
        assert_eq!(mac_caches(&m1), [CacheSize::Bytes(4 * (320 << 10) + 4 * (192 << 10)), CacheSize::Bytes((12 << 20) + (4 << 20)), CacheSize::KnownNone]);
        // A performance level without its L2 size or core count: no reading, not a smaller sum.
        let no_l2 = |k: &str| if k == "hw.perflevel1.l2cachesize" { None } else { m1(k) };
        assert_eq!(mac_caches(&no_l2), [CacheSize::Bytes(4 * (320 << 10) + 4 * (192 << 10)), CacheSize::NoReading, CacheSize::KnownNone]);
        // `cpusperl2` missing counts as one core per L2: each of the 4 cores gets its own.
        let no_per_l2 = |k: &str| if k == "hw.perflevel1.cpusperl2" { None } else { m1(k) };
        assert_eq!(mac_caches(&no_per_l2)[1], CacheSize::Bytes((12 << 20) + 4 * (4 << 20)));
        let no_cores = |k: &str| if k == "hw.perflevel0.physicalcpu" { None } else { m1(k) };
        assert_eq!(mac_caches(&no_cores), [CacheSize::NoReading, CacheSize::NoReading, CacheSize::KnownNone]);
        let intel = |k: &str| -> Option<u64> {
            Some(match k {
                "hw.physicalcpu" => 4,
                "hw.l1icachesize" | "hw.l1dcachesize" => 32 << 10,
                "hw.l2cachesize" => 256 << 10,
                "hw.l3cachesize" => 8 << 20,
                _ => return None,
            })
        };
        assert_eq!(mac_caches(&intel), [CacheSize::Bytes(4 * (64 << 10)), CacheSize::Bytes(4 * (256 << 10)), CacheSize::Bytes(8 << 20)]);
        // Intel: a missing sysctl is no reading, never "none".
        let no_l3 = |k: &str| if k == "hw.l3cachesize" { None } else { intel(k) };
        assert_eq!(mac_caches(&no_l3), [CacheSize::Bytes(4 * (64 << 10)), CacheSize::Bytes(4 * (256 << 10)), CacheSize::NoReading]);
        let no_cores = |k: &str| if k == "hw.physicalcpu" { None } else { intel(k) };
        assert_eq!(mac_caches(&no_cores), [CacheSize::NoReading, CacheSize::NoReading, CacheSize::Bytes(8 << 20)]);
        let no_l1d = |k: &str| if k == "hw.l1dcachesize" { None } else { intel(k) };
        assert_eq!(mac_caches(&no_l1d)[0], CacheSize::NoReading);
        let zero_l3 = |k: &str| if k == "hw.l3cachesize" { Some(0) } else { intel(k) };
        assert_eq!(mac_caches(&zero_l3)[2], CacheSize::NoReading);
        assert_eq!(mac_caches(&|_| None), [CacheSize::NoReading; 3]);
    }
}
