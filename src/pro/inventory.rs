//! Inventory pages: System Info, Services and Startup apps. All read-only, except that startup
//! entries can be turned on and off with the system's own switch ([`toggle`]) and services can be
//! started, stopped and restarted ([`crate::pro::drivers::control`]).
//!
//! | | Windows | Linux | macOS |
//! |---|---|---|---|
//! | [`system_info`] | registry, firmware APIs | os-release, `uname`, `/proc`, DMI (`/sys/class/dmi/id`), DRM cards | `sysctl`, `system_profiler` |
//! | [`cpu_details`] | `GetLogicalProcessorInformationEx` | `/sys/devices/system/cpu` topology and caches | `hw.*` sysctls |
//! | [`startup_apps`] | Run keys, Startup folders | XDG autostart, enabled `systemd --user` units | LaunchAgents, LaunchDaemons |

pub use super::drivers::Service;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
pub mod parse;
pub mod toggle;

#[cfg(target_os = "linux")]
pub use linux::{cpu_details, startup_apps, system_info};
#[cfg(target_os = "macos")]
pub use macos::{cpu_details, startup_apps, system_info};

/// Titled groups of (label, value).
pub type Sections = Vec<(&'static str, Vec<(String, String)>)>;

/// The section titles and row labels the System Info page looks up (the rest is free-form).
pub mod keys {
    pub const OS: &str = "Operating system";
    pub const EDITION: &str = "Edition";
    pub const VERSION: &str = "Version";
    /// The build number; the kernel release on Linux.
    pub const BUILD: &str = if cfg!(target_os = "linux") { "Kernel" } else { "OS build" };
    pub const DEVICE: &str = "Device";
    pub const COMPUTER: &str = "Computer name";
    pub const CPU_MEM: &str = "Processor and memory";
    pub const PROCESSOR: &str = "Processor";
    pub const INSTALLED_MEM: &str = "Installed memory";
    pub const GPUS: &str = "Display adapters";
}

/// The startup sources the Startup apps tiles count: (location prefix, tile title, tile sub).
pub const STARTUP_GROUPS: [(&str, &str, &str); 2] = if cfg!(target_os = "linux") {
    [("Autostart", "Autostart", "XDG .desktop entries"), ("systemd", "systemd", "Enabled user services")]
} else if cfg!(target_os = "macos") {
    [("Launch agent", "Launch agents", "Run when a user logs in"), ("Launch daemon", "Launch daemons", "Run at boot, system-wide")]
} else {
    [("Registry", "Registry", "Run keys"), ("Startup folder", "Startup folders", "Shortcuts in Startup")]
};

/// Where a disabled startup entry was turned off (the Disabled tile's sub line).
pub const STARTUP_DISABLED: &str = if cfg!(target_os = "linux") {
    "Hidden or autostart turned off"
} else if cfg!(target_os = "macos") {
    "Disabled in launchd"
} else {
    "Turned off in Windows settings"
};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct StartupApp {
    pub name: String,
    pub command: String,
    pub location: String,
    pub enabled: bool,
    pub publisher: String,
    /// What turns the entry on and off (not shown).
    pub switch: toggle::Switch,
}

/// The key (under HKCU or HKLM) of Explorer's switches for the Run keys and Startup folders.
#[cfg(windows)]
pub(crate) const STARTUP_APPROVED: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved";

/// Executable path at the start of a command line: the quoted part, else (on Windows) up to the
/// first executable extension, else the first word.
pub fn command_path(cmd: &str) -> String {
    let c = super::expand_env(cmd.trim());
    if let Some(rest) = c.strip_prefix('"') {
        return rest.split('"').next().unwrap_or("").to_string();
    }
    // Unix paths have no executable extensions to stop at (and `.com` is a common name part).
    if !cfg!(windows) {
        return c.split_whitespace().next().unwrap_or("").to_string();
    }
    let lower = c.to_ascii_lowercase();
    for ext in [".exe", ".bat", ".cmd", ".com", ".lnk"] {
        if let Some(i) = lower.find(ext) {
            return c[..i + ext.len()].to_string();
        }
    }
    c.split_whitespace().next().unwrap_or("").to_string()
}

/// `StartupApproved` values: an odd first byte means disabled (no Microsoft documentation; see
/// [`toggle::approved_value`] for the layout and where it comes from).
pub fn approved_enabled(bytes: &[u8]) -> bool {
    bytes.first().map(|b| b & 1 == 0).unwrap_or(true)
}

#[cfg(windows)]
pub fn system_info() -> Result<Sections, String> {
    use super::winutil::{Key, Value, View};
    use windows::Win32::System::Registry::HKEY_LOCAL_MACHINE;
    use windows::Win32::System::SystemInformation::{GetFirmwareType, GetPhysicallyInstalledSystemMemory, GetTickCount64, FIRMWARE_TYPE};
    let hklm = |p: &str| Key::open(HKEY_LOCAL_MACHINE, p, View::Default);
    let s = |k: &Option<Key>, n: &str| k.as_ref().and_then(|k| k.string(n)).unwrap_or_default();
    let mut out: Sections = Vec::new();

    let cv = hklm(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion");
    let build: u32 = s(&cv, "CurrentBuild").parse().unwrap_or(0);
    let mut product = s(&cv, "ProductName");
    if build >= 22000 {
        product = product.replace("Windows 10", "Windows 11");
    }
    let ubr = cv.as_ref().and_then(|k| k.u32("UBR")).map(|u| format!(".{u}")).unwrap_or_default();
    let installed = cv.as_ref().and_then(|k| k.u32("InstallDate")).map(|t| unix_date(t as u64)).unwrap_or_default();
    let uptime = std::time::Duration::from_millis(unsafe { GetTickCount64() });
    let mut fw = FIRMWARE_TYPE::default();
    let firmware = if unsafe { GetFirmwareType(&mut fw) }.is_ok() {
        match fw.0 {
            1 => "Legacy BIOS",
            2 => "UEFI",
            // The system's own answer (FirmwareTypeUnknown), a word (#243, rule 50).
            _ => "Unknown",
        }
    } else {
        // Not read: no reading.
        crate::metrics::reading::NONE_TEXT
    };
    let secure_boot = hklm(r"SYSTEM\CurrentControlSet\Control\SecureBoot\State").and_then(|k| k.u32("UEFISecureBootEnabled"));
    out.push((
        "Operating system",
        vec![
            ("Edition".into(), product),
            ("Version".into(), s(&cv, "DisplayVersion")),
            ("OS build".into(), format!("{build}{ubr}")),
            ("Installed on".into(), installed),
            ("Registered owner".into(), s(&cv, "RegisteredOwner")),
            ("Up time".into(), crate::ui::fmt_hms(uptime)),
            ("Firmware".into(), firmware.into()),
            ("Secure Boot".into(), match secure_boot {
                Some(1) => "On".into(),
                Some(_) => "Off".into(),
                None => "Unsupported".into(),
            }),
        ],
    ));

    let env = |n: &str| std::env::var(n).unwrap_or_default();
    let tz = hklm(r"SYSTEM\CurrentControlSet\Control\TimeZoneInformation");
    out.push((
        "Device",
        vec![
            ("Computer name".into(), env("COMPUTERNAME")),
            ("Domain / workgroup".into(), env("USERDOMAIN")),
            ("User".into(), env("USERNAME")),
            ("Time zone".into(), s(&tz, "TimeZoneKeyName")),
            ("System root".into(), env("SystemRoot")),
        ],
    ));

    let bios = hklm(r"HARDWARE\DESCRIPTION\System\BIOS");
    out.push((
        "Hardware",
        vec![
            ("Manufacturer".into(), s(&bios, "SystemManufacturer")),
            ("Model".into(), s(&bios, "SystemProductName")),
            ("Motherboard".into(), format!("{} {}", s(&bios, "BaseBoardManufacturer"), s(&bios, "BaseBoardProduct")).trim().to_string()),
            ("BIOS".into(), format!("{} {}", s(&bios, "BIOSVendor"), s(&bios, "BIOSVersion")).trim().to_string()),
            ("BIOS date".into(), s(&bios, "BIOSReleaseDate")),
        ],
    ));

    let cpu0 = hklm(r"HARDWARE\DESCRIPTION\System\CentralProcessor\0");
    let logical = hklm(r"HARDWARE\DESCRIPTION\System\CentralProcessor").map(|k| k.subkeys().len()).unwrap_or(0);
    let mut kb = 0u64;
    let installed_ram = if unsafe { GetPhysicallyInstalledSystemMemory(&mut kb) }.is_ok() { crate::process::format_bytes(kb as f64 * 1024.0) } else { String::new() };
    let mut cpu_mem = vec![
        ("Processor".into(), s(&cpu0, "ProcessorNameString").trim().to_string()),
        ("Identifier".into(), s(&cpu0, "Identifier")),
        ("Rated speed".into(), cpu0.as_ref().and_then(|k| k.u32("~MHz")).map(|m| format!("{:.2} GHz", m as f32 / 1000.0)).unwrap_or_default()),
        ("Logical processors".into(), logical.to_string()),
        ("Installed memory".into(), installed_ram),
    ];
    if let Some(mhz) = super::smbios::memory_speed_mhz() {
        cpu_mem.push(("Memory speed".into(), super::smbios::format_speed(mhz)));
    }
    out.push(("Processor and memory", cpu_mem));

    let mut gpus = Vec::new();
    if let Some(class) = hklm(r"SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}") {
        for sub in class.subkeys().into_iter().filter(|s| s.len() == 4 && s.chars().all(|c| c.is_ascii_digit())) {
            let Some(k) = class.subkey(&sub) else { continue };
            let Some(desc) = k.string("DriverDesc") else { continue };
            let mem = match k.value("HardwareInformation.qwMemorySize") {
                Some(Value::U64(v)) => crate::process::format_bytes(v as f64),
                Some(Value::Bytes(b)) if b.len() >= 8 => crate::process::format_bytes(u64::from_le_bytes(b[..8].try_into().unwrap_or([0; 8])) as f64),
                _ => match k.value("HardwareInformation.MemorySize") {
                    Some(Value::U32(v)) => crate::process::format_bytes(v as f64),
                    Some(Value::Bytes(b)) if b.len() >= 4 => crate::process::format_bytes(u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f64),
                    _ => String::new(),
                },
            };
            let mut line = format!("driver {}", k.string("DriverVersion").unwrap_or_default());
            if !mem.is_empty() {
                line = format!("{mem}, {line}");
            }
            gpus.push((desc, line));
        }
    }
    if !gpus.is_empty() {
        out.push(("Display adapters", gpus));
    }
    for (_, rows) in out.iter_mut() {
        rows.retain(|(_, v)| !v.trim().is_empty());
    }
    Ok(out)
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
pub fn system_info() -> Result<Sections, String> {
    Err(format!("system information is not implemented on {}", crate::platform::os_name()))
}

/// What a reader found for one cache level (L1, L2 or L3) of the processor (#313).
///
/// A processor without an L3 cache is real (many older and small chips, Apple silicon), so
/// "none" must not look like "could not read", and neither may look like 0 (rules 33, 50). Two
/// kinds of "none" are kept apart, because a list without an entry does not prove the cache is
/// not there (a hypervisor that hides the L3, an ARM kernel or firmware that describes only some
/// levels):
/// * Windows (`parse_topology`) and Linux (`summarize_cpus`) can only give [`CacheSize::NoneListed`]:
///   the system's list of caches is complete as far as TMOP can tell, and has no entry of this level.
/// * macOS (`mac_caches`) gives [`CacheSize::KnownNone`] for the L3 of Apple silicon, which has none.
///   An Intel Mac gives neither.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CacheSize {
    /// The total bytes of all caches of this level (more than 0).
    Bytes(u64),
    /// Known that the processor has no cache of this level (Apple silicon's L3).
    KnownNone,
    /// The system answered with a list of caches that has no entry of this level. It says what
    /// the list holds, not that the processor has no such cache.
    NoneListed,
    /// No reading: the call failed, the folder could not be read, a size did not parse, or the
    /// system describes no caches at all. Also the value before the details are read.
    #[default]
    NoReading,
}

impl CacheSize {
    /// One level from what a reader found. `entries` is how many caches of this level the system
    /// listed, `total` their bytes added up (none when a size of one of them is missing or did not
    /// parse), `answered` whether the system gave a full answer that lists caches of other levels
    /// (each reader says when that is so).
    ///
    /// Rule: no entry of this level is "none listed" only when the system answered, else no reading;
    /// entries with a total of more than 0 bytes are that size; entries without a total, or with
    /// a total of 0 (no cache has 0 bytes), are no reading.
    pub fn of(entries: usize, total: Option<u64>, answered: bool) -> Self {
        match (entries, total) {
            (0, _) if answered => CacheSize::NoneListed,
            (0, _) => CacheSize::NoReading,
            (_, Some(n)) if n > 0 => CacheSize::Bytes(n),
            _ => CacheSize::NoReading,
        }
    }

    /// The size in bytes, if it is one.
    pub fn bytes(self) -> Option<u64> {
        match self {
            CacheSize::Bytes(n) => Some(n),
            _ => None,
        }
    }
}

/// Processor topology and platform facts shown under the CPU graph.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CpuDetails {
    pub sockets: usize,
    pub cores: usize,
    pub logical: usize,
    /// How many kinds of cores (efficiency classes) there are; 0 when not known.
    pub kinds: usize,
    /// All L1 / L2 / L3 caches, per level ([`CacheSize`]).
    pub l1: CacheSize,
    pub l2: CacheSize,
    pub l3: CacheSize,
    pub virtualization: Option<bool>,
    pub virtual_machine: bool,
    pub fast_startup: Option<bool>,
}

/// Parses a `GetLogicalProcessorInformationEx(RelationAll)` buffer.
///
/// Caches ([`CacheSize::of`]): the system answered when the buffer was read to its end (no
/// record cut short or with a bad size) and holds at least one `CACHE_RELATIONSHIP` record. Then
/// a level without a record is "none listed" (a processor without L3 lists no level-3 record, but
/// so does a hypervisor that passes only some records through). An
/// empty buffer, a buffer that breaks off, or one without any cache record (a hypervisor that
/// passes none through) is no reading for every level that has no record. A failed call gives
/// the default details, no reading for every level.
pub fn parse_topology(buf: &[u8]) -> CpuDetails {
    let mut d = CpuDetails::default();
    // Per level 1-3: (records, bytes added up); and whether any cache record (any level) came.
    let mut caches = [(0usize, 0u64); 3];
    let mut any_cache = false;
    let mut classes = std::collections::BTreeSet::new();
    let mut off = 0usize;
    while off + 8 <= buf.len() {
        let rel = u32::from_ne_bytes(buf[off..off + 4].try_into().unwrap_or([0; 4]));
        let size = u32::from_ne_bytes(buf[off + 4..off + 8].try_into().unwrap_or([0; 4])) as usize;
        if size < 8 || off + size > buf.len() {
            break;
        }
        match rel {
            0 => {
                d.cores += 1;
                // PROCESSOR_RELATIONSHIP: Flags, EfficiencyClass, Reserved[20], GroupCount, GroupMask[]
                if off + 8 + 24 + 16 <= buf.len() {
                    classes.insert(buf[off + 9]);
                    let group_count = u16::from_ne_bytes([buf[off + 8 + 22], buf[off + 8 + 23]]) as usize;
                    for g in 0..group_count {
                        let m = off + 8 + 24 + g * 16;
                        if m + 8 <= buf.len() {
                            d.logical += u64::from_ne_bytes(buf[m..m + 8].try_into().unwrap_or([0; 8])).count_ones() as usize;
                        }
                    }
                }
            }
            3 => d.sockets += 1,
            2 if off + 16 <= buf.len() => {
                // CACHE_RELATIONSHIP: Level u8, Associativity u8, LineSize u16, CacheSize u32
                let level = buf[off + 8];
                let size_b = u32::from_ne_bytes(buf[off + 12..off + 16].try_into().unwrap_or([0; 4])) as u64;
                any_cache = true;
                if let 1..=3 = level {
                    let c = &mut caches[level as usize - 1];
                    c.0 += 1;
                    c.1 = c.1.saturating_add(size_b);
                }
            }
            _ => {}
        }
        off += size;
    }
    // A list that breaks off may lack a kind.
    d.kinds = if off == buf.len() { classes.len() } else { 0 };
    let answered = off == buf.len() && any_cache;
    [d.l1, d.l2, d.l3] = caches.map(|(n, bytes)| CacheSize::of(n, Some(bytes), answered));
    d
}

/// The processors as Windows numbers them: how many groups there are (more than one with more than
/// 64 processors), and the efficiency class of each processor of group 0 (#337).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Layout {
    pub groups: usize,
    pub classes: Vec<u8>,
}

