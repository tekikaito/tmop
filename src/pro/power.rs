//! Power & frequency: active power scheme, processor power policy, battery state.
//!
//! Sources: `PowerGetActiveScheme` and
//! `PowerRead{AC,DC}ValueIndex` for the processor policy, `GetSystemPowerStatus` and
//! `CallNtPowerInformation(SystemBatteryState)` for the battery, the battery driver's
//! `IOCTL_BATTERY_QUERY_INFORMATION` for its health (design capacity, cycles). Per-core clocks
//! come from the sampler (`CallNtPowerInformation(ProcessorInformation)`).
//!
//! Linux reads `/sys/class/power_supply`, power-profiles-daemon (else the ACPI platform
//! profile) as the schemes and the cpufreq policies (no AC/DC split); macOS reads `pmset`
//! (settings per power source, Low Power Mode as the scheme) and `ioreg` for the charge rate
//! and the battery health.

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
pub mod parse;
pub mod windecode;

#[cfg(windows)]
mod win;

use crate::metrics::reading::Reading;

#[cfg(target_os = "linux")]
pub use linux::read;
#[cfg(target_os = "macos")]
pub use macos::read;

/// Defines an enum whose variants each have an English name; the page has the words of the other languages (#398).
macro_rules! named {
    ($(#[$doc:meta])* $name:ident { $($variant:ident = $text:expr),* $(,)? }) => {
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum $name { $($variant),* }

        impl $name {
            #[cfg(test)]
            pub const ALL: &[Self] = &[$(Self::$variant),*];

            pub const fn name(self) -> &'static str {
                match self { $(Self::$variant => $text),* }
            }
        }
    };
}

named! {
    /// A setting of the policy table.
    Setting {
        MinState = "Minimum processor state",
        MaxState = "Maximum processor state",
        EnergyPreference = "Energy performance preference",
        BoostMode = "Performance boost mode",
        Cooling = "System cooling policy",
        SleepAfter = "Sleep after",
        ScalingDriver = "Scaling driver",
        Governor = "Governor",
        MinFrequency = "Minimum frequency",
        MaxFrequency = "Maximum frequency",
        Boost = "Performance boost",
        DisplaySleepAfter = "Display sleep after",
        DiskSleepAfter = "Disk sleep after",
        LowPowerMode = "Low Power Mode",
        PowerNap = "Power Nap",
        WakeForNetwork = "Wake for network access",
    }
}

named! {
    /// A value of the policy table that is a word.
    PolicyWord {
        Disabled = "Disabled",
        Enabled = "Enabled",
        Aggressive = "Aggressive",
        EfficientEnabled = "Efficient enabled",
        EfficientAggressive = "Efficient aggressive",
        AggressiveAtGuaranteed = "Aggressive at guaranteed",
        EfficientAggressiveAtGuaranteed = "Efficient aggressive at guaranteed",
        Unknown = "Unknown",
        Passive = "Passive",
        Active = "Active",
        Never = "Never",
        On = "On",
        Off = "Off",
    }
}

/// A value of the policy table.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum PolicyValue {
    /// The OS has no such value (no AC/DC split on Linux).
    #[default]
    Empty,
    /// The OS has it and did not give it.
    Missing,
    /// A figure, or a name as the system gives it.
    Figure(String),
    Word(PolicyWord),
    /// The energy performance preference in percent, 0 for performance.
    Preference(u32),
}

impl PolicyValue {
    pub fn is_empty(&self) -> bool {
        *self == Self::Empty
    }

