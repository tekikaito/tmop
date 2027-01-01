//! Windows metric collection.

use super::clock::{clock_base, clock_mhz};
use super::windecode::{self, adapter_memory, aggregate_gpu, per_core_perf_mhz, process_memory};
use super::common::{cpu_brand, disk_deltas, fold_adapters, gpu_sources, gpu_thermal, merge_sensors, offer_hwinfo_temps, parse_luid, wddm_poll, group_disks, TempPoll, net_delta, pdh_disks, tick_delta_pct, volumes_storage, windows_drive, DiskCounters, DiskUse, EngineUse, GpuMemory, KnownAdapter, NetMark, Storage, Ticks};
use super::nvml::Nvml;
use super::*;
use crate::process::{Enumerator, ProcessRow};
use std::collections::{HashMap, HashSet};
use windows::core::PCWSTR;
use windows::Win32::Foundation::FILETIME;
use windows::Win32::NetworkManagement::IpHelper::{FreeMibTable, GetIfTable2, MIB_IF_TABLE2};
use windows::Win32::System::Performance::{
    PdhAddEnglishCounterW, PdhCloseQuery, PdhCollectQueryData, PdhGetFormattedCounterArrayW,
    PdhGetFormattedCounterValue, PdhGetRawCounterArrayW, PdhOpenQueryW, PDH_FMT, PDH_FMT_COUNTERVALUE, PDH_FMT_COUNTERVALUE_ITEM_W, PDH_HCOUNTER, PDH_HQUERY, PDH_RAW_COUNTER_ITEM_W,
};

/// PDH_FMT_DOUBLE | PDH_FMT_NOCAP100
const FMT: PDH_FMT = PDH_FMT(0x0000_0200 | 0x0000_8000);
use windows::Win32::System::Power::{CallNtPowerInformation, ProcessorInformation};
use windows::Win32::System::SystemInformation::{GetSystemInfo, GetTickCount64, GlobalMemoryStatusEx, MEMORYSTATUSEX, SYSTEM_INFO};
use windows::Win32::System::Threading::GetSystemTimes;

const PDH_MORE_DATA: u32 = 0x8000_07D2;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn ft(f: FILETIME) -> u64 {
    ((f.dwHighDateTime as u64) << 32) | f.dwLowDateTime as u64
}

pub const SOURCES: Sources = Sources {
    disk: "Active time (all physical disks)",
    network: "Throughput (GetIfTable2, all adapters)",
    gpu: "Busiest engine of the busiest adapter (PDH GPU Engine counters)",
    no_gpu: "No GPU Engine performance counters were reported.",
    thermal: "ACPI thermal zones (firmware sensors, not the CPU package)",
    thermal_hint: WINDOWS_THERMAL_HINT,
    sensor: "ACPI zone",
    handles: "Handles",
    hard_faults: Some(super::faults::FaultSource {
        label: "Hard faults",
        about: "A hard fault is a page a program needed that was no longer in memory, so Windows read it back from disk (the page file or the program's own files). Many at once mean memory is short. Counted as disk reads per second (one read can bring in several pages), the figure Performance Monitor shows as Memory\\Page Reads/sec.",
        pages_read: Some("Pages Windows read back from disk per second to resolve hard faults (one disk read usually brings in several), the figure Performance Monitor shows as Memory\\Pages Input/sec."),
    }),
};

/// Windows reports clocks, and the thermal card always has ACPI zones or the PawnIO/HWiNFO hint.
pub fn probe() -> Probe {
    Probe { clocks: true, thermal: true }
}

const SYSTEM_PROCESSOR_PERFORMANCE_INFORMATION_CLASS: u32 = 8;
const STATUS_INFO_LENGTH_MISMATCH: i32 = 0xC000_0004_u32 as i32;

#[link(name = "ntdll")]
extern "system" {
    fn NtQuerySystemInformation(class: u32, info: *mut std::ffi::c_void, len: u32, ret_len: *mut u32) -> windows::Win32::Foundation::NTSTATUS;
}

/// Raw SYSTEM_PROCESSOR_PERFORMANCE_INFORMATION array (processor group 0). `size` should be
/// entry size x processors: the call fails unless the length is a whole number of entries, so
/// on a mismatch it retries with the length the system names (else twice the size).
pub fn query_processor_performance(size: usize) -> Result<Vec<u8>, String> {
    let mut size = size.max(1);
    for _ in 0..4 {
        let mut buf = vec![0u8; size];
        let mut needed = 0u32;
        // SAFETY: buf is writable for size bytes; needed receives the length.
        let st = unsafe { NtQuerySystemInformation(SYSTEM_PROCESSOR_PERFORMANCE_INFORMATION_CLASS, buf.as_mut_ptr().cast(), size as u32, &mut needed) };
        if st.0 == STATUS_INFO_LENGTH_MISMATCH {
            size = if needed as usize > size { needed as usize } else { size * 2 };
            continue;
        }
        if st.0 < 0 {
            return Err(format!("NtQuerySystemInformation({SYSTEM_PROCESSOR_PERFORMANCE_INFORMATION_CLASS}) failed: 0x{:08X}", st.0 as u32));
        }
        buf.truncate(needed.max(1) as usize);
        return Ok(buf);
    }
    Err("SystemProcessorPerformanceInformation kept growing".into())
}

const SYSTEM_PERFORMANCE_INFORMATION_CLASS: u32 = 2;

/// `SYSTEM_PERFORMANCE_INFORMATION` as the system fills it, with the number of bytes filled.
/// The structure has grown over Windows versions (about 350 bytes on Windows 10 and 11); the
/// buffer is larger, as the call takes any length of at least the structure's.
fn query_performance_information() -> Option<(Vec<u8>, usize)> {
    // u64 backing keeps the buffer aligned for the kernel's probe.
    let mut buf = vec![0u64; 128];
    let len = buf.len() * 8;
    let mut filled = 0u32;
    // SAFETY: buf is writable for len bytes; filled receives the length written.
    let st = unsafe { NtQuerySystemInformation(SYSTEM_PERFORMANCE_INFORMATION_CLASS, buf.as_mut_ptr().cast(), len as u32, &mut filled) };
    if st.0 < 0 {
        return None;
    }
    let bytes = buf.iter().flat_map(|w| w.to_ne_bytes()).collect();
    Some((bytes, (filled as usize).min(len)))
}

/// The system's counts since boot of disk reads made to resolve hard faults (`PageReadIoCount`)
/// and of the pages they brought in (`PageReadCount`): one syscall that copies a few hundred
/// bytes, no PDH query, no elevation.
fn page_reads() -> (Option<u64>, Option<u64>) {
    let Some((buf, len)) = query_performance_information() else { return (None, None) };
    windecode::decode_page_reads(&buf, len)
}

/// A PDH query with named counters.
struct Pdh {
    query: PDH_HQUERY,
    counters: HashMap<&'static str, PDH_HCOUNTER>,
}