/// The [`Layout`] from a `GetLogicalProcessorInformationEx` buffer; `None` when it breaks off or
/// leaves out a processor of group 0.
#[cfg_attr(not(windows), allow(dead_code))]
fn parse_layout(buf: &[u8]) -> Option<Layout> {
    let mut groups = std::collections::BTreeSet::new();
    let mut classes = std::collections::BTreeMap::new();
    let mut off = 0usize;
    while off < buf.len() {
        let head = buf.get(off..off.checked_add(8)?)?;
        let rel = u32::from_ne_bytes(head[..4].try_into().ok()?);
        let size = u32::from_ne_bytes(head[4..].try_into().ok()?) as usize;
        let record = buf.get(off..off.checked_add(size.max(8))?)?;
        if rel == 0 {
            // PROCESSOR_RELATIONSHIP as in [`parse_topology`]; GROUP_AFFINITY: Mask u64, Group u16.
            let count = u16::from_ne_bytes(record.get(30..32)?.try_into().ok()?) as usize;
            for g in 0..count {
                let a = record.get(32 + g * 16..48 + g * 16)?;
                let mask = u64::from_ne_bytes(a[..8].try_into().ok()?);
                let group = u16::from_ne_bytes(a[8..10].try_into().ok()?);
                groups.insert(group);
                if group == 0 {
                    classes.extend((0..64usize).filter(|i| mask & (1 << i) != 0).map(|i| (i, record[9])));
                }
            }
        }
        off += record.len();
    }
    let whole = !classes.is_empty() && classes.keys().copied().eq(0..classes.len());
    whole.then(|| Layout { groups: groups.len(), classes: classes.into_values().collect() })
}