    /// In English.
    pub fn text(&self) -> String {
        match self {
            Self::Empty => String::new(),
            Self::Missing => crate::metrics::reading::NONE_TEXT.into(),
            Self::Figure(text) => text.clone(),
            Self::Word(word) => word.name().into(),
            Self::Preference(v) => format!("{v}% {}", if *v <= 25 { "(performance)" } else if *v >= 75 { "(efficiency)" } else { "(balanced)" }),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PolicyRow {
    pub setting: Setting,
    pub ac: PolicyValue,
    /// Empty when the OS has one value for both sources (Linux).
    pub dc: PolicyValue,
}

/// Where the reading comes from and where to change it (the page's footer).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Note {
    #[default]
    None,
    Windows,
    /// Linux: power-profiles-daemon.
    Daemon,
    /// Linux: the ACPI platform profile.
    PlatformProfile,
    /// Linux: neither.
    NoProfiles,
    /// macOS.
    Pmset,
}

impl Note {
    #[cfg(test)]
    pub const ALL: [Self; 6] = [Self::None, Self::Windows, Self::Daemon, Self::PlatformProfile, Self::NoProfiles, Self::Pmset];

    /// In English.
    pub const fn text(self) -> &'static str {
        match self {
            Self::None => "",
            Self::Windows => "The active plan is read from powercfg; switch plans in Windows settings.",
            Self::Daemon => "Profiles from power-profiles-daemon; switch them in the desktop's power settings or with powerprofilesctl.",
            Self::PlatformProfile => "Profiles from the ACPI platform profile; switch them in the desktop's power settings or with powerprofilesctl.",
            Self::NoProfiles => "Read from sysfs. No power profiles are offered (power-profiles-daemon is not running).",
            Self::Pmset => "Read from pmset; change these in System Settings \u{2192} Battery (or Energy).",
        }
    }
}

/// One battery, or several summed as the system does. Every figure is a reading that can be
/// missing (#243, rule 49): `None` where the system does not report it or reports its "unknown"
/// value, never 0. Read through the accessors, which give it as a [`Reading`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Battery {
    /// Charge in percent, 0-100; `None` when unknown (Windows 255) or out of range.
    pub percent: Option<u8>,
    pub charging: bool,
    /// Positive while charging, negative while discharging (mW); `None` when the system gives
    /// no rate (Windows `BATTERY_UNKNOWN_RATE`, no `power_now`/`current_now`, no amperage). A 0
    /// is a rate the system reported.
    pub rate_mw: Option<i32>,
    pub remaining_mwh: Option<u32>,
    pub full_mwh: Option<u32>,
    pub seconds_left: Option<u32>,
    /// Design capacity (mWh), summed over several batteries; `None` when unknown.
    pub design_mwh: Option<u32>,
    /// Charge cycles of a single battery; `None` when not reported (a count of 0 is unknown).
    pub cycles: Option<u32>,
    /// Health in percent where the driver's capacities are relative units rather than mWh
    /// (Windows `BATTERY_CAPACITY_RELATIVE`); then `design_mwh` is `None`.
    pub relative_health: Option<u32>,
}

impl Battery {
    /// Full-charge against design capacity in percent; `None` when either is unknown.
    pub fn health(&self) -> Option<u32> {
        match self.design_mwh {
            Some(design) => health_percent(self.full_mwh?, design),
            None => self.relative_health,
        }
    }

    /// The charge in percent: measured; no reading when unknown or out of 0-100.
    pub fn charge(&self) -> Reading<u32> {
        Reading::measured(self.percent.filter(|p| *p <= 100).map(u32::from))
    }

    /// The charge or discharge rate in watts (negative while discharging): measured.
    pub fn rate_w(&self) -> Reading<f32> {
        Reading::measured(self.rate_mw.map(|mw| mw as f32 / 1000.0))
    }

    /// The energy left, mWh: measured.
    pub fn remaining(&self) -> Reading<u32> {
        Reading::measured(self.remaining_mwh)
    }

    /// The energy when full, mWh: measured (the fuel gauge's learned figure).
    pub fn full(&self) -> Reading<u32> {
        Reading::measured(self.full_mwh)
    }

    /// The time left (or to full), seconds: the system's estimate at the present rate.
    pub fn time_left(&self) -> Reading<u32> {
        Reading::estimated(self.seconds_left)
    }
}