impl Pdh {
    fn new(paths: &[(&'static str, &str)]) -> Option<Self> {
        let mut query = PDH_HQUERY::default();
        if unsafe { PdhOpenQueryW(PCWSTR::null(), 0, &mut query) } != 0 {
            return None;
        }
        let mut counters = HashMap::new();
        for (key, path) in paths {
            let w = wide(path);
            let mut c = PDH_HCOUNTER::default();
            if unsafe { PdhAddEnglishCounterW(query, PCWSTR(w.as_ptr()), 0, &mut c) } == 0 {
                counters.insert(*key, c);
            }
        }
        unsafe {
            PdhCollectQueryData(query);
        }
        Some(Self { query, counters })
    }

    fn collect(&self) {
        unsafe {
            PdhCollectQueryData(self.query);
        }
    }

    fn value(&self, key: &str) -> Option<f64> {
        let c = *self.counters.get(key)?;
        let mut v = PDH_FMT_COUNTERVALUE::default();
        // SAFETY: writes the value struct passed.
        let st = unsafe { PdhGetFormattedCounterValue(c, FMT, None, &mut v) };
        // SAFETY: PDH_FMT_DOUBLE fills the double of the union.
        windecode::counter_value(st, v.CStatus, unsafe { v.Anonymous.doubleValue })
    }

    /// The buffer `PdhGetFormattedCounterArrayW` (`PDH_FMT_DOUBLE`) filled and its item count;
    /// `None` when there is no such counter or the call fails.
    fn fmt_buffer(&self, key: &str) -> Option<(Vec<u64>, usize)> {
        let &c = self.counters.get(key)?;
        let (mut size, mut count) = (0u32, 0u32);
        // SAFETY: a size query without a buffer.
        let st = unsafe { PdhGetFormattedCounterArrayW(c, FMT, &mut size, &mut count, None) };
        if st != PDH_MORE_DATA || size == 0 {
            return None;
        }
        // u64 backing keeps the item structs aligned.
        let mut buf = vec![0u64; (size as usize).div_ceil(8) + 1];
        // SAFETY: the buffer holds at least `size` bytes, as PDH asked for.
        let st = unsafe { PdhGetFormattedCounterArrayW(c, FMT, &mut size, &mut count, Some(buf.as_mut_ptr().cast::<PDH_FMT_COUNTERVALUE_ITEM_W>())) };
        (st == 0).then_some((buf, count as usize))
    }

    fn array(&self, key: &str) -> Vec<(String, f64)> {
        self.fmt_buffer(key).map_or_else(Vec::new, |(buf, count)| windecode::decode_fmt_array(as_bytes(&buf), buf.as_ptr() as usize, count))
    }

    /// The buffer `PdhGetRawCounterArrayW` filled and its item count.
    fn raw_buffer(&self, key: &str) -> Option<(Vec<u64>, usize)> {
        let &c = self.counters.get(key)?;
        let (mut size, mut count) = (0u32, 0u32);
        // SAFETY: a size query without a buffer.
        let st = unsafe { PdhGetRawCounterArrayW(c, &mut size, &mut count, None) };
        if st != PDH_MORE_DATA || size == 0 {
            return None;
        }
        // u64 backing keeps the item structs aligned.
        let mut buf = vec![0u64; (size as usize).div_ceil(8) + 1];
        // SAFETY: the buffer holds at least `size` bytes, as PDH asked for.
        let st = unsafe { PdhGetRawCounterArrayW(c, &mut size, &mut count, Some(buf.as_mut_ptr().cast::<PDH_RAW_COUNTER_ITEM_W>())) };
        (st == 0).then_some((buf, count as usize))
    }

    /// Each instance's raw first value (a counter's own integer, not scaled or averaged).
    fn raw_array(&self, key: &str) -> Vec<(String, i64)> {
        self.raw_buffer(key).map_or_else(Vec::new, |(buf, count)| windecode::decode_raw_array(as_bytes(&buf), buf.as_ptr() as usize, count))
    }
}

/// The bytes of a buffer a system call filled (kept as `u64`s for alignment).
fn as_bytes(buf: &[u64]) -> &[u8] {
    // SAFETY: any initialised u64 is readable as 8 bytes; the slice covers exactly `buf`.
    unsafe { std::slice::from_raw_parts(buf.as_ptr().cast::<u8>(), std::mem::size_of_val(buf)) }
}

/// `CallNtPowerInformation(ProcessorInformation)` for `logical` processors: the
/// `PROCESSOR_POWER_INFORMATION` array as filled, `None` when the call fails.
fn processor_power(logical: usize) -> Option<Vec<u64>> {
    if logical == 0 {
        return None;
    }
    // An entry is 24 bytes, so `len` is a whole number of u64s (which keep the entries aligned).
    let len = windecode::PROCESSOR_POWER * logical;
    let mut buf = vec![0u64; len / 8];
    // SAFETY: the output buffer is writable for `len` bytes.
    let st = unsafe { CallNtPowerInformation(ProcessorInformation, None, 0, Some(buf.as_mut_ptr().cast()), len as u32) };
    (st.0 >= 0).then_some(buf)
}

/// `GlobalMemoryStatusEx`: the `MEMORYSTATUSEX` as filled, `None` when the call fails.
fn memory_status() -> Option<[u64; windecode::MEMORY_STATUS / 8]> {
    let mut m = [0u64; windecode::MEMORY_STATUS / 8];
    // dwLength, the first u32 (little-endian), is the structure's size.
    m[0] = windecode::MEMORY_STATUS as u64;
    // SAFETY: the buffer is a MEMORYSTATUSEX in size and alignment, with its length set.
    unsafe { GlobalMemoryStatusEx(m.as_mut_ptr().cast::<MEMORYSTATUSEX>()) }.ok()?;
    Some(m)
}

/// `GetPerformanceInfo`: the `PERFORMANCE_INFORMATION` as filled, `None` when the call fails.
fn performance_info() -> Option<[u64; windecode::PERFORMANCE_INFORMATION / 8]> {
    use windows::Win32::System::ProcessStatus::{GetPerformanceInfo, PERFORMANCE_INFORMATION};
    let mut p = [0u64; windecode::PERFORMANCE_INFORMATION / 8];
    // cb, the first u32 (little-endian), is the structure's size.
    p[0] = windecode::PERFORMANCE_INFORMATION as u64;
    // SAFETY: the buffer is a PERFORMANCE_INFORMATION in size and alignment, sized as cb says.
    unsafe { GetPerformanceInfo(p.as_mut_ptr().cast::<PERFORMANCE_INFORMATION>(), windecode::PERFORMANCE_INFORMATION as u32) }.ok()?;
    Some(p)
}

/// The bytes of a `MIB_IF_TABLE2`: its count and that many rows.
///
/// # Safety
/// `table` must be a table `GetIfTable2` returned and not yet freed.
unsafe fn if_table_bytes<'a>(table: *const MIB_IF_TABLE2) -> &'a [u8] {
    let n = (*table).NumEntries as usize;
    std::slice::from_raw_parts(table.cast::<u8>(), windecode::IF_TABLE_FIRST + n * windecode::IF_ROW)
}

impl Drop for Pdh {
    fn drop(&mut self) {
        unsafe {
            PdhCloseQuery(self.query);
        }
    }
}

pub struct Collector {
    seq: u64,
    logical: usize,
    prev_sys: Option<Ticks>,
    prev_cores: Vec<Ticks>,
    prev_net: Option<NetMark<u64>>,
    pdh: Option<Pdh>,
    procs: Enumerator,
    /// Registry `~MHz` of CPU 0 (read once).
    reg_mhz: Option<u32>,
    hwinfo: HwinfoCache,
    /// The GPUs DXGI listed, and when, with the ids of those driving a display and whether the
    /// machine has a battery (both for [`wddm_poll`]).
    dxgi: Option<(Instant, Vec<KnownAdapter>, HashSet<String>, bool)>,
    /// Only while [`gpu_detail`] is on; the inner `None` means it could not be opened.
    gpu_detail_pdh: Option<Option<Pdh>>,
    nvml: Option<Option<Nvml>>,
    /// The last WDDM temperature of each GPU (adapter id -> when, °C), for while it is idle.
    wddm_temps: HashMap<String, (Instant, f32)>,
    /// Opt-in PawnIO CPU temperature (closed while the Settings switch is off).
    pawnio: super::pawnio::Source,
    /// The disks read directly, until PDH's PhysicalDisk counters have shown traffic.
    disk_ioctl: Option<DiskIoctl>,
    /// PDH's PhysicalDisk counters reported traffic once, so they work and the fallback is off.
    pdh_disk_proven: bool,
    disk_models: DiskModels,
    disk_spaces: DiskSpaces,
    /// Each drive's own temperature, asked on a worker thread (#225).
    drive_temps: super::drive_temp::Poll,
    /// The processor driver's energy meter (#216): a query of its own, dropped for good on a
    /// system without a RAPL package channel (Windows 10, most VMs), so it costs nothing there.
    rapl: Option<Pdh>,
    rapl_meter: super::cpu_power::EnergyMeter,
    /// The meter has had a package channel.
    rapl_seen: bool,
    /// Samples so far in which the meter had no package channel, before it ever had one.
    rapl_misses: u32,
    /// Disk reads for hard faults, for their rate.
    page_reads: super::faults::CounterRate,
    /// The pages those reads brought in, for their rate.
    pages_read: super::faults::CounterRate,
}

/// Samples without a package channel after which the energy meter is given up: more than one, so
/// a single empty first read (the meter's provider still starting at logon) cannot switch the
/// power off for good on a machine that has it.
const RAPL_TRIES: u32 = 5;

/// How often the physical disks are listed again (one plugged in or removed).
const DISK_LIST_PERIOD: Duration = Duration::from_secs(30);

/// The physical disks' own counters (`IOCTL_DISK_PERFORMANCE` on `\\.\PhysicalDriveN`), what
/// Task Manager shows too. Used when PDH's PhysicalDisk counters are missing or stay at zero (the
/// counters switched off or their registration broken), which left every disk readout at 0.
struct DiskIoctl {
    drives: Vec<(u32, windows::Win32::Foundation::HANDLE)>,
    /// The drive letters on each disk ("C: D:"), as PDH's instance names give them.
    volumes: Vec<(u32, String)>,
    listed: Option<Instant>,
    prev: Vec<(u32, DiskCounters)>,
}

/// Opens a device without read or write access: the queries here need none, nor administrator.
pub(super) fn open_device(path: &str) -> Option<windows::Win32::Foundation::HANDLE> {
    try_open_device(path).ok()
}

/// The access a device is opened with: neither read nor write, which needs no administrator rights
/// and lets only queries through.
const DEVICE_ACCESS: u32 = 0;

/// [`open_device`] with the reason when it fails.
pub(super) fn try_open_device(path: &str) -> windows::core::Result<windows::Win32::Foundation::HANDLE> {
    use windows::Win32::Storage::FileSystem::{CreateFileW, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING};
    let w = wide(path);
    // SAFETY: a NUL-terminated path; the caller closes the handle.
    unsafe { CreateFileW(PCWSTR(w.as_ptr()), DEVICE_ACCESS, FILE_SHARE_READ | FILE_SHARE_WRITE, None, OPEN_EXISTING, FILE_FLAGS_AND_ATTRIBUTES(0), None) }
}

pub(super) fn close_device(h:windows::Win32::Foundation::HANDLE) {
    // SAFETY: a handle from `open_device`, closed once.
    unsafe {
        let _ = windows::Win32::Foundation::CloseHandle(h);
    }
}

impl DiskIoctl {
    fn new() -> Self {
        Self { drives: Vec::new(), volumes: Vec::new(), listed: None, prev: Vec::new() }
    }

    fn close(&mut self) {
        for (_, h) in self.drives.drain(..) {
            close_device(h);
        }
    }

    fn list(&mut self) {
        self.close();
        for n in 0..32u32 {
            if let Some(h) = open_device(&format!(r"\\.\PhysicalDrive{n}")) {
                if read_disk(h).is_some() {
                    self.drives.push((n, h));
                } else {
                    close_device(h);
                }
            }
        }
        self.volumes = disk_volumes();
        self.listed = Some(Instant::now());
    }

    /// Each disk's active time and read and write rates since the last call; empty on the first
    /// call or without readable disks.
    fn sample(&mut self) -> Vec<DiskUse> {
        if self.listed.is_none_or(|t| t.elapsed() >= DISK_LIST_PERIOD) {
            self.list();
        }
        let now: Vec<(u32, DiskCounters)> = self.drives.iter().filter_map(|(n, h)| read_disk(*h).map(|c| (*n, c))).collect();
        let mut out = disk_deltas(&self.prev, &now);
        for d in &mut out {
            if let Some((_, v)) = self.volumes.iter().find(|(n, _)| *n == d.0) {
                d.1.clone_from(v);
            }
        }
        self.prev = now;
        out
    }
}

impl Drop for DiskIoctl {
    fn drop(&mut self) {
        self.close();
    }
}

/// The `DISK_PERFORMANCE` reply of a disk (`IOCTL_DISK_PERFORMANCE`), as the structure's bytes.
fn disk_performance(h: windows::Win32::Foundation::HANDLE) -> Option<[u64; windecode::DISK_PERFORMANCE / 8]> {
    use windows::Win32::System::Ioctl::IOCTL_DISK_PERFORMANCE;
    use windows::Win32::System::IO::DeviceIoControl;
    // u64 backing keeps the structure aligned.
    let mut d = [0u64; windecode::DISK_PERFORMANCE / 8];
    let mut ret = 0u32;
    // SAFETY: the output buffer is writable for the structure's size, which the control code fills.
    unsafe { DeviceIoControl(h, IOCTL_DISK_PERFORMANCE, None, 0, Some(d.as_mut_ptr().cast()), std::mem::size_of_val(&d) as u32, Some(&mut ret), None) }.ok()?;
    Some(d)
}

fn read_disk(h: windows::Win32::Foundation::HANDLE) -> Option<DiskCounters> {
    windecode::decode_disk_performance(as_bytes(&disk_performance(h)?))
}

/// The drive letters on each physical disk, as (disk number, "C: D:"): what PDH puts in its
/// instance names, read from the volumes for when PDH has no disk counters. A volume that spans
/// disks is listed on each (and so counted on none when the space is added up, see
/// [`volumes_storage`]).
fn disk_volumes() -> Vec<(u32, String)> {
    use windows::Win32::Storage::FileSystem::{GetDriveTypeW, GetLogicalDrives};
    use windows::Win32::System::IO::DeviceIoControl;
    const IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS: u32 = 0x0056_0000;
    const DRIVE_REMOVABLE: u32 = 2;
    const DRIVE_FIXED: u32 = 3;
    // `VOLUME_DISK_EXTENTS`: a count, then (after padding) 24-byte extents that start with the
    // disk number.
    const EXTENTS: usize = 16;
    let mut out: Vec<(u32, String)> = Vec::new();
    // SAFETY: no arguments.
    let mask = unsafe { GetLogicalDrives() };
    for letter in (b'A'..=b'Z').filter(|l| mask & (1 << (l - b'A')) != 0) {
        let letter = letter as char;
        let root = wide(&format!(r"{letter}:\"));
        // SAFETY: a NUL-terminated root path. Network and optical drives are on no disk.
        if !matches!(unsafe { GetDriveTypeW(PCWSTR(root.as_ptr())) }, DRIVE_REMOVABLE | DRIVE_FIXED) {
            continue;
        }
        let Some(h) = open_device(&format!(r"\\.\{letter}:")) else { continue };
        // u64 backing keeps the extents aligned.
        let mut buf = [0u64; 1 + EXTENTS * 3];
        let mut ret = 0u32;
        // SAFETY: the output buffer is writable for the size given.
        let ok = unsafe { DeviceIoControl(h, IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS, None, 0, Some(buf.as_mut_ptr().cast()), std::mem::size_of_val(&buf) as u32, Some(&mut ret), None) }.is_ok();
        close_device(h);
        if !ok {
            continue;
        }
        for disk in windecode::decode_volume_extents(as_bytes(&buf)) {
            let text = format!("{letter}:");
            match out.iter_mut().find(|(n, _)| *n == disk) {
                Some((_, v)) if v.split(' ').any(|l| l == text) => {}
                Some((_, v)) => {
                    v.push(' ');
                    v.push_str(&text);
                }
                None => out.push((disk, text)),
            }
        }
    }
    out
}

/// The model and firmware revision the disk itself reports (`IOCTL_STORAGE_QUERY_PROPERTY`), the model as Task Manager shows
/// under the disk's name; each empty when it cannot be asked.
fn storage_model(disk: u32) -> (String, String) {
    use windows::Win32::System::Ioctl::{PropertyStandardQuery, StorageDeviceProperty, IOCTL_STORAGE_QUERY_PROPERTY, STORAGE_PROPERTY_QUERY};
    use windows::Win32::System::IO::DeviceIoControl;
    let Some(h) = open_device(&format!(r"\\.\PhysicalDrive{disk}")) else { return Default::default() };
    let query = STORAGE_PROPERTY_QUERY { PropertyId: StorageDeviceProperty, QueryType: PropertyStandardQuery, ..Default::default() };
    // u64 backing keeps the descriptor aligned.
    let mut buf = [0u64; 128];
    let mut ret = 0u32;
    // SAFETY: the input is the query struct, the output buffer is writable for the size given.
    let ok = unsafe {
        DeviceIoControl(h, IOCTL_STORAGE_QUERY_PROPERTY, Some(&query as *const _ as *const std::ffi::c_void), std::mem::size_of::<STORAGE_PROPERTY_QUERY>() as u32, Some(buf.as_mut_ptr().cast()), std::mem::size_of_val(&buf) as u32, Some(&mut ret), None)
    }
    .is_ok();
    close_device(h);
    if !ok {
        return Default::default();
    }
    windecode::decode_storage_descriptor(&as_bytes(&buf)[..(ret as usize).min(std::mem::size_of_val(&buf))])
}

/// Each disk's model, asked of the disks now and then rather than with every sample.
#[derive(Default)]
struct DiskModels {
    at: Option<Instant>,
    /// (disk number, (model, firmware revision)).
    known: Vec<(u32, (String, String))>,
}

impl DiskModels {
    /// Reads the models again when they are old or `disks` names one they lack.
    fn refresh(&mut self, disks: &[DiskUse]) {
        if self.at.is_none_or(|t| t.elapsed() >= DISK_LIST_PERIOD) || disks.iter().any(|d| !self.known.iter().any(|k| k.0 == d.0)) {
            self.known = disks.iter().map(|d| (d.0, storage_model(d.0))).collect();
            self.at = Some(Instant::now());
        }
    }

    fn model(&self, disk: u32) -> &str {
        self.known.iter().find(|k| k.0 == disk).map_or("", |k| k.1 .0.as_str())
    }

    fn firmware(&self, disk: u32) -> &str {
        self.known.iter().find(|k| k.0 == disk).map_or("", |k| k.1 .1.as_str())
    }
}

/// How often the volumes are asked how full they are.
const DISK_SPACE_PERIOD: Duration = Duration::from_secs(10);

/// Used and total bytes of the volume with drive letter `volume` ("C:"), as the Disk Space page
/// counts them; `None` while it does not answer (locked by BitLocker, no medium).
fn volume_space(volume: &str) -> Option<(u64, u64)> {
    use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    let root = wide(&format!(r"{volume}\"));
    let (mut free, mut total) = (0u64, 0u64);
    // SAFETY: a NUL-terminated root path; the outputs are plain integers.
    unsafe { GetDiskFreeSpaceExW(PCWSTR(root.as_ptr()), Some(&mut free), Some(&mut total), None) }.ok()?;
    windecode::decode_volume_space(&[free.to_le_bytes(), total.to_le_bytes()].concat())
}

/// Used and total bytes, when they can be asked.
type Space = Option<(u64, u64)>;

/// How full the volumes are, asked now and then rather than with every sample: per disk those
/// wholly on it, and all of them once.
#[derive(Default)]
struct DiskSpaces {
    at: Option<Instant>,
    /// (disk number, its volumes) as asked.
    asked: Vec<(u32, String)>,
    storage: Storage,
}

impl DiskSpaces {
    /// Asks again when the figures are old or `disks` has a disk or a volume they lack.
    fn refresh(&mut self, disks: &[DiskUse]) {
        if self.at.is_none_or(|t| t.elapsed() >= DISK_SPACE_PERIOD) || disks.iter().any(|d| !self.asked.iter().any(|k| k.0 == d.0 && k.1 == d.1)) {
            self.asked = disks.iter().map(|d| (d.0, d.1.clone())).collect();
            self.storage = volumes_storage(disks, volume_space);
            self.at = Some(Instant::now());
        }
    }

    /// The volumes wholly on `disk`.
    fn of(&self, disk: u32) -> Space {
        self.storage.each.get(&disk.to_string()).copied()
    }

    /// All the volumes, each once.
    fn all(&self) -> Space {
        self.storage.all
    }
}

/// How often the GPU list is taken again.
const DXGI_PERIOD: Duration = Duration::from_secs(30);

/// The main temperature the driver of the GPU with LUID (`high`, `low`) reports to Windows:
/// `D3DKMTQueryAdapterInfo(KMTQAITYPE_ADAPTERPERFDATA)`, WDDM 2.4 and later, what Task Manager shows
/// as "GPU Temperature". Needs no elevation. None when the driver reports none (0) or the query
/// fails (older drivers). Called only when [`wddm_poll`] says so: the documentation does not say
/// whether opening and asking an adapter wakes one that is powered down.
fn wddm_temperature(high: i32, low: u32) -> Option<f32> {
    windecode::decode_adapter_perfdata(as_bytes(&adapter_perfdata(high, low)?))
}

/// The `D3DKMT_ADAPTER_PERFDATA` the driver of the GPU with LUID (`high`, `low`) fills, as the
/// structure's bytes; `None` when the adapter cannot be opened or asked.
fn adapter_perfdata(high: i32, low: u32) -> Option<[u64; windecode::ADAPTER_PERFDATA / 8]> {
    use windows::Wdk::Graphics::Direct3D::{D3DKMTCloseAdapter, D3DKMTOpenAdapterFromLuid, D3DKMTQueryAdapterInfo, D3DKMT_CLOSEADAPTER, D3DKMT_OPENADAPTERFROMLUID, D3DKMT_QUERYADAPTERINFO, KMTQAITYPE_ADAPTERPERFDATA};
    use windows::Win32::Foundation::LUID;
    let mut open = D3DKMT_OPENADAPTERFROMLUID { AdapterLuid: LUID { LowPart: low, HighPart: high }, hAdapter: 0 };
    // SAFETY: the structures are the windows crate's (Microsoft's metadata of d3dkmthk.h), the
    // out-pointers are valid locals for the call, and the size passed is the buffer's.
    unsafe {
        if D3DKMTOpenAdapterFromLuid(&mut open).is_err() {
            return None;
        }
        // Physical adapter 0 (`PhysicalAdapterIndex`, the first u32): a linked adapter's first GPU.
        // u64 backing keeps the structure aligned.
        let mut perf = [0u64; windecode::ADAPTER_PERFDATA / 8];
        let mut q = D3DKMT_QUERYADAPTERINFO { hAdapter: open.hAdapter, Type: KMTQAITYPE_ADAPTERPERFDATA, pPrivateDriverData: perf.as_mut_ptr().cast(), PrivateDriverDataSize: std::mem::size_of_val(&perf) as u32 };
        let ok = D3DKMTQueryAdapterInfo(&mut q).is_ok();
        let _ = D3DKMTCloseAdapter(&D3DKMT_CLOSEADAPTER { hAdapter: open.hAdapter });
        ok.then_some(perf)
    }
}

/// Last HWiNFO read; the mapping is polled at most every 2 s (30 s while not running).
struct HwinfoCache {
    at: Option<Instant>,
    cpu: Option<(String, f32)>,
    /// Its GPU temperatures, matched to the GPUs by name in [`Collector::gpu_adapters`].
    gpu: Vec<super::hwinfo::GpuReading>,
    /// Its CPU package power (W), for where Windows has no energy meter.
    cpu_power: Option<f32>,
    status: String,
    running: bool,
}

/// The base clock the registry gives (`~MHz` of the first processor), decoded by
/// `windecode::reg_mhz`.
fn registry_base_mhz() -> Option<u32> {
    windecode::reg_mhz(&registry_cpu_mhz()?)
}

/// The raw `~MHz` value of the first processor.
fn registry_cpu_mhz() -> Option<windecode::RegRaw> {
    use crate::pro::winutil::{Key, View};
    Key::open(windows::Win32::System::Registry::HKEY_LOCAL_MACHINE, r"HARDWARE\DESCRIPTION\System\CentralProcessor\0", View::Default)?.raw_value("~MHz")
}

impl Default for Collector {
    fn default() -> Self {
        Self::new()
    }
}

impl Collector {
    pub fn new() -> Self {
        let mut si = SYSTEM_INFO::default();
        unsafe { GetSystemInfo(&mut si) };
        let pdh = Pdh::new(&[
            ("disk_idle", r"\PhysicalDisk(_Total)\% Idle Time"),
            ("disk_read", r"\PhysicalDisk(_Total)\Disk Read Bytes/sec"),
            ("disk_write", r"\PhysicalDisk(_Total)\Disk Write Bytes/sec"),
            // Each disk, for the separated view; the totals above stay the grouped one.
            ("disk_idle_each", r"\PhysicalDisk(*)\% Idle Time"),
            ("disk_read_each", r"\PhysicalDisk(*)\Disk Read Bytes/sec"),
            ("disk_write_each", r"\PhysicalDisk(*)\Disk Write Bytes/sec"),
            ("gpu_engine", r"\GPU Engine(*)\Utilization Percentage"),
            ("gpu_mem", r"\GPU Adapter Memory(*)\Dedicated Usage"),
            ("gpu_shared", r"\GPU Adapter Memory(*)\Shared Usage"),
            ("thermal", r"\Thermal Zone Information(*)\Temperature"),
            ("pagefile", r"\Paging File(_Total)\% Usage"),
            // Live clock as a share of base; CurrentMhz from CallNtPowerInformation stays at base.
            ("cpu_perf_total", r"\Processor Information(_Total)\% Processor Performance"),
            ("cpu_perf", r"\Processor Information(*)\% Processor Performance"),
            ("cpu_freq", r"\Processor Information(_Total)\Processor Frequency"),
            // What Windows reports about the CPU being held back (#220).
            ("cpu_limit", r"\Processor Information(_Total)\% Performance Limit"),
            ("cpu_limit_flags", r"\Processor Information(_Total)\Performance Limit Flags"),
        ]);
        Self {
            seq: 0,
            logical: (si.dwNumberOfProcessors as usize).max(1),
            prev_sys: None,
            prev_cores: Vec::new(),
            prev_net: None,
            pdh,
            procs: Enumerator::new(),
            reg_mhz: registry_base_mhz(),
            hwinfo: HwinfoCache { at: None, cpu: None, gpu: Vec::new(), cpu_power: None, status: "not running".into(), running: false },
            dxgi: None,
            gpu_detail_pdh: None,
            nvml: None,
            wddm_temps: HashMap::new(),
            pawnio: super::pawnio::Source::default(),
            disk_ioctl: None,
            pdh_disk_proven: false,
            disk_models: DiskModels::default(),
            disk_spaces: DiskSpaces::default(),
            drive_temps: super::drive_temp::Poll::new(super::drive_temp::win::IoctlReader),
            // Raw counters: energy in pWh and the meter's time in ms (English names work on any
            // display language).
            rapl: Pdh::new(&[("energy", r"\Energy Meter(*)\Energy"), ("time", r"\Energy Meter(*)\Time")]).filter(|p| p.counters.len() == 2),
            rapl_meter: Default::default(),
            rapl_seen: false,
            rapl_misses: 0,
            page_reads: Default::default(),
            pages_read: Default::default(),
        }
    }

    /// The CPU package power: the energy meter's, else (only where there is no meter) HWiNFO's.
    fn cpu_power(&mut self, snap: &mut Snapshot) {
        use super::cpu_power::{windows_readings, CpuPower, SOURCE_HWINFO, SOURCE_WINDOWS};
        if let Some(pdh) = &self.rapl {
            super::cost::time(super::cost::Part::Pdh, || pdh.collect());
            let readings = windows_readings(&pdh.raw_array("energy"), &pdh.raw_array("time"));
            if readings.is_empty() && !self.rapl_seen {
                // No package channel in the first few samples: none to come.
                self.rapl_misses += 1;
                if self.rapl_misses >= RAPL_TRIES {
                    self.rapl = None;
                }
            } else {
                self.rapl_seen = true;
                snap.cpu.power = self.rapl_meter.update(&readings).map(|(watts, packages)| CpuPower { watts, packages, source: SOURCE_WINDOWS });
                return;
            }
        }
        snap.cpu.power = self.hwinfo.cpu_power.map(|watts| CpuPower { watts, packages: Vec::new(), source: SOURCE_HWINFO });
    }

    /// Each GPU and, while [`gpu_detail`] is on, its processes and sensors. WDDM's counters are the
    /// base for every vendor; NVML only adds what they lack.
    fn gpu_adapters(&mut self, snap: &mut Snapshot, engines: &[(String, f64)], gpu_mem: &[(String, f64)], gpu_shared: Option<Vec<(String, f64)>>) {
        // Re-listed now and then: LUIDs change with a driver reset or an eGPU.
        if self.dxgi.as_ref().is_none_or(|d| d.0.elapsed() >= DXGI_PERIOD) {
            let (listed, displays) = dxgi_adapters();
            self.dxgi = Some((Instant::now(), listed, displays, has_battery()));
        }
        let detail = gpu_detail();
        if !detail {
            self.gpu_detail_pdh = None;
            self.nvml = None;
        } else if self.gpu_detail_pdh.is_none() {
            self.gpu_detail_pdh = Some(Pdh::new(&[
                ("process_dedicated", r"\GPU Process Memory(*)\Dedicated Usage"),
                ("process_shared", r"\GPU Process Memory(*)\Shared Usage"),
            ]));
        }
        let mut mem = GpuMemory { adapter_dedicated: adapter_memory(gpu_mem), adapter_shared: gpu_shared.map(|s| adapter_memory(&s)), ..Default::default() };
        if let Some(Some(pdh)) = &self.gpu_detail_pdh {
            pdh.collect();
            if pdh.counters.contains_key("process_dedicated") {
                mem.process = Some(process_memory(&pdh.array("process_dedicated"), &pdh.array("process_shared")));
            }
        }
        let uses: Vec<EngineUse> = windecode::engine_uses(engines).map(|(pid, luid, eng, v)| (pid, luid.to_ascii_lowercase(), eng, v)).collect();
        let listed = self.dxgi.as_ref().map(|d| d.1.as_slice()).unwrap_or_default();
        // Without DXGI the counters still say which GPUs exist, unnamed.
        let fallback: Vec<KnownAdapter>;
        let known = if listed.is_empty() {
            let mut ids: Vec<&String> = uses.iter().map(|u| &u.1).collect();
            ids.sort();
            ids.dedup();
            fallback = ids.into_iter().map(|id| (id.clone(), "GPU".to_string(), None, None)).collect();
            &fallback
        } else {
            listed
        };
        let (mut adapters, processes) = fold_adapters(known, &uses, &mem, detail);
        if detail {
            let nvml = self.nvml.get_or_insert_with(Nvml::load);
            if let Some(n) = nvml {
                merge_sensors(&mut adapters, &n.read());
            }
        }
        // Temperatures, best source first: NVML (above, only while the GPU detail is shown, as
        // before), the driver's own report to Windows by LUID (what Task Manager shows; asked
        // only of a GPU at work, see `wddm_poll`), then HWiNFO by name.
        let now = Instant::now();
        self.wddm_temps.retain(|id, _| adapters.iter().any(|a| a.id == *id));
        // Both refreshed with the GPU list (every DXGI_PERIOD); unknown counts as a laptop.
        let (displays, battery) = self.dxgi.as_ref().map_or((None, true), |d| (Some(&d.2), d.3));
        for a in &mut adapters {
            let last = self.wddm_temps.get(&a.id).copied();
            let drives_display = displays.is_some_and(|d| d.contains(&a.id));
            let reading = match wddm_poll(&a.engines, battery, drives_display, last.map(|l| now.saturating_duration_since(l.0))) {
                TempPoll::Ask => {
                    let c = parse_luid(&a.id).and_then(|(high, low)| wddm_temperature(high, low));
                    match c {
                        Some(c) => self.wddm_temps.insert(a.id.clone(), (now, c)),
                        None => self.wddm_temps.remove(&a.id),
                    };
                    c
                }
                // The last reading, its temperature marked as held (#243, rule 44).
                TempPoll::Keep => {
                    if last.is_some() {
                        a.read = GpuRead::HeldTemps;
                    }
                    last.map(|l| l.1)
                }
                TempPoll::Drop => {
                    self.wddm_temps.remove(&a.id);
                    None
                }
            };
            if let Some(c) = reading {
                a.offer_temp(GpuTempKind::Gpu, c, "WDDM");
            }
        }
        offer_hwinfo_temps(&mut adapters, &self.hwinfo.gpu);
        snap.thermal.gpu = gpu_thermal(&adapters);
        snap.thermal.sources.push_str(&format!(" \u{b7} {}", gpu_sources(&adapters)));
        snap.gpu.adapters = adapters;
        snap.gpu.processes = processes;
        super::common::group_memory(&mut snap.gpu);
    }

    pub fn collect(&mut self) -> (Snapshot, Vec<ProcessRow>) {
        self.seq += 1;
        let mut snap = Snapshot { seq: self.seq, ..Default::default() };
        snap.uptime = Some(Duration::from_millis(unsafe { GetTickCount64() }));
        self.cpu(&mut snap);
        self.memory(&mut snap);
        self.network(&mut snap);
        // Per-process GPU use: `None` without the engine counters this sample (#243).
        let mut gpu_by_pid = None;
        let mut gpu_counters = None;
        // The disk figures are there only when PDH or the disks' own counters gave them this
        // sample: otherwise no reading, never 0 (#243, rule 39). The PDH error below says why.
        let mut pdh_disk = None;
        let mut pdh_disks_each = Vec::new();
        if let Some(pdh) = &self.pdh {
            super::cost::time(super::cost::Part::Pdh, || pdh.collect());
            // Disk
            pdh_disk = windecode::pdh_disk_total(pdh.value("disk_idle"), pdh.value("disk_read"), pdh.value("disk_write"));
            pdh_disks_each = pdh_disks(&pdh.array("disk_idle_each"), &pdh.array("disk_read_each"), &pdh.array("disk_write_each"));
            let pagefile_size = snap.memory.swap_total.unwrap_or(0);
            snap.memory.swap_used = windecode::pagefile_used(pdh.value("pagefile"), pagefile_size);
            // GPU
            let engines = pdh.array("gpu_engine");
            if !engines.is_empty() {
                let (gpu, by_pid) = aggregate_gpu(&engines);
                snap.gpu = gpu;
                gpu_by_pid = Some(by_pid);
            }
            // The grouped memory figures are the adapters' added up (`group_memory`): none
            // reported is no reading, never "0 B" (#243, rule 42).
            let gpu_mem = pdh.array("gpu_mem");
            let gpu_shared = pdh.counters.contains_key("gpu_shared").then(|| pdh.array("gpu_shared"));
            gpu_counters = Some((engines, gpu_mem, gpu_shared));
            // Thermal (Kelvin -> Celsius); zones read 0 when the sensor is not implemented.
            snap.thermal.zones = windecode::thermal_zones(pdh.array("thermal"));
            // CPU clock: live MHz = base * % Processor Performance.
            snap.cpu.perf_pct = pdh.value("cpu_perf_total");
            snap.cpu.limit = super::cpu_limit::CpuLimit::performance(pdh.value("cpu_limit"), pdh.value("cpu_limit_flags"));
            snap.cpu.pdh_freq_mhz = pdh.value("cpu_freq").filter(|f| *f > 0.0).map(|f| f.round() as u32);
            let base = clock_base(self.reg_mhz, snap.cpu.pdh_freq_mhz, snap.cpu.mhz_limit, snap.cpu.max_mhz);
            // The only live clock: without it there is no current clock at all (#243, rule 38).
            if let Some(mhz) = clock_mhz(base, snap.cpu.perf_pct) {
                snap.cpu.current_mhz = Some(mhz);
                if let Some(cores) = base.and_then(|b| per_core_perf_mhz(&pdh.array("cpu_perf"), b, snap.cpu.logical_count)) {
                    snap.cpu.per_core_mhz = cores;
                }
            }
        }
        let (disk, each) = self.disk(pdh_disk, pdh_disks_each);
        if let Some((active, read, write)) = disk {
            snap.disk.active_pct = Some(active);
            snap.disk.read_bps = Some(read);
            snap.disk.write_bps = Some(write);
        }
        self.disk_models.refresh(&each);
        self.disk_spaces.refresh(&each);
        snap.disk.space = self.disk_spaces.all();
        snap.disk.drives = each.iter().map(|d| DiskDrive { space: self.disk_spaces.of(d.0), ..windows_drive(d, self.disk_models.model(d.0), self.disk_models.firmware(d.0)) }).collect();
        self.drive_temps.fill(&mut snap.disk.drives);
        if self.pdh.is_none() {
            let what = if disk.is_some() { "GPU and thermal" } else { "disk, GPU and thermal" };
            snap.errors.push(format!("PDH unavailable: {what} readings disabled"));
        }
        snap.cpu.base_mhz = clock_base(self.reg_mhz, snap.cpu.pdh_freq_mhz, snap.cpu.mhz_limit, snap.cpu.max_mhz);
        snap.cpu.boost_mhz = snap.cpu.max_mhz.filter(|m| snap.cpu.base_mhz.is_some_and(|b| *m > b));
        self.thermal(&mut snap);
        self.cpu_power(&mut snap);
        if let Some((engines, gpu_mem, gpu_shared)) = gpu_counters {
            super::cost::time(super::cost::Part::Gpu, || self.gpu_adapters(&mut snap, &engines, &gpu_mem, gpu_shared));
        }
        let rows = match super::cost::time(super::cost::Part::Processes, || self.procs.collect(self.logical, gpu_by_pid.as_ref())) {
            Ok((rows, t)) => {
                snap.process_count = Some(t.processes);
                snap.thread_count = Some(t.threads);
                snap.handle_count = Some(t.handles);
                rows
            }
            Err(e) => {
                snap.errors.push(e);
                Vec::new()
            }
        };
        (snap, rows)
    }

    fn cpu(&mut self, snap: &mut Snapshot) {
        snap.cpu.logical_count = self.logical;
        let (mut idle, mut kernel, mut user) = (FILETIME::default(), FILETIME::default(), FILETIME::default());
        if let Some(cur) = unsafe { GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)) }.ok().and_then(|_| windecode::decode_system_times(&[ft(idle), ft(kernel), ft(user)].map(u64::to_le_bytes).concat())) {
            // No share (the first sample, a counter that went back): no reading, not 0 % (#243).
            let share = self.prev_sys.and_then(|p| tick_delta_pct(p, cur));
            snap.cpu.total_pct = share.map(|s| s.0);
            snap.cpu.kernel_pct = share.map(|s| s.1);
            self.prev_sys = Some(cur);
        }
        // Per logical processor (processor group 0 only).
        if let Ok(buf) = query_processor_performance(windecode::PROCESSOR_PERFORMANCE * self.logical) {
            let cores = windecode::decode_processor_performance(&buf);
            // A core without a share (the first sample, a counter that went back) has no reading.
            let shares: Vec<Option<(f32, f32)>> = if self.prev_cores.len() == cores.len() {
                cores.iter().zip(&self.prev_cores).map(|(c, p)| tick_delta_pct(*p, *c)).collect()
            } else {
                vec![None; cores.len()]
            };
            snap.cpu.per_core_pct = shares.iter().map(|s| s.map(|s| s.0)).collect();
            snap.cpu.per_core_kernel_pct = shares.iter().map(|s| s.map(|s| s.1)).collect();
            self.prev_cores = cores;
        }
        // The clock limits. Its `CurrentMhz` stays at the base clock, so it is no current clock
        // (#243, rule 38); that comes from the performance counter in `collect`.
        if let Some((max, limit)) = processor_power(self.logical).and_then(|b| windecode::decode_processor_power(as_bytes(&b))) {
            snap.cpu.max_mhz = Some(max);
            snap.cpu.mhz_limit = Some(limit);
        }
        snap.cpu.name = cpu_brand();
    }

    /// Adds the CPU temperature (PawnIO when switched on and working, else HWiNFO's shared
    /// memory when it is up) and the source summary.
    /// Disk active time and rates: PDH's, or the disks' own counters while PDH's are missing or
    /// read zero although the disks move data.
    ///
    /// `pdh` is the grouped reading and `pdh_each` PDH's reading of each disk; each disk comes
    /// from the source the grouped figures come from.
    fn disk(&mut self, pdh: Option<(f32, f64, f64)>, pdh_each: Vec<DiskUse>) -> (Option<(f32, f64, f64)>, Vec<DiskUse>) {
        if pdh.is_some_and(|(_, r, w)| r + w > 0.0) {
            self.pdh_disk_proven = true;
            self.disk_ioctl = None;
        }
        if self.pdh_disk_proven {
            return (pdh, pdh_each);
        }
        let direct_each = self.disk_ioctl.get_or_insert_with(DiskIoctl::new).sample();
        match (pdh, group_disks(&direct_each)) {
            // Idle on both: PDH's figures, and its disks unless it lists none.
            (Some(p), Some(d)) if p.1 + p.2 > 0.0 || d.1 + d.2 <= 0.0 => (Some(p), if pdh_each.is_empty() { direct_each } else { pdh_each }),
            (_, Some(d)) => (Some(d), direct_each),
            (p, None) => (p, pdh_each),
        }
    }

    fn thermal(&mut self, snap: &mut Snapshot) {
        let wait = Duration::from_secs(if self.hwinfo.running { 2 } else { 30 });
        if self.hwinfo.at.is_none_or(|t| t.elapsed() >= wait) {
            self.hwinfo.at = Some(Instant::now());
            self.hwinfo.running = true;
            self.hwinfo.cpu = None;
            self.hwinfo.gpu.clear();
            self.hwinfo.cpu_power = None;
            match super::hwinfo::read() {
                Ok(r) => {
                    self.hwinfo.cpu_power = super::hwinfo::cpu_package_power(&r);
                    self.hwinfo.gpu = super::hwinfo::gpu_temps(&r);
                    match super::hwinfo::cpu_temp(&r) {
                        Some(t) => {
                            self.hwinfo.status = t.0.clone();
                            self.hwinfo.cpu = Some(t);
                        }
                        None => self.hwinfo.status = "no CPU temperature reading".into(),
                    }
                }
                Err(super::hwinfo::Error::NotRunning) => {
                    self.hwinfo.status = "not running".into();
                    self.hwinfo.running = false;
                }
                Err(super::hwinfo::Error::Parse(e)) => self.hwinfo.status = format!("unreadable ({e})"),
            }
        }
        let (pawnio_cpu, pawnio) = self.pawnio.sample(super::pawnio::enabled());
        snap.thermal.cpu_source = if pawnio_cpu.is_some() { Some("PawnIO".into()) } else { self.hwinfo.cpu.as_ref().map(|_| "HWiNFO".into()) };
        snap.thermal.cpu = pawnio_cpu.or_else(|| self.hwinfo.cpu.clone());
        let acpi = match snap.thermal.zones.len() {
            0 => "no zones".to_string(),
            1 => "1 zone".to_string(),
            n => format!("{n} zones"),
        };
        let pawnio = pawnio.map(|s| format!(" \u{b7} PawnIO: {s}")).unwrap_or_default();
        snap.thermal.sources = format!("ACPI: {acpi}{pawnio} \u{b7} HWiNFO: {}", self.hwinfo.status);
    }

    fn memory(&mut self, snap: &mut Snapshot) {
        let perf = performance_info();
        if let Some(m) = memory_status().and_then(|m| windecode::decode_memory(as_bytes(&m), perf.as_ref().map(|p| as_bytes(p)))) {
            snap.memory.total = m.total;
            snap.memory.available = m.available;
            snap.memory.used_pct = m.used_pct;
            snap.memory.commit_limit = Some(m.commit_limit);
            snap.memory.commit_used = Some(m.commit_used);
            // The commit limit is physical memory plus the page files.
            snap.memory.swap_total = Some(m.swap_total);
            // No reading when GetPerformanceInfo did not answer (#306), never 0.
            snap.memory.cached = m.cached;
        } else {
            snap.errors.push("GlobalMemoryStatusEx failed".into());
        }
        let ((ios, pages), now) = (page_reads(), Instant::now());
        snap.memory.hard_faults = self.page_reads.update(now, ios).map(|r| r as f32);
        snap.memory.pages_read = self.pages_read.update(now, pages).map(|r| r as f32);
    }

    fn network(&mut self, snap: &mut Snapshot) {
        // When GetIfTable2 fails the sample has no network reading (#243, rule 39), not 0 B/s.
        let mut table: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
        if unsafe { GetIfTable2(&mut table) }.is_err() || table.is_null() {
            snap.errors.push("GetIfTable2 failed".into());
            return;
        }
        // Each interface by its LUID, which stays the same while it exists (see `net_delta`).
        // SAFETY: the table GetIfTable2 returned, read before it is freed (once).
        let (ifs, link) = unsafe {
            let decoded = windecode::decode_if_table(if_table_bytes(table));
            FreeMibTable(table as *const _);
            decoded
        };
        let now = Instant::now();
        snap.network = net_delta(self.prev_net.as_ref(), now, &ifs, link);
        self.prev_net = Some((now, ifs));
    }
}

/// The hardware GPUs DXGI lists, in its order, and the ids of those with an output (a display)
/// attached: `IDXGIAdapter::EnumOutputs(0)` succeeds. Its software rasteriser (WARP) and
/// Microsoft's virtual adapters are not GPUs a user would look for.
fn dxgi_adapters() -> (Vec<KnownAdapter>, HashSet<String>) {
    use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE};
    const VENDOR_MICROSOFT: u32 = 0x1414;
    // SAFETY: plain COM creation and queries; the adapter description is a value.
    unsafe {
        let Ok(factory) = CreateDXGIFactory1::<IDXGIFactory1>() else { return (Vec::new(), HashSet::new()) };
        let mut out = Vec::new();
        let mut displays = HashSet::new();
        // Read once, when there is a GPU to look up.
        let mut drivers: Option<Vec<(String, u64)>> = None;
        for i in 0.. {
            let Ok(adapter) = factory.EnumAdapters1(i) else { break };
            let Ok(d) = adapter.GetDesc1() else { continue };
            if d.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0 || d.VendorId == VENDOR_MICROSOFT {
                continue;
            }
            let len = d.Description.iter().position(|c| *c == 0).unwrap_or(d.Description.len());
            let id = format!("0x{:08x}_0x{:08x}", d.AdapterLuid.HighPart as u32, d.AdapterLuid.LowPart);
            let name = String::from_utf16_lossy(&d.Description[..len]).trim().to_string();
            let dedicated = d.DedicatedVideoMemory as u64;
            let drivers = drivers.get_or_insert_with(display_driver_memory);
            let total = super::common::physical_vram(&name, dedicated, drivers).unwrap_or(dedicated);
            // Output 0 is the first one; the returned interface is released when dropped.
            if adapter.EnumOutputs(0).is_ok() {
                displays.insert(id.clone());
            }
            out.push((id, name, Some(total), Some(d.SharedSystemMemory as u64)));
        }
        (out, displays)
    }
}

/// Whether this machine has a system battery: `GetSystemPowerStatus` `BatteryFlag` is not 128
/// ("No system battery"). Unknown (255) counts as a battery, so an unreadable status never
/// lets TMOP ask an idle laptop GPU.
fn has_battery() -> bool {
    use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
    let mut st = SYSTEM_POWER_STATUS::default();
    // SAFETY: writes the struct passed.
    unsafe { GetSystemPowerStatus(&mut st) }.is_err() || st.BatteryFlag != 128
}

/// (driver name, physical memory size) of each display driver, from the display adapter class in
/// the registry, decoded by `windecode::display_driver_memory`.
fn display_driver_memory() -> Vec<(String, u64)> {
    windecode::display_driver_memory(&display_class_keys())
}

/// The display adapter class's subkeys with the values `display_driver_memory` reads, raw.
fn display_class_keys() -> Vec<windecode::DisplayClassKey> {
    use crate::pro::winutil::{Key, View};
    use windows::Win32::System::Registry::HKEY_LOCAL_MACHINE;
    const CLASS: &str = r"SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}";
    let Some(class) = Key::open(HKEY_LOCAL_MACHINE, CLASS, View::Default) else { return Vec::new() };
    class
        .subkeys()
        .into_iter()
        .filter_map(|name| {
            let k = class.subkey(&name)?;
            Some(windecode::DisplayClassKey { driver_desc: k.raw_value("DriverDesc"), qw_memory_size: k.raw_value("HardwareInformation.qwMemorySize"), memory_size: k.raw_value("HardwareInformation.MemorySize"), subkey: name })
        })
        .collect()
}


#[cfg(test)]
mod tests {
    use super::*;

    /// Devices are never opened for reading or writing (#337).
    #[test]
    fn devices_are_opened_without_access() {
        assert_eq!(DEVICE_ACCESS, 0);
    }

    /// The offsets read from SYSTEM_PERFORMANCE_INFORMATION are the structure's: its commit
    /// charge (`CommittedPages`) matches GlobalMemoryStatusEx's, and the page-read counters
    /// count up from boot, with pages read (`PageReadCount`, just before) at least the reads.
    #[test]
    fn performance_information_lines_up_with_the_memory_status() {
        let (buf, len) = query_performance_information().expect("SystemPerformanceInformation");
        assert!(len >= faults::PERF_PAGE_READ_IO_COUNT + 4, "filled {len} bytes");
        let mut si = SYSTEM_INFO::default();
        unsafe { GetSystemInfo(&mut si) };
        let committed = faults::perf_info_u32(&buf, len, faults::PERF_COMMITTED_PAGES).unwrap() as f64 * si.dwPageSize as f64;
        let mut m = MEMORYSTATUSEX { dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
        unsafe { GlobalMemoryStatusEx(&mut m) }.unwrap();
        let status = m.ullTotalPageFile.saturating_sub(m.ullAvailPageFile) as f64;
        assert!((committed - status).abs() < status * 0.05, "committed {committed} vs {status}");
        let reads = faults::perf_info_u32(&buf, len, faults::PERF_PAGE_READ_IO_COUNT).unwrap();
        let pages = faults::perf_info_u32(&buf, len, faults::PERF_PAGE_READ_COUNT).unwrap();
        assert!(pages >= reads, "pages {pages} vs reads {reads}");
        assert!(matches!(page_reads(), (Some(_), Some(_))));
    }


    /// Every GPU DXGI lists can be asked, by the LUID its id carries; a reading is a plausible
    /// temperature or none. Prints what this machine reports (`--nocapture`).
    #[test]
    fn wddm_temperature_of_each_listed_gpu() {
        for (id, name, _, _) in dxgi_adapters().0 {
            let (high, low) = parse_luid(&id).expect("DXGI ids carry the LUID");
            let t = wddm_temperature(high, low);
            println!("{id} {name}: {t:?}");
            assert!(t.is_none_or(|c| c > 0.0 && c <= 200.0), "{t:?}");
        }
        assert_eq!(wddm_temperature(-1, 0xffff_fff0), None, "no such adapter");
    }

    /// The collector as the app runs it (GPU detail and so NVML off): every GPU's temperature is
    /// WDDM's or none, never another source's, and a plausible figure. Prints what this machine
    /// reports and why (`--nocapture`).
    #[test]
    fn collector_gpu_temperatures_without_nvml() {
        let (listed, displays) = dxgi_adapters();
        println!("battery {} displays {displays:?} of {:?}", has_battery(), listed.iter().map(|k| &k.0).collect::<Vec<_>>());
        let mut c = Collector::new();
        let _ = c.collect();
        let (snap, _) = c.collect();
        for a in &snap.gpu.adapters {
            println!("{} {}: {:?}", a.id, a.name, a.temps);
            assert!(a.temps.iter().all(|t| t.source == "WDDM" || t.source == "HWiNFO"), "{:?}", a.temps);
            assert!(a.temps.iter().all(|t| t.c > 0.0 && t.c <= 200.0));
        }
    }

    /// Where the processor driver has an energy meter (Windows 11, RAPL), the second sample has a
    /// plausible package power from it; elsewhere the query is dropped after [`RAPL_TRIES`]
    /// samples. Prints what this machine reports (`--nocapture`).
    #[test]
    fn cpu_package_power_where_windows_reports_it() {
        let mut c = Collector::new();
        let (first, _) = c.collect();
        let seen_first = c.rapl_seen;
        std::thread::sleep(Duration::from_millis(500));
        let (s, _) = c.collect();
        println!("meter {} power {:?}", c.rapl_seen, s.cpu.power);
        if !c.rapl_seen {
            for _ in 2..RAPL_TRIES {
                c.collect();
            }
            assert!(c.rapl_seen || c.rapl.is_none(), "given up without a package channel");
        } else if seen_first {
            assert!(first.cpu.power.is_none(), "no value from a single reading");
            let p = s.cpu.power.expect("a value from two readings");
            assert_eq!(p.source, crate::metrics::cpu_power::SOURCE_WINDOWS);
            assert!(p.watts > 0.0 && p.watts < 1000.0, "{p:?}");
            assert!(!p.packages.is_empty());
        }
    }



    /// Both sources of per-disk figures on this machine: PDH's instances and the disks read
    /// directly name the same disks with the same drive letters, and the collector lists them.
    /// Either may be missing on a machine (that is why there are two), so each is only checked
    /// when it answers.
    #[test]
    fn disks_are_listed_one_by_one() {
        let mut c = Collector::new();
        let mut direct = DiskIoctl::new();
        let _ = (c.collect(), direct.sample());
        std::thread::sleep(Duration::from_millis(200));
        let (s, _) = c.collect();
        let direct = direct.sample();
        eprintln!("{:?}\ndirect {direct:?}", s.disk.drives);
        for d in &s.disk.drives {
            assert_eq!(d.name, format!("Disk {}", d.id));
            // A Windows disk is listed only with a reading (read both times).
            assert!(d.title.starts_with(&d.name) && d.active_pct.is_some_and(|a| (0.0..=100.0).contains(&a)), "{d:?}");
            assert_eq!((d.model.clone(), d.firmware.clone()), storage_model(d.id.parse().unwrap()));
            // A disk with drive letters says how full they are; used space moves between two
            // readings, the total does not.
            // A volume on several disks is on none of them; a disk without letters has no figure.
            assert!(!d.volumes.is_empty() || d.space.is_none(), "{d:?}");
            assert!(d.space.is_none_or(|(used, total)| used <= total && total > 0), "{d:?}");
        }
        if !direct.is_empty() && !s.disk.drives.is_empty() {
            let titles: Vec<String> = direct.iter().map(|d| windows_drive(d, "", "").title).collect();
            assert_eq!(titles, s.disk.drives.iter().map(|d| d.title.clone()).collect::<Vec<_>>());
        }
    }

    /// The call wants a whole number of entries (a 4 KiB buffer fails with a length mismatch);
    /// one entry per logical processor reaches the per-core graphs.
    #[test]
    fn processor_performance_per_core() {
        let e = windecode::PROCESSOR_PERFORMANCE;
        let mut c = Collector::new();
        let buf = query_processor_performance(e * c.logical).unwrap();
        assert_eq!(buf.len(), e * c.logical);
        let _ = c.collect();
        std::thread::sleep(Duration::from_millis(200));
        let (s, _) = c.collect();
        assert_eq!(s.cpu.per_core_pct.len(), s.cpu.logical_count);
        assert_eq!(s.cpu.per_core_kernel_pct.len(), s.cpu.logical_count);
    }

    /// The decoders read what the typed structures of the `windows` crate read, on this machine's
    /// own buffers: the PDH item arrays as the reader read them before #244 (item by item through
    /// `PDH_FMT_COUNTERVALUE_ITEM_W` and `PDH_RAW_COUNTER_ITEM_W`) and the interface table row by
    /// row through `MIB_IF_ROW2`.
    #[test]
    fn decoders_read_what_the_typed_structures_read() {
        let pdh = Pdh::new(&[("gpu_engine", r"\GPU Engine(*)\Utilization Percentage"), ("cpu_perf", r"\Processor Information(*)\% Processor Performance")]).expect("PDH");
        std::thread::sleep(Duration::from_millis(200));
        pdh.collect();
        for key in ["gpu_engine", "cpu_perf"] {
            let Some((buf, count)) = pdh.fmt_buffer(key) else { continue };
            let items = buf.as_ptr() as *const PDH_FMT_COUNTERVALUE_ITEM_W;
            let typed: Vec<(String, f64)> = (0..count)
                .filter_map(|i| {
                    // SAFETY: PDH wrote `count` items into `buf`; the names point into it.
                    let it = unsafe { &*items.add(i) };
                    (it.FmtValue.CStatus <= 1).then(|| (unsafe { it.szName.to_string() }.unwrap_or_default(), unsafe { it.FmtValue.Anonymous.doubleValue }))
                })
                .collect();
            let decoded = windecode::decode_fmt_array(as_bytes(&buf), buf.as_ptr() as usize, count);
            assert_eq!(decoded, typed, "{key}");
            assert!(!decoded.is_empty() || key == "gpu_engine", "{key}");
        }
        let rapl = Pdh::new(&[("energy", r"\Energy Meter(*)\Energy")]).expect("PDH");
        rapl.collect();
        if let Some((buf, count)) = rapl.raw_buffer("energy") {
            let items = buf.as_ptr() as *const PDH_RAW_COUNTER_ITEM_W;
            let typed: Vec<(String, i64)> = (0..count)
                .filter_map(|i| {
                    // SAFETY: as above.
                    let it = unsafe { &*items.add(i) };
                    (it.RawValue.CStatus <= 1).then(|| (unsafe { it.szName.to_string() }.unwrap_or_default(), it.RawValue.FirstValue))
                })
                .collect();
            assert_eq!(windecode::decode_raw_array(as_bytes(&buf), buf.as_ptr() as usize, count), typed);
        }
        let mut table: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
        // SAFETY: the table is read before it is freed, once.
        unsafe {
            GetIfTable2(&mut table).ok().unwrap();
            let n = (*table).NumEntries as usize;
            let mut typed = Vec::new();
            let mut link = 0u64;
            let mut rows: Vec<_> = std::slice::from_raw_parts((*table).Table.as_ptr(), n).iter().collect();
            rows.retain(|r| r.InterfaceAndOperStatusFlags._bitfield & 1 != 0 && r.Type != 24 && r.OperStatus == windows::Win32::NetworkManagement::Ndis::IfOperStatusUp);
            // Accelerated networking (the CI runners have it): only the Hyper-V adapter counts.
            let hyper_v = |r: &windows::Win32::NetworkManagement::IpHelper::MIB_IF_ROW2| String::from_utf16_lossy(&r.Description).contains("Hyper-V");
            for r in &rows {
                if !hyper_v(r) && r.PermanentPhysicalAddress.iter().any(|b| *b != 0) && rows.iter().any(|o| hyper_v(o) && o.PermanentPhysicalAddress == r.PermanentPhysicalAddress) {
                    continue;
                }
                typed.push((r.InterfaceLuid.Value, r.InOctets, r.OutOctets));
                link = link.saturating_add(r.ReceiveLinkSpeed.max(r.TransmitLinkSpeed));
            }
            let decoded = windecode::decode_if_table(if_table_bytes(table));
            FreeMibTable(table as *const _);
            assert_eq!(decoded, (typed, link));
        }
        let m = windecode::decode_memory(as_bytes(&memory_status().unwrap()), performance_info().as_ref().map(|p| as_bytes(p))).unwrap();
        let mut typed = MEMORYSTATUSEX { dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
        unsafe { GlobalMemoryStatusEx(&mut typed) }.unwrap();
        assert_eq!((m.total, m.commit_limit), (typed.ullTotalPhys, typed.ullTotalPageFile));
        assert!(m.cached.is_some_and(|c| c > 0 && c < m.total));
    }

    /// Writes the fixtures of the second part of #244: `GetSystemTimes`, the
    /// `SystemPerformanceInformation` reply the hard faults are read from, `GetDiskFreeSpaceExW`
    /// for C: and the registry values of the base clock and the display drivers. Not run by `cargo
    /// test`; to capture again (Windows, not elevated):
    ///
    /// ```sh
    /// TMOP_CAPTURE_FIXTURES=tests/fixtures/windows cargo test --lib -- --ignored --exact metrics::imp::tests::capture_system_fixtures
    /// ```
    ///
    /// The registry values are scrubbed (`windecode::fixture::scrub_registry`: display drivers
    /// that are not part of Windows renamed, the base clock made neutral). Read every file
    /// before committing it.
    #[test]
    #[ignore = "writes fixture files; run by hand to capture them again"]
    fn capture_system_fixtures() {
        use windecode::fixture::{encode_registry, scrub_registry, RegRecord};
        let dir = std::path::PathBuf::from(std::env::var("TMOP_CAPTURE_FIXTURES").expect("TMOP_CAPTURE_FIXTURES names the output folder"));
        std::fs::create_dir_all(&dir).unwrap();
        let save = |name: &str, count: usize, bytes: &[u8]| {
            std::fs::write(dir.join(name), windecode::fixture::write(0, count, bytes)).unwrap();
            println!("{name}: {} bytes, count {count}", bytes.len());
        };
        let (mut idle, mut kernel, mut user) = (FILETIME::default(), FILETIME::default(), FILETIME::default());
        unsafe { GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)) }.unwrap();
        save("system_times.bin", 0, &[ft(idle), ft(kernel), ft(user)].map(u64::to_le_bytes).concat());
        let (buf, filled) = query_performance_information().unwrap();
        save("system_performance_information.bin", filled, &buf[..filled]);
        {
            use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
            let root = wide(r"C:\");
            let (mut free, mut total) = (0u64, 0u64);
            unsafe { GetDiskFreeSpaceExW(PCWSTR(root.as_ptr()), Some(&mut free), Some(&mut total), None) }.unwrap();
            let mut space = [free.to_le_bytes(), total.to_le_bytes()].concat();
            windecode::fixture::scrub_volume_space(&mut space);
            save("volume_space.bin", 0, &space);
        }
        let mut mhz: Vec<RegRecord> = registry_cpu_mhz().into_iter().map(|(ty, data)| (String::new(), "~MHz".to_string(), ty, data)).collect();
        scrub_registry(&mut mhz);
        save("registry_cpu_mhz.bin", mhz.len(), &encode_registry(&mhz));
        let mut class: Vec<RegRecord> = Vec::new();
        for k in display_class_keys() {
            for (name, v) in [("DriverDesc", k.driver_desc), ("HardwareInformation.qwMemorySize", k.qw_memory_size), ("HardwareInformation.MemorySize", k.memory_size)] {
                if let Some((ty, data)) = v {
                    class.push((k.subkey.clone(), name.to_string(), ty, data));
                }
            }
        }
        scrub_registry(&mut class);
        save("registry_display_class.bin", class.len(), &encode_registry(&class));
        println!("{:?}", windecode::display_driver_memory(&windecode::fixture::display_class(&class)));
    }

    /// Writes this machine's raw buffers as fixtures (#244). Not run by `cargo test`; to capture
    /// again (Windows, not elevated):
    ///
    /// ```sh
    /// TMOP_CAPTURE_FIXTURES=tests/fixtures/windows cargo test --lib -- --ignored --exact metrics::imp::tests::capture_fixtures
    /// ```
    ///
    /// What could name the machine or its user is replaced (see `tests/fixtures/README.md`): the
    /// disk's serial number, the network interfaces' GUIDs, names and hardware addresses; the
    /// interface table keeps the counted interfaces and a few others. Read every file before
    /// committing it.
    #[test]
    #[ignore = "writes fixture files; run by hand to capture them again"]
    fn capture_fixtures() {
        let dir = std::path::PathBuf::from(std::env::var("TMOP_CAPTURE_FIXTURES").expect("TMOP_CAPTURE_FIXTURES names the output folder"));
        std::fs::create_dir_all(&dir).unwrap();
        let save = |name: &str, base: usize, count: usize, bytes: &[u8]| {
            std::fs::write(dir.join(name), windecode::fixture::write(base, count, bytes)).unwrap();
            println!("{name}: {} bytes, count {count}", bytes.len());
        };
        let pdh = Pdh::new(&[
            ("gpu_engine", r"\GPU Engine(*)\Utilization Percentage"),
            ("gpu_mem", r"\GPU Adapter Memory(*)\Dedicated Usage"),
            ("gpu_shared", r"\GPU Adapter Memory(*)\Shared Usage"),
            ("process_dedicated", r"\GPU Process Memory(*)\Dedicated Usage"),
            ("cpu_perf", r"\Processor Information(*)\% Processor Performance"),
            ("disk_idle_each", r"\PhysicalDisk(*)\% Idle Time"),
            ("disk_read_each", r"\PhysicalDisk(*)\Disk Read Bytes/sec"),
            ("thermal", r"\Thermal Zone Information(*)\Temperature"),
        ])
        .expect("PDH");
        std::thread::sleep(Duration::from_millis(1000));
        pdh.collect();
        for (key, file) in [
            ("gpu_engine", "pdh_gpu_engine.bin"),
            ("gpu_mem", "pdh_gpu_adapter_dedicated.bin"),
            ("gpu_shared", "pdh_gpu_adapter_shared.bin"),
            ("process_dedicated", "pdh_gpu_process_dedicated.bin"),
            ("cpu_perf", "pdh_processor_performance.bin"),
            ("disk_idle_each", "pdh_disk_idle.bin"),
            ("disk_read_each", "pdh_disk_read.bin"),
            ("thermal", "pdh_thermal_zone.bin"),
        ] {
            match pdh.fmt_buffer(key) {
                // Hundreds of engine instances: per adapter and engine type the busiest two
                // processes and every one at work, each item and its name as captured, the
                // strings packed after the items (the pointers rewritten for the same base).
                Some((buf, count)) if key == "gpu_engine" => {
                    let (bytes, base) = (as_bytes(&buf), buf.as_ptr() as usize);
                    let mut items: Vec<(usize, String, f64)> = (0..count)
                        .filter_map(|i| {
                            let at = i * windecode::PDH_FMT_ITEM;
                            let name = windecode::wide_z(bytes, base, windecode::u64_at(bytes, at)? as usize).and_then(windecode::utf16)?;
                            Some((i, name, f64::from_le_bytes(bytes[at + 16..at + 24].try_into().ok()?)))
                        })
                        .collect();
                    items.sort_by(|a, b| b.2.total_cmp(&a.2));
                    let mut per: HashMap<(String, String), usize> = HashMap::new();
                    items.retain(|(_, name, v)| {
                        let Some((_, luid, eng)) = windecode::parse_gpu_instance(name) else { return false };
                        let n = per.entry((luid, eng)).or_default();
                        *n += 1;
                        *n <= 2 || *v > 0.0
                    });
                    items.sort_by_key(|i| i.0);
                    let mut out = vec![0u8; items.len() * windecode::PDH_FMT_ITEM];
                    for (k, (i, name, _)) in items.iter().enumerate() {
                        let (from, to) = (i * windecode::PDH_FMT_ITEM, k * windecode::PDH_FMT_ITEM);
                        out[to..to + windecode::PDH_FMT_ITEM].copy_from_slice(&bytes[from..from + windecode::PDH_FMT_ITEM]);
                        let ptr = (base + out.len()) as u64;
                        out[to..to + 8].copy_from_slice(&ptr.to_le_bytes());
                        out.extend(name.encode_utf16().chain([0]).flat_map(|u| u.to_le_bytes()));
                    }
                    save(file, base, items.len(), &out);
                }
                Some((buf, count)) => save(file, buf.as_ptr() as usize, count, as_bytes(&buf)),
                None => println!("{file}: no such counter here"),
            }
        }
        let rapl = Pdh::new(&[("energy", r"\Energy Meter(*)\Energy")]).expect("PDH");
        rapl.collect();
        if let Some((buf, count)) = rapl.raw_buffer("energy") {
            let mut b = as_bytes(&buf).to_vec();
            windecode::fixture::scrub_pdh_raw_times(&mut b, count);
            save("pdh_energy_meter_raw.bin", buf.as_ptr() as usize, count, &b);
        }
        let mut si = SYSTEM_INFO::default();
        unsafe { GetSystemInfo(&mut si) };
        let logical = si.dwNumberOfProcessors as usize;
        save("processor_performance.bin", 0, 0, &query_processor_performance(windecode::PROCESSOR_PERFORMANCE * logical).unwrap());
        let mut power = as_bytes(&processor_power(logical).unwrap()).to_vec();
        windecode::fixture::scrub_processor_power(&mut power);
        save("processor_power.bin", 0, 0, &power);
        save("memory_status.bin", 0, 0, as_bytes(&memory_status().unwrap()));
        save("performance_information.bin", 0, 0, as_bytes(&performance_info().unwrap()));
        let h = open_device(r"\\.\PhysicalDrive0").expect("disk 0");
        let perf = disk_performance(h);
        close_device(h);
        let mut perf = as_bytes(&perf.unwrap()).to_vec();
        windecode::fixture::scrub_disk_performance(&mut perf);
        save("disk_performance.bin", 0, 0, &perf);
        // The storage descriptor, its strings made neutral, serial number and raw properties blanked.
        {
            use windows::Win32::System::Ioctl::{PropertyStandardQuery, StorageDeviceProperty, IOCTL_STORAGE_QUERY_PROPERTY, STORAGE_PROPERTY_QUERY};
            use windows::Win32::System::IO::DeviceIoControl;
            let h = open_device(r"\\.\PhysicalDrive0").unwrap();
            let query = STORAGE_PROPERTY_QUERY { PropertyId: StorageDeviceProperty, QueryType: PropertyStandardQuery, ..Default::default() };
            let mut buf = [0u64; 128];
            let mut ret = 0u32;
            unsafe { DeviceIoControl(h, IOCTL_STORAGE_QUERY_PROPERTY, Some(&query as *const _ as *const std::ffi::c_void), std::mem::size_of::<STORAGE_PROPERTY_QUERY>() as u32, Some(buf.as_mut_ptr().cast()), std::mem::size_of_val(&buf) as u32, Some(&mut ret), None) }.unwrap();
            close_device(h);
            let mut b = as_bytes(&buf)[..ret as usize].to_vec();
            windecode::fixture::scrub_storage_descriptor(&mut b);
            save("storage_device_descriptor.bin", 0, 0, &b);
        }
        // The extents of C:.
        {
            use windows::Win32::System::IO::DeviceIoControl;
            let h = open_device(r"\\.\C:").unwrap();
            let mut buf = [0u64; 1 + 16 * 3];
            let mut ret = 0u32;
            unsafe { DeviceIoControl(h, 0x0056_0000, None, 0, Some(buf.as_mut_ptr().cast()), std::mem::size_of_val(&buf) as u32, Some(&mut ret), None) }.unwrap();
            close_device(h);
            save("volume_disk_extents.bin", 0, 0, &as_bytes(&buf)[..ret as usize]);
        }
        // The interface table: the counted interfaces and up to four others, scrubbed.
        {
            let mut table: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
            let all = unsafe {
                GetIfTable2(&mut table).ok().unwrap();
                let b = if_table_bytes(table).to_vec();
                FreeMibTable(table as *const _);
                b
            };
            let rows: Vec<&[u8]> = all[windecode::IF_TABLE_FIRST..].as_chunks::<{ windecode::IF_ROW }>().0.iter().map(|r| &r[..]).collect();
            let counted = |r: &[u8]| windecode::decode_if_table(&[&[1u8, 0, 0, 0, 0, 0, 0, 0][..], r].concat()).0.len() == 1;
            let mut keep: Vec<&[u8]> = rows.iter().copied().filter(|r| counted(r)).collect();
            keep.extend(rows.iter().copied().filter(|r| !counted(r)).take(4));
            let mut out = Vec::new();
            out.extend((keep.len() as u32).to_le_bytes());
            out.extend([0u8; 4]);
            for (i, r) in keep.iter().enumerate() {
                let mut r = r.to_vec();
                let wide = |s: String, n: usize| {
                    let mut v: Vec<u8> = s.encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
                    v.resize(n, 0);
                    v
                };
                r[12..28].fill(0); // InterfaceGuid
                r[28..542].copy_from_slice(&wide(format!("Interface {i}"), 514)); // Alias
                r[542..1056].copy_from_slice(&wide(format!("Network adapter {i}"), 514)); // Description
                for mac in [1060..1092, 1092..1124] {
                    let len = windecode::u32_at(&r, 1056).unwrap().min(32) as usize;
                    let mut fake = [0u8; 32];
                    if len > 0 {
                        fake[0] = 0x02;
                        fake[len - 1] = i as u8 + 1;
                    }
                    r[mac].copy_from_slice(&fake);
                }
                r[1168..1184].fill(0); // NetworkGuid
                out.extend(r);
            }
            save("if_table.bin", 0, 0, &out);
        }
        for (i, (id, _, _, _)) in dxgi_adapters().0.iter().enumerate() {
            let (high, low) = parse_luid(id).unwrap();
            if let Some(p) = adapter_perfdata(high, low) {
                let mut p = as_bytes(&p).to_vec();
                windecode::fixture::scrub_adapter_perfdata(&mut p);
                save(&format!("adapter_perfdata_{i}.bin"), 0, 0, &p);
            }
        }
    }
}