/// This PC's [`Layout`].
#[cfg(windows)]
pub fn processor_layout() -> Option<Layout> {
    parse_layout(&topology_bytes()?)
}

#[cfg(not(windows))]
pub fn processor_layout() -> Option<Layout> {
    None
}

/// The answer of `GetLogicalProcessorInformationEx(RelationAll)`.
#[cfg(windows)]
fn topology_bytes() -> Option<Vec<u8>> {
    use windows::Win32::System::SystemInformation::{GetLogicalProcessorInformationEx, RelationAll};
    let mut len = 0u32;
    // SAFETY: size query, then a read into an 8-byte aligned buffer of that size, of which `len`
    // bytes were written.
    unsafe {
        let _ = GetLogicalProcessorInformationEx(RelationAll, None, &mut len);
        let mut buf = vec![0u64; (len as usize).div_ceil(8) + 1];
        GetLogicalProcessorInformationEx(RelationAll, Some(buf.as_mut_ptr() as *mut _), &mut len).ok()?;
        Some(std::slice::from_raw_parts(buf.as_ptr() as *const u8, len as usize).to_vec())
    }
}

#[cfg(windows)]
pub fn cpu_details() -> CpuDetails {
    use super::winutil::{Key, View};
    use windows::Win32::System::Registry::HKEY_LOCAL_MACHINE;
    use windows::Win32::System::Threading::{IsProcessorFeaturePresent, PROCESSOR_FEATURE_ID};
    let mut d = topology_bytes().map(|b| parse_topology(&b)).unwrap_or_default();
    // PF_VIRT_FIRMWARE_ENABLED (21)
    d.virtualization = Some(unsafe { IsProcessorFeaturePresent(PROCESSOR_FEATURE_ID(21)) }.as_bool());
    let bios = Key::open(HKEY_LOCAL_MACHINE, r"HARDWARE\DESCRIPTION\System\BIOS", View::Default);
    let maker = bios.as_ref().and_then(|k| k.string("SystemManufacturer")).unwrap_or_default();
    let model = bios.as_ref().and_then(|k| k.string("SystemProductName")).unwrap_or_default();
    d.virtual_machine = parse::looks_virtual(&maker, &model);
    d.fast_startup = Key::open(HKEY_LOCAL_MACHINE, r"SYSTEM\CurrentControlSet\Control\Session Manager\Power", View::Default).and_then(|k| k.u32("HiberbootEnabled")).map(|v| v == 1);
    d
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
pub fn cpu_details() -> CpuDetails {
    CpuDetails::default()
}

/// Days since 1970 to `YYYY-MM-DD` (civil-from-days, UTC).
pub fn unix_date(secs: u64) -> String {
    let z = (secs / 86400) as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    format!("{:04}-{:02}-{:02}", if m <= 2 { y + 1 } else { y }, m, d)
}

pub fn services() -> Result<Vec<Service>, String> {
    super::drivers::read(super::drivers::Kind::Services)
}

/// Whether the places [`startup_apps`] reads can be read: a Startup folder that exists but cannot be
/// listed, or a machine without its always-present Run key, is an unread list and not an empty one.
#[cfg(windows)]
pub fn startup_readable() -> Result<(), String> {
    use super::winutil::{Key, View};
    use windows::Win32::System::Registry::HKEY_LOCAL_MACHINE;
    Key::open(HKEY_LOCAL_MACHINE, r"SOFTWARE\Microsoft\Windows\CurrentVersion\Run", View::Wow64_64).ok_or("the Run key could not be opened")?;
    for (var, sub) in [("APPDATA", r"Microsoft\Windows\Start Menu\Programs\Startup"), ("ProgramData", r"Microsoft\Windows\Start Menu\Programs\StartUp")] {
        let Some(dir) = std::env::var_os(var) else { return Err("a Startup folder is not known".into()) };
        folder_readable(&std::path::Path::new(&dir).join(sub))?;
    }
    Ok(())
}

#[cfg(not(windows))]
pub fn startup_readable() -> Result<(), String> {
    Ok(())
}

/// `Err` for a folder that is there but cannot be listed.
#[cfg_attr(not(windows), allow(dead_code))]
fn folder_readable(dir: &std::path::Path) -> Result<(), String> {
    match std::fs::read_dir(dir) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err("a Startup folder could not be read".into()),
        _ => Ok(()),
    }
}