/// `full` against `design` in percent, rounded and not clamped (new cells often exceed 100%);
/// `None` when either is 0.
pub fn health_percent(full: u32, design: u32) -> Option<u32> {
    (full > 0 && design > 0).then(|| ((full as u64 * 200 + design as u64) / (design as u64 * 2)) as u32)
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PowerInfo {
    pub scheme_name: String,
    pub scheme_guid: String,
    /// (guid or profile id, name, active); may be empty.
    pub schemes: Vec<(String, String, bool)>,
    pub policy: Vec<PolicyRow>,
    pub ac_online: Option<bool>,
    pub battery: Option<Battery>,
    /// Where this was read and where to change it (the page's footer).
    pub note: Note,
}

/// The page footer before the first read: the Windows source (elsewhere the back end's note).
pub const DEFAULT_NOTE: Note = if cfg!(windows) { Note::Windows } else { Note::None };

/// What the OS calls a power scheme, singular and plural: "Power plan" on Windows,
/// "Power profile" on Linux, "Energy mode" on macOS.
pub const fn scheme_words() -> (&'static str, &'static str) {
    if cfg!(target_os = "linux") {
        ("Power profile", "profiles")
    } else if cfg!(target_os = "macos") {
        ("Energy mode", "modes")
    } else {
        ("Power plan", "plans")
    }
}

/// What a processor policy value means.
pub fn describe(setting: Setting, v: u32) -> PolicyValue {
    use PolicyWord::*;
    match setting {
        Setting::BoostMode => PolicyValue::Word(match v {
            0 => Disabled,
            1 => Enabled,
            2 => Aggressive,
            3 => EfficientEnabled,
            4 => EfficientAggressive,
            5 => AggressiveAtGuaranteed,
            6 => EfficientAggressiveAtGuaranteed,
            _ => Unknown,
        }),
        Setting::Cooling => PolicyValue::Word(if v == 0 { Passive } else { Active }),
        Setting::EnergyPreference => PolicyValue::Preference(v),
        Setting::SleepAfter | Setting::DisplaySleepAfter | Setting::DiskSleepAfter if v == 0 => PolicyValue::Word(Never),
        Setting::SleepAfter | Setting::DisplaySleepAfter | Setting::DiskSleepAfter if v.is_multiple_of(3600) => PolicyValue::Figure(format!("{} h", v / 3600)),
        Setting::SleepAfter | Setting::DisplaySleepAfter | Setting::DiskSleepAfter => PolicyValue::Figure(format!("{} min", v / 60)),
        _ => PolicyValue::Figure(format!("{v}%")),
    }
}

/// The CPU limits the active power plan sets for the power source in use (#337). `None` in a field:
/// the plan sets no such limit.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PlanCaps {
    /// The maximum processor state, when below 100 %.
    pub max_state_pct: Option<u32>,
    /// The maximum processor frequency, MHz.
    pub max_mhz: Option<u32>,
    pub on_battery: bool,
}

/// The limits from the plan's values: the maximum state and the maximum frequency, each for the two
/// kinds of cores Windows knows. On a CPU with one kind (`kinds`) the second value does nothing and
/// is ignored; with more, or when that is not known, there is a limit only when both values are one,
/// and the higher counts, so no core is said to be limited that is not. A state of 100 % or more
/// and a frequency of 0 are no limit.
#[cfg_attr(not(windows), allow(dead_code))]
fn caps_of(states: [Option<u32>; 2], freqs: [Option<u32>; 2], kinds: usize, on_battery: bool) -> PlanCaps {
    let of_all = |v: [Option<u32>; 2], is_limit: fn(u32) -> bool| {
        let [first, second] = v.map(|x| x.filter(|x| is_limit(*x)));
        if kinds == 1 { first } else { first.zip(second).map(|(a, b)| a.max(b)) }
    };
    PlanCaps { max_state_pct: of_all(states, |p| p < 100), max_mhz: of_all(freqs, |f| f > 0), on_battery }
}

/// Of a setting's two values the one for the power source in use.
#[cfg_attr(not(windows), allow(dead_code))]
fn in_use<T>(mains: bool, ac: T, dc: T) -> T {
    if mains { ac } else { dc }
}

/// The CPU's kinds of cores, read once.
#[cfg(windows)]
fn core_kinds() -> usize {
    static KINDS: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *KINDS.get_or_init(|| super::inventory::cpu_details().kinds)
}

/// The active plan's CPU limits; `None` when the plan, its maximum state or the power source in use
/// cannot be read. Reading only.
#[cfg(windows)]
pub fn plan_caps() -> Option<PlanCaps> {
    use windows::core::GUID;
    use windows::Win32::System::Power::{PowerReadACValueIndex, PowerReadDCValueIndex};
    const SUB_PROCESSOR: GUID = GUID::from_u128(0x54533251_82be_4824_96c1_47b60b740d00);
    // PROCTHROTTLEMAX and PROCTHROTTLEMAX1, PROCFREQMAX and PROCFREQMAX1.
    const STATES: [GUID; 2] = [GUID::from_u128(0xbc5038f7_23e0_4960_96da_33abaf5935ec), GUID::from_u128(0xbc5038f7_23e0_4960_96da_33abaf5935ed)];
    const FREQS: [GUID; 2] = [GUID::from_u128(0x75b0ae3f_bce0_45a7_8c89_c9611c25e100), GUID::from_u128(0x75b0ae3f_bce0_45a7_8c89_c9611c25e101)];
    let mains = windecode::decode_power_status(&power_status_bytes()?)?.0?;
    let plan = active_scheme()?;
    let value = |setting: &GUID| {
        let (mut ac, mut dc) = (0u32, 0u32);
        // SAFETY: plain reads into u32 outputs.
        let ac_ok = unsafe { PowerReadACValueIndex(None, Some(&plan), Some(&SUB_PROCESSOR), Some(setting), &mut ac) }.0 == 0;
        // SAFETY: as above.
        let dc_ok = unsafe { PowerReadDCValueIndex(None, Some(&plan), Some(&SUB_PROCESSOR), Some(setting), &mut dc) } == 0;
        in_use(mains, ac_ok.then_some(ac), dc_ok.then_some(dc))
    };
    let states = STATES.each_ref().map(value);
    states[0]?;
    Some(caps_of(states, FREQS.each_ref().map(value), core_kinds(), !mains))
}

#[cfg(not(windows))]
pub fn plan_caps() -> Option<PlanCaps> {
    None
}

/// The active power scheme's id.
#[cfg(windows)]
fn active_scheme() -> Option<windows::core::GUID> {
    use windows::Win32::Foundation::{LocalFree, HLOCAL};
    let mut p: *mut windows::core::GUID = std::ptr::null_mut();
    // SAFETY: PowerGetActiveScheme allocates a GUID that we free with LocalFree.
    unsafe {
        if windows::Win32::System::Power::PowerGetActiveScheme(None, &mut p).0 != 0 || p.is_null() {
            return None;
        }
        let g = *p;
        let _ = LocalFree(Some(HLOCAL(p as *mut _)));
        Some(g)
    }
}