#[cfg(windows)]
pub fn startup_apps() -> Result<Vec<StartupApp>, String> {
    use super::winutil::{Key, Value, View};
    use windows::Win32::System::Registry::{HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
    const RUN: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Run";
    let approved = |root: HKEY, sub: &str| -> Vec<(String, Value)> { Key::open(root, &format!(r"{STARTUP_APPROVED}\{sub}"), View::Default).map(|k| k.values()).unwrap_or_default() };
    let is_enabled = |list: &[(String, Value)], name: &str| -> bool {
        match list.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)) {
            Some((_, Value::Bytes(b))) => approved_enabled(b),
            _ => true,
        }
    };
    let mut out = Vec::new();
    let sources: [(HKEY, View, &str, &'static str); 3] = [
        (HKEY_CURRENT_USER, View::Default, "Registry: current user", "Run"),
        (HKEY_LOCAL_MACHINE, View::Wow64_64, "Registry: all users", "Run"),
        (HKEY_LOCAL_MACHINE, View::Wow64_32, "Registry: all users (32-bit)", "Run32"),
    ];
    for (root, view, label, approved_sub) in sources {
        let Some(k) = Key::open(root, RUN, view) else { continue };
        let appr = approved(root, approved_sub);
        for (name, v) in k.values() {
            let Value::Str(cmd) = v else { continue };
            if name.is_empty() {
                continue;
            }
            let path = command_path(&cmd);
            out.push(StartupApp {
                enabled: is_enabled(&appr, &name),
                publisher: super::drivers::file_version(&path).map(|v| v.company).unwrap_or_default(),
                switch: toggle::Switch::Approved { machine: root == HKEY_LOCAL_MACHINE, sub: approved_sub, name: name.clone() },
                name,
                command: cmd,
                location: label.into(),
            });
        }
    }
    let folders = [
        (std::env::var("APPDATA").ok().map(|a| format!(r"{a}\Microsoft\Windows\Start Menu\Programs\Startup")), "Startup folder: current user", HKEY_CURRENT_USER),
        (std::env::var("ProgramData").ok().map(|a| format!(r"{a}\Microsoft\Windows\Start Menu\Programs\StartUp")), "Startup folder: all users", HKEY_LOCAL_MACHINE),
    ];
    for (dir, label, root) in folders {
        let Some(dir) = dir else { continue };
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        let appr = approved(root, "StartupFolder");
        for e in rd.flatten() {
            let file = e.file_name().to_string_lossy().to_string();
            if file.eq_ignore_ascii_case("desktop.ini") {
                continue;
            }
            let name = file.rsplit_once('.').map(|(n, _)| n.to_string()).unwrap_or(file.clone());
            out.push(StartupApp {
                enabled: is_enabled(&appr, &file),
                publisher: String::new(),
                name,
                command: e.path().display().to_string(),
                location: label.into(),
                switch: toggle::Switch::Approved { machine: root == HKEY_LOCAL_MACHINE, sub: "StartupFolder", name: file.clone() },
            });
        }
    }
    out.sort_by(|a, b| b.enabled.cmp(&a.enabled).then(a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    Ok(out)
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
pub fn startup_apps() -> Result<Vec<StartupApp>, String> {
    Err(format!("startup apps are not implemented on {}", crate::platform::os_name()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A Startup folder that cannot be listed is an error, a missing one is just empty.
    #[test]
    fn an_unreadable_startup_folder_is_no_empty_one() {
        let d = crate::testenv::TempDir::new("startup");
        let f = d.join("f");
        std::fs::write(&f, b"x").unwrap();
        assert!(folder_readable(&f).is_err(), "not a folder that can be listed");
        std::fs::remove_file(&f).unwrap();
        assert!(folder_readable(&f).is_ok());
    }

    #[test]
    fn command_paths() {
        assert_eq!(command_path(r#""C:\Program Files\A\a.exe" --min"#), r"C:\Program Files\A\a.exe");
        assert_eq!(command_path(r"C:\Tools\b.exe /background"), r"C:\Tools\b.exe");
        assert_eq!(command_path(r"rundll32.exe shell32.dll,x"), "rundll32.exe");
    }

    #[test]
    fn approved_flags() {
        assert!(approved_enabled(&[2, 0, 0]));
        assert!(approved_enabled(&[6]));
        assert!(!approved_enabled(&[3, 0]));
        assert!(!approved_enabled(&[7]));
    }

    #[test]
    fn dates() {
        assert_eq!(unix_date(0), "1970-01-01");
        assert_eq!(unix_date(1_700_000_000), "2023-11-14");
    }

    /// A core record (size 48) with group mask 0b11 (two logical processors).
    fn core_record() -> Vec<u8> {
        let mut core = vec![0u8; 48];
        core[4..8].copy_from_slice(&48u32.to_ne_bytes());
        core[8 + 22] = 1;
        core[8 + 24..8 + 32].copy_from_slice(&3u64.to_ne_bytes());
        core
    }

    /// A `CACHE_RELATIONSHIP` record (size 48) of `level` and `bytes`.
    fn cache_record(level: u8, bytes: u32) -> Vec<u8> {
        let mut cache = vec![0u8; 48];
        cache[0..4].copy_from_slice(&2u32.to_ne_bytes());
        cache[4..8].copy_from_slice(&48u32.to_ne_bytes());
        cache[8] = level;
        cache[12..16].copy_from_slice(&bytes.to_ne_bytes());
        cache
    }

    /// A package record (size 48).
    fn package_record() -> Vec<u8> {
        let mut pkg = vec![0u8; 48];
        pkg[0..4].copy_from_slice(&3u32.to_ne_bytes());
        pkg[4..8].copy_from_slice(&48u32.to_ne_bytes());
        pkg
    }

    fn topology(caches: &[(u8, u32)]) -> Vec<u8> {
        let mut buf = core_record();
        for &(level, bytes) in caches {
            buf.extend(cache_record(level, bytes));
        }
        buf.extend(package_record());
        buf
    }

    #[test]
    fn topology_parsing() {
        // One core, one L2 cache record and one package (made-up sizes).
        let d = parse_topology(&topology(&[(2, 1 << 20)]));
        assert_eq!((d.cores, d.logical, d.sockets, d.l2), (1, 2, 1, CacheSize::Bytes(1 << 20)));
        // Every level listed: each is the sum of its records.
        let d = parse_topology(&topology(&[(1, 32 << 10), (1, 32 << 10), (2, 1 << 20), (3, 16 << 20)]));
        assert_eq!((d.l1, d.l2, d.l3), (CacheSize::Bytes(64 << 10), CacheSize::Bytes(1 << 20), CacheSize::Bytes(16 << 20)));
    }

    /// The kinds of cores are the different efficiency classes, and unknown from a cut list (#337).
    #[test]
    fn topology_counts_the_kinds_of_cores() {
        let core = |class: u8| {
            let mut r = core_record();
            r[9] = class;
            r
        };
        let mut buf = [core(0), core(0)].concat();
        assert_eq!(parse_topology(&buf).kinds, 1);
        buf.extend(core(1));
        assert_eq!(parse_topology(&buf).kinds, 2);
        buf.extend([0; 10]);
        assert_eq!(parse_topology(&buf).kinds, 0);
        assert_eq!(parse_topology(&[]).kinds, 0);
    }

    /// Each processor of group 0 has the class of its core; a second group is counted (#337).
    #[test]
    fn the_layout_gives_each_processors_class() {
        let core = |class: u8, mask: u64, group: u16| {
            let mut r = core_record();
            r[9] = class;
            r[32..40].copy_from_slice(&mask.to_ne_bytes());
            r[40..42].copy_from_slice(&group.to_ne_bytes());
            r
        };
        let layout = |groups, classes: &[u8]| Some(Layout { groups, classes: classes.to_vec() });
        let mut buf = [core(1, 0b11, 0), package_record(), core(0, 0b100, 0), core(0, 0b1000, 0)].concat();
        assert_eq!(parse_layout(&buf), layout(1, &[1, 1, 0, 0]));
        for n in (1..buf.len()).filter(|n| n % 48 != 0) {
            assert_eq!(parse_layout(&buf[..n]), None, "{n} bytes");
        }
        buf.extend(core(0, 0b1, 1));
        assert_eq!(parse_layout(&buf), layout(2, &[1, 1, 0, 0]));
        assert_eq!(parse_layout(&core(0, 0b101, 0)), None, "a processor is missing");
        assert_eq!(parse_layout(&[]), None);
        #[cfg(windows)]
        assert!(processor_layout().is_some_and(|l| l.groups >= 1 && !l.classes.is_empty()));
    }

    /// The three states per level from the topology call (#313).
    #[test]
    fn topology_cache_states() {
        use CacheSize::{Bytes, NoneListed, NoReading};
        // A processor without L3: the call lists L1 and L2 only.
        let d = parse_topology(&topology(&[(1, 48 << 10), (2, 2 << 20)]));
        assert_eq!((d.l1, d.l2, d.l3), (Bytes(48 << 10), Bytes(2 << 20), NoneListed));
        // A level-4 record alone (eDRAM) is an answer too: L1-L3 have none.
        let d = parse_topology(&topology(&[(4, 64 << 20)]));
        assert_eq!((d.l1, d.l2, d.l3), (NoneListed, NoneListed, NoneListed));
        // No cache record at all (a hypervisor that passes none through): no reading.
        let d = parse_topology(&topology(&[]));
        assert_eq!((d.cores, d.l1, d.l2, d.l3), (1, NoReading, NoReading, NoReading));
        // The call failed: the reader uses the default details, an empty buffer gives the same.
        assert_eq!((CpuDetails::default().l3, parse_topology(&[]).l3), (NoReading, NoReading));
        // A buffer that breaks off (a record whose size runs past the end): not a full answer.
        let mut cut = topology(&[(1, 48 << 10), (2, 2 << 20)]);
        cut.extend(&cache_record(3, 8 << 20)[..20]); // says 48 bytes, has 20
        let d = parse_topology(&cut);
        assert_eq!((d.l1, d.l2, d.l3), (Bytes(48 << 10), Bytes(2 << 20), NoReading));
        // A cache record of 0 bytes: no cache has 0 bytes, so no reading.
        let d = parse_topology(&topology(&[(1, 48 << 10), (3, 0)]));
        assert_eq!((d.l1, d.l2, d.l3), (Bytes(48 << 10), NoneListed, NoReading));
    }

    /// The rule of [`CacheSize::of`] on its own.
    #[test]
    fn cache_size_of() {
        use CacheSize::{Bytes, NoneListed, NoReading};
        assert_eq!(CacheSize::of(2, Some(64), true), Bytes(64));
        assert_eq!(CacheSize::of(2, Some(64), false), Bytes(64));
        assert_eq!(CacheSize::of(0, Some(0), true), NoneListed);
        assert_eq!(CacheSize::of(0, None, true), NoneListed);
        assert_eq!(CacheSize::of(0, Some(0), false), NoReading);
        assert_eq!(CacheSize::of(1, None, true), NoReading);
        assert_eq!(CacheSize::of(1, Some(0), true), NoReading);
        assert_eq!(CacheSize::default(), NoReading);
        assert_eq!((Bytes(5).bytes(), NoneListed.bytes(), NoReading.bytes()), (Some(5), None, None));
    }

    #[cfg(windows)]
    #[test]
    fn live_cpu_details() {
        let d = cpu_details();
        assert!(d.cores >= 1 && d.logical >= d.cores && d.sockets >= 1);
    }

    #[cfg(windows)]
    #[test]
    fn system_info_has_os_section() {
        let s = system_info().unwrap();
        assert_eq!(s[0].0, "Operating system");
        assert!(s[0].1.iter().any(|(k, _)| k == "OS build"));
        let _ = startup_apps().unwrap();
    }
}