#[cfg(windows)]
pub fn read() -> Result<PowerInfo, String> {
    use windows::core::GUID;
    use windows::Win32::System::Power::{
        PowerEnumerate, PowerReadACValueIndex, PowerReadDCValueIndex, PowerReadFriendlyName, ACCESS_SCHEME,
    };

    const SUB_PROCESSOR: GUID = GUID::from_u128(0x54533251_82be_4824_96c1_47b60b740d00);
    const SUB_SLEEP: GUID = GUID::from_u128(0x238c9fa8_0aad_41ed_83f4_97be242c8f20);
    let settings: [(Setting, GUID, GUID); 6] = [
        (Setting::MinState, SUB_PROCESSOR, GUID::from_u128(0x893dee8e_2bef_41e0_89c6_b55d0929964c)),
        (Setting::MaxState, SUB_PROCESSOR, GUID::from_u128(0xbc5038f7_23e0_4960_96da_33abaf5935ec)),
        (Setting::EnergyPreference, SUB_PROCESSOR, GUID::from_u128(0x36687f9e_e3a5_4dbf_b1dc_15eb381c6863)),
        (Setting::BoostMode, SUB_PROCESSOR, GUID::from_u128(0xbe337238_0d82_4146_a960_4f3749d470c7)),
        (Setting::Cooling, SUB_PROCESSOR, GUID::from_u128(0x94d3a615_a899_4ac5_ae2b_e4d8f634367f)),
        (Setting::SleepAfter, SUB_SLEEP, GUID::from_u128(0x29f6c1db_86da_48c5_9fdb_f2b67b1f44da)),
    ];

    fn guid_text(g: &GUID) -> String {
        format!("{:?}", g).to_lowercase()
    }

    fn friendly(g: &GUID) -> String {
        let mut size = 0u32;
        // SAFETY: size query, then a read into a buffer of that size.
        unsafe {
            let _ = PowerReadFriendlyName(None, Some(g), None, None, None, &mut size);
            if size == 0 || size > 4096 {
                return String::new();
            }
            let mut buf = vec![0u8; size as usize];
            if PowerReadFriendlyName(None, Some(g), None, None, Some(buf.as_mut_ptr()), &mut size).0 != 0 {
                return String::new();
            }
            let w: Vec<u16> = buf.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
            super::winutil::from_wide(&w)
        }
    }

    let mut info = PowerInfo { note: DEFAULT_NOTE, ..Default::default() };
    let active = active_scheme();
    if let Some(g) = active {
        info.scheme_guid = guid_text(&g);
        info.scheme_name = friendly(&g);
        for (what, sub, setting) in settings.iter() {
            let mut ac = 0u32;
            let mut dc = 0u32;
            // SAFETY: plain reads into u32 outputs.
            let ok_ac = unsafe { PowerReadACValueIndex(None, Some(&g), Some(sub), Some(setting), &mut ac) }.0 == 0;
            let ok_dc = unsafe { PowerReadDCValueIndex(None, Some(&g), Some(sub), Some(setting), &mut dc) } == 0;
            if ok_ac || ok_dc {
                info.policy.push(PolicyRow {
                    setting: *what,
                    ac: if ok_ac { describe(*what, ac) } else { PolicyValue::Missing },
                    dc: if ok_dc { describe(*what, dc) } else { PolicyValue::Missing },
                });
            }
        }
    }
    // All schemes.
    for i in 0..32u32 {
        let mut g = GUID::zeroed();
        let mut size = std::mem::size_of::<GUID>() as u32;
        // SAFETY: the buffer is a GUID of the size passed.
        let st = unsafe { PowerEnumerate(None, None, None, ACCESS_SCHEME, i, Some(&mut g as *mut GUID as *mut u8), &mut size) };
        if st.0 != 0 {
            break;
        }
        info.schemes.push((guid_text(&g), friendly(&g), Some(g) == active));
    }
    // AC line and battery.
    if let Some((ac, status)) = power_status_bytes().and_then(|b| windecode::decode_power_status(&b)) {
        info.ac_online = ac;
        let state = (status.battery_flag != 128 && status.battery_flag != 255).then(battery_state_bytes).flatten().and_then(|b| windecode::decode_battery_state(&b));
        info.battery = parse::windows_battery(status, state).map(|mut b| {
            parse::apply_cells(&mut b, &win::health());
            b
        });
    }
    Ok(info)
}

/// `GetSystemPowerStatus`' reply as bytes (`SYSTEM_POWER_STATUS`), for `windecode`.
#[cfg(windows)]
pub(crate) fn power_status_bytes() -> Option<[u8; windecode::SYSTEM_POWER_STATUS]> {
    use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
    let mut st = SYSTEM_POWER_STATUS::default();
    // SAFETY: writes the struct.
    unsafe { GetSystemPowerStatus(&mut st) }.ok()?;
    let mut b = [st.ACLineStatus, st.BatteryFlag, st.BatteryLifePercent, st.SystemStatusFlag, 0, 0, 0, 0, 0, 0, 0, 0];
    b[4..8].copy_from_slice(&st.BatteryLifeTime.to_le_bytes());
    b[8..12].copy_from_slice(&st.BatteryFullLifeTime.to_le_bytes());
    Some(b)
}

/// `CallNtPowerInformation(SystemBatteryState)`'s reply as bytes (`SYSTEM_BATTERY_STATE`), for
/// `windecode`.
#[cfg(windows)]
pub(crate) fn battery_state_bytes() -> Option<[u8; windecode::SYSTEM_BATTERY_STATE]> {
    use windows::Win32::System::Power::{CallNtPowerInformation, SystemBatteryState};
    // u64 storage keeps the buffer aligned for the structure's u32 fields, as the other callers do.
    let mut buf = [0u64; windecode::SYSTEM_BATTERY_STATE / 8];
    // SAFETY: the output buffer is SYSTEM_BATTERY_STATE's size; the structure has no pointers.
    unsafe { CallNtPowerInformation(SystemBatteryState, None, 0, Some(buf.as_mut_ptr().cast()), windecode::SYSTEM_BATTERY_STATE as u32) }.ok().ok()?;
    let mut b = [0u8; windecode::SYSTEM_BATTERY_STATE];
    for (chunk, w) in b.as_chunks_mut::<8>().0.iter_mut().zip(buf) {
        chunk.copy_from_slice(&w.to_ne_bytes());
    }
    Some(b)
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
pub fn read() -> Result<PowerInfo, String> {
    Err(format!("power information is not implemented on {}", crate::platform::os_name()))
}

/// What powers the machine now, for the low-power mode's "on battery" (#194).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// No system battery, or none that can be read: the battery option is not offered.
    NoBattery,
    /// A battery, and the machine runs on mains power (or that cannot be told).
    Mains,
    /// Running on the battery.
    Battery,
}

/// The power source from what [`read`]'s parsers give: whether mains power is on, and whether
/// a battery was found. A battery with unknown mains counts as on mains, so an unreadable state
/// never turns the mode on.
pub fn source_of(ac_online: Option<bool>, battery: bool) -> Source {
    match (battery, ac_online) {
        (false, _) => Source::NoBattery,
        (true, Some(false)) => Source::Battery,
        (true, _) => Source::Mains,
    }
}

/// The power source, cheaply: `GetSystemPowerStatus` on Windows, `/sys/class/power_supply` on
/// Linux, `pmset -g batt` on macOS (a short process; called at most every half minute).
#[cfg(windows)]
pub fn source() -> Source {
    use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
    let mut st = SYSTEM_POWER_STATUS::default();
    // SAFETY: writes the struct only.
    if unsafe { GetSystemPowerStatus(&mut st) }.is_err() {
        return Source::NoBattery;
    }
    // BatteryFlag 128: no system battery; 255: unknown. ACLineStatus 0 offline, 1 online, 255 unknown.
    let battery = st.BatteryFlag != 128 && st.BatteryFlag != 255;
    let ac = match st.ACLineStatus {
        0 => Some(false),
        1 => Some(true),
        _ => None,
    };
    source_of(ac, battery)
}

#[cfg(target_os = "linux")]
pub fn source() -> Source {
    linux::source()
}

#[cfg(target_os = "macos")]
pub fn source() -> Source {
    match crate::platform::run_capture("pmset", &["-g", "batt"], std::time::Duration::from_secs(3)) {
        Ok(text) => {
            let (ac, battery) = parse::parse_pmset_batt(&text);
            source_of(ac, battery.is_some())
        }
        Err(_) => Source::NoBattery,
    }
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
pub fn source() -> Source {
    Source::NoBattery
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plan_limits_are_the_lower_of_the_two_and_only_real_ones() {
        let caps = |max_state_pct, max_mhz| PlanCaps { max_state_pct, max_mhz, on_battery: false };
        assert_eq!(caps_of([Some(100), Some(100)], [Some(0), Some(0)], 1, false), PlanCaps::default());
        assert_eq!(caps_of([Some(99), None], [Some(0), None], 1, true), PlanCaps { max_state_pct: Some(99), max_mhz: None, on_battery: true });
        assert_eq!(caps_of([None, None], [None, None], 2, false), PlanCaps::default());
        // One kind of core: the value for the second kind does nothing.
        assert_eq!(caps_of([Some(100), Some(60)], [Some(0), Some(1800)], 1, false), caps(None, None));
        assert_eq!(caps_of([Some(70), Some(60)], [Some(2400), Some(1800)], 1, false), caps(Some(70), Some(2400)));
        // Two kinds: a limit on one of them only is none, else the higher one counts.
        for kinds in [0, 2, 3] {
            assert_eq!(caps_of([Some(100), Some(60)], [Some(2400), Some(0)], kinds, false), caps(None, None));
            assert_eq!(caps_of([Some(50), Some(100)], [None, Some(1800)], kinds, false), caps(None, None));
            assert_eq!(caps_of([Some(50), Some(60)], [Some(2400), Some(1800)], kinds, false), caps(Some(60), Some(2400)));
        }
        assert_eq!((in_use(true, 1, 2), in_use(false, 1, 2)), (1, 2));
    }

    /// The real plan answers; only its limits are looked at, nothing is changed.
    #[cfg(windows)]
    #[test]
    fn the_live_plan_gives_only_real_limits() {
        // None where Windows does not say what powers the machine (some virtual machines).
        println!("plan read: {}", plan_caps().is_some());
        if let Some(c) = plan_caps() {
            assert!(c.max_state_pct.is_none_or(|p| p < 100) && c.max_mhz.is_none_or(|f| f > 0));
        }
    }

    #[test]
    fn descriptions() {
        assert_eq!(describe(Setting::MaxState, 100).text(), "100%");
        assert_eq!(describe(Setting::BoostMode, 2).text(), "Aggressive");
        assert_eq!(describe(Setting::SleepAfter, 0).text(), "Never");
        assert_eq!(describe(Setting::SleepAfter, 1800).text(), "30 min");
        assert!(describe(Setting::EnergyPreference, 0).text().contains("performance"));
    }

    #[test]
    fn health_rounding() {
        assert_eq!(health_percent(41_200, 47_500), Some(87)); // 86.74
        assert_eq!(health_percent(42_750, 50_000), Some(86)); // 85.5 rounds up
        assert_eq!(health_percent(42_740, 50_000), Some(85)); // 85.48
        assert_eq!(health_percent(52_000, 50_000), Some(104)); // above design, not clamped
        assert_eq!(health_percent(u32::MAX, u32::MAX), Some(100));
        assert_eq!(health_percent(0, 50_000), None);
        assert_eq!(health_percent(41_200, 0), None);
        let b = Battery { full_mwh: Some(41_200), design_mwh: Some(47_500), relative_health: Some(50), ..Default::default() };
        assert_eq!(b.health(), Some(87), "mWh capacities win over a relative health");
        assert_eq!(Battery { design_mwh: None, ..b.clone() }.health(), Some(50));
        assert_eq!(Battery::default().health(), None);
    }

    #[cfg(windows)]
    #[test]
    fn reads_active_scheme() {
        let p = read().unwrap();
        assert!(!p.scheme_guid.is_empty());
        assert!(p.schemes.iter().any(|s| s.2), "active scheme listed");
    }
}
