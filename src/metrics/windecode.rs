//! The decoding half of the Windows readers (#244): what a system call filled in (a byte buffer,
//! a plain structure, a PDH counter array) turned into TMOP's values, with no system call and no
//! `unsafe`. The calls themselves stay in `win.rs`; each hands its bytes to a function here, so
//! the same code runs on bytes captured from a real machine (`tests/fixtures/windows`, see
//! `TESTING.md`) and on any bytes a property test makes up.
//!
//! Every decoder reads only inside the slice it is given and returns no reading (or fewer items)
//! for bytes that do not hold what it expects: a buffer too short, a count larger than the buffer,
//! a string pointer outside it, a string without its terminating NUL. None of them panics, loops
//! without end or reads out of bounds, whatever the input (`windecode::props`).
//!
//! Rule 53 (#244, continuing the numbered list of `metrics/props.rs` and `reading.rs`): a reader's
//! decoder given input that is not what the system would write (cut short, a count or pointer
//! past its end, a value that is not a number, negative, or too large for its type) gives no
//! reading for that figure, or leaves the item out; it never panics, never wraps or overflows, and
//! never turns the bad value into 0 or into a figure outside the figure's range (a share outside
//! 0-100, a temperature that no working machine has, a page file use above the page files' size).
//! Checked by `windecode::props` and `process::windecode::props` with generated input, and by
//! `every_capture_cut_short` with each captured buffer cut at many lengths.
//!
//! Layouts are those of 64-bit Windows (x64 and ARM64, the targets TMOP ships for), written out
//! as offsets so the decoders compile, and their property tests run, on every OS; on Windows a
//! test checks each offset against the SDK's structures as the `windows` crate lays them out (the
//! process list's, in `process/windecode.rs`, against a structure declared by hand in its tests:
//! the `windows` crate has none).
//!
//! Pointers inside a buffer (PDH's instance names, a process's image name) are absolute addresses
//! of the buffer the system filled; the decoders take that buffer's address (`base`) to turn them
//! into offsets, so a captured buffer is read as it was filled.

#![cfg_attr(not(windows), allow(dead_code))]
// The decoders read bytes with safe slicing only: no undefined behaviour for Miri to find (#244).
#![deny(unsafe_code)]

use super::clock::perf_mhz;
use super::common::{fold_gpu, DiskCounters, EngineUse, Ticks};
use super::GpuSample;
use std::collections::HashMap;

/// The `N` bytes at `at`, when they are all inside `b`.
fn bytes<const N: usize>(b: &[u8], at: usize) -> Option<[u8; N]> {
    b.get(at..at.checked_add(N)?)?.try_into().ok()
}

pub(crate) fn u16_at(b: &[u8], at: usize) -> Option<u16> {
    bytes(b, at).map(u16::from_le_bytes)
}

pub(crate) fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    bytes(b, at).map(u32::from_le_bytes)
}

pub(crate) fn u64_at(b: &[u8], at: usize) -> Option<u64> {
    bytes(b, at).map(u64::from_le_bytes)
}

pub(crate) fn i64_at(b: &[u8], at: usize) -> Option<i64> {
    bytes(b, at).map(i64::from_le_bytes)
}

fn f64_at(b: &[u8], at: usize) -> Option<f64> {
    bytes(b, at).map(f64::from_le_bytes)
}

/// The UTF-16 code units of `b` (little-endian pairs; an odd last byte is not one).
pub(crate) fn units(b: &[u8]) -> impl Iterator<Item = u16> + Clone + '_ {
    b.as_chunks::<2>().0.iter().map(|p| u16::from_le_bytes(*p))
}

/// The bytes of the NUL-terminated UTF-16 string that pointer `ptr` names inside `buf` (which
/// the system filled at address `base`), without its NUL: `None` when the pointer is null,
/// outside the buffer, or the string has no NUL before the buffer ends.
pub(crate) fn wide_z(buf: &[u8], base: usize, ptr: usize) -> Option<&[u8]> {
    let tail = buf.get(ptr.checked_sub(base)?..)?;
    let n = units(tail).position(|u| u == 0)?;
    Some(&tail[..n * 2])
}

/// UTF-16 bytes as text; `None` when they are not valid UTF-16 (an unpaired surrogate). One
/// allocation, as `String::from_utf16`.
pub(crate) fn utf16(b: &[u8]) -> Option<String> {
    let mut s = String::with_capacity(b.len() / 2);
    for c in char::decode_utf16(units(b)) {
        s.push(c.ok()?);
    }
    Some(s)
}

/// UTF-16 bytes as text, an unpaired surrogate as U+FFFD. One allocation, as
/// `String::from_utf16_lossy`.
pub(crate) fn utf16_lossy(b: &[u8]) -> String {
    let mut s = String::with_capacity(b.len() / 2);
    s.extend(char::decode_utf16(units(b)).map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER)));
    s
}

// ---------------------------------------------------------------------------------------------
// PDH counter arrays

/// `PDH_FMT_COUNTERVALUE_ITEM_W`: the name pointer, then `PDH_FMT_COUNTERVALUE` (`CStatus`, and the
/// value as a double, `PDH_FMT_DOUBLE`).
pub(crate) const PDH_FMT_ITEM: usize = 24;
pub(crate) const PDH_FMT_ITEM_STATUS: usize = 8;
pub(crate) const PDH_FMT_ITEM_VALUE: usize = 16;
/// `PDH_RAW_COUNTER_ITEM_W`: the name pointer, then `PDH_RAW_COUNTER` (`CStatus`, `TimeStamp`,
/// `FirstValue`, `SecondValue`, `MultiCount`).
pub(crate) const PDH_RAW_ITEM: usize = 48;
pub(crate) const PDH_RAW_ITEM_STATUS: usize = 8;
pub(crate) const PDH_RAW_ITEM_FIRST: usize = 24;

/// A counter value PDH marked as valid: `PDH_CSTATUS_VALID_DATA` (0) or `PDH_CSTATUS_NEW_DATA` (1).
pub(crate) fn counter_status_ok(status: u32) -> bool {
    status <= 1
}

/// A formatted single value as `PdhGetFormattedCounterValue` returns it: the call's status and the
/// value's `CStatus`; no reading unless both say the value is there.
pub(crate) fn counter_value(call_status: u32, c_status: u32, value: f64) -> Option<f64> {
    (call_status == 0 && counter_status_ok(c_status)).then_some(value)
}

/// The instance name of an item: its UTF-16 text, or "" when it is not readable (the pointer
/// outside the buffer, no NUL, or not valid UTF-16), as the reader always had it.
fn item_name(buf: &[u8], base: usize, ptr: usize) -> String {
    wide_z(buf, base, ptr).and_then(utf16).unwrap_or_default()
}

/// The `count` items of `PdhGetFormattedCounterArrayW` (`PDH_FMT_DOUBLE`) in `buf`, filled at
/// address `base`, as (instance, value); items PDH marked as not valid are left out, as are items
/// past the end of the buffer.
pub fn decode_fmt_array(buf: &[u8], base: usize, count: usize) -> Vec<(String, f64)> {
    let n = count.min(buf.len() / PDH_FMT_ITEM);
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let at = i * PDH_FMT_ITEM;
        let (Some(name), Some(status), Some(value)) = (u64_at(buf, at), u32_at(buf, at + PDH_FMT_ITEM_STATUS), f64_at(buf, at + PDH_FMT_ITEM_VALUE)) else { break };
        if !counter_status_ok(status) {
            continue;
        }
        out.push((item_name(buf, base, name as usize), value));
    }
    out
}

/// The `count` items of `PdhGetRawCounterArrayW` in `buf`, filled at address `base`, as
/// (instance, first raw value); items PDH marked as not valid are left out.
pub fn decode_raw_array(buf: &[u8], base: usize, count: usize) -> Vec<(String, i64)> {
    let n = count.min(buf.len() / PDH_RAW_ITEM);
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let at = i * PDH_RAW_ITEM;
        let (Some(name), Some(status), Some(first)) = (u64_at(buf, at), u32_at(buf, at + PDH_RAW_ITEM_STATUS), i64_at(buf, at + PDH_RAW_ITEM_FIRST)) else { break };
        if !counter_status_ok(status) {
            continue;
        }
        out.push((item_name(buf, base, name as usize), first));
    }
    out
}

/// The ACPI thermal zones of PDH's `Thermal Zone Information(*)\Temperature` (Kelvin) in °C. A zone
/// whose sensor is not implemented reads 0 K and is left out (anything at or below 200 K is), and
/// so is one that is not a temperature a working machine has (1000 K or more, NaN, infinite): no
/// reading rather than a made-up one.
pub fn thermal_zones(items: Vec<(String, f64)>) -> Vec<(String, f32)> {
    items.into_iter().filter(|(_, k)| *k > 200.0 && *k < 1000.0).map(|(n, k)| (n, (k - 273.15) as f32)).collect()
}

/// The grouped disk reading from PDH's `PhysicalDisk(_Total)`: active time (100 - % idle time) and
/// the read and write rates; no reading unless all three are there and are numbers (a rate is
/// never negative).
pub fn pdh_disk_total(idle: Option<f64>, read: Option<f64>, write: Option<f64>) -> Option<(f32, f64, f64)> {
    let (idle, read, write) = (idle.filter(|v| v.is_finite())?, read.filter(|v| *v >= 0.0 && v.is_finite())?, write.filter(|v| *v >= 0.0 && v.is_finite())?);
    Some(((100.0 - idle).clamp(0.0, 100.0) as f32, read, write))
}

/// The page files' use in bytes from PDH's `Paging File(_Total)\% Usage` and their size: no reading
/// for a share that is not a number or is negative, never more than the page files hold.
pub fn pagefile_used(pct: Option<f64>, size: u64) -> Option<u64> {
    pct.filter(|p| p.is_finite() && *p >= 0.0).map(|pct| ((pct.clamp(0.0, 100.0) / 100.0 * size as f64) as u64).min(size))
}

// ---------------------------------------------------------------------------------------------
// CPU

/// `SYSTEM_PROCESSOR_PERFORMANCE_INFORMATION`: IdleTime, KernelTime (idle included), UserTime,
/// DpcTime, InterruptTime (i64, 100 ns), InterruptCount (u32), padded to 48 bytes.
pub(crate) const PROCESSOR_PERFORMANCE: usize = 48;

/// Each logical processor's times from a `SystemProcessorPerformanceInformation` buffer, one entry
/// per whole 48 bytes. The times are the kernel's signed counters read as unsigned, as before.
pub fn decode_processor_performance(buf: &[u8]) -> Vec<Ticks> {
    buf.as_chunks::<PROCESSOR_PERFORMANCE>()
        .0
        .iter()
        .map(|e| Ticks { idle: i64_at(e, 0).unwrap_or(0) as u64, kernel: i64_at(e, 8).unwrap_or(0) as u64, user: i64_at(e, 16).unwrap_or(0) as u64 })
        .collect()
}

/// `GetSystemTimes`' three FILETIMEs (idle, kernel with idle, user; 100 ns), 24 bytes.
pub(crate) const SYSTEM_TIMES: usize = 24;

/// All processors' times from `GetSystemTimes`' reply; `None` when it is cut short.
pub fn decode_system_times(b: &[u8]) -> Option<Ticks> {
    if b.len() < SYSTEM_TIMES {
        return None;
    }
    Some(Ticks { idle: u64_at(b, 0)?, kernel: u64_at(b, 8)?, user: u64_at(b, 16)? })
}

/// `PROCESSOR_POWER_INFORMATION`: Number, MaxMhz, CurrentMhz, MhzLimit, MaxIdleState,
/// CurrentIdleState (u32 each).
pub(crate) const PROCESSOR_POWER: usize = 24;

/// The highest `MaxMhz` and `MhzLimit` of the logical processors in a
/// `CallNtPowerInformation(ProcessorInformation)` buffer; `None` without a whole entry.
/// (`CurrentMhz` stays at the base clock, so it is not read: #243, rule 38.)
pub fn decode_processor_power(buf: &[u8]) -> Option<(u32, u32)> {
    let entries = buf.as_chunks::<PROCESSOR_POWER>().0;
    if entries.is_empty() {
        return None;
    }
    let (mut max, mut limit) = (0u32, 0u32);
    for e in entries {
        max = max.max(u32_at(e, 4).unwrap_or(0));
        limit = limit.max(u32_at(e, 12).unwrap_or(0));
    }
    Some((max, limit))
}

// ---------------------------------------------------------------------------------------------
// Memory

/// `MEMORYSTATUSEX` (64 bytes): dwLength, dwMemoryLoad, then ullTotalPhys, ullAvailPhys,
/// ullTotalPageFile, ullAvailPageFile, ... (u64).
pub(crate) const MEMORY_STATUS: usize = 64;
/// `PERFORMANCE_INFORMATION` (104 bytes): `SystemCache` (pages) at 48, `PageSize` at 80.
pub(crate) const PERFORMANCE_INFORMATION: usize = 104;

/// The memory figures `GlobalMemoryStatusEx` and `GetPerformanceInfo` give.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MemoryFigures {
    pub total: u64,
    pub available: u64,
    pub used_pct: Option<f32>,
    pub commit_used: u64,
    pub commit_limit: u64,
    /// The page files' size: the commit limit is physical memory plus the page files.
    pub swap_total: u64,
    /// The system cache in bytes, when `GetPerformanceInfo` answered.
    pub cached: Option<u64>,
}

/// Decodes a `MEMORYSTATUSEX` and, when there is one, a `PERFORMANCE_INFORMATION`; `None` when the
/// status is shorter than the structure. A share of 0 total, or of more available than total, is
/// no reading; a cache size that does not fit in 64 bits is none.
pub fn decode_memory(status: &[u8], perf: Option<&[u8]>) -> Option<MemoryFigures> {
    if status.len() < MEMORY_STATUS {
        return None;
    }
    let total = u64_at(status, 8)?;
    let avail = u64_at(status, 16)?;
    let total_pf = u64_at(status, 24)?;
    let avail_pf = u64_at(status, 32)?;
    let cached = perf.filter(|p| p.len() >= PERFORMANCE_INFORMATION).and_then(|p| u64_at(p, 48)?.checked_mul(u64_at(p, 80)?));
    Some(MemoryFigures {
        total,
        available: avail,
        used_pct: (total > 0 && avail <= total).then(|| ((total - avail) as f64 / total as f64 * 100.0) as f32),
        commit_used: total_pf.saturating_sub(avail_pf),
        commit_limit: total_pf,
        swap_total: total_pf.saturating_sub(total),
        cached,
    })
}

/// The hard-fault counters of a `SystemPerformanceInformation` reply of which the system filled
/// `filled` bytes: the disk reads made to resolve hard faults (`PageReadIoCount`) and the pages
/// they brought in (`PageReadCount`), each `None` where the reply does not reach it.
pub fn decode_page_reads(buf: &[u8], filled: usize) -> (Option<u64>, Option<u64>) {
    use super::faults::{perf_info_u32, PERF_PAGE_READ_COUNT, PERF_PAGE_READ_IO_COUNT};
    let at = |offset| perf_info_u32(buf, filled, offset).map(u64::from);
    (at(PERF_PAGE_READ_IO_COUNT), at(PERF_PAGE_READ_COUNT))
}

// ---------------------------------------------------------------------------------------------
// Disks

/// `GetDiskFreeSpaceExW`'s answers for a volume as 16 bytes: the bytes free to the caller, then
/// its size (u64 each).
pub(crate) const VOLUME_SPACE: usize = 16;

/// A volume's used and total bytes from [`VOLUME_SPACE`] bytes. No reading for a reply cut short,
/// a size of 0 (no medium) or more free than the size (not what the system writes; rule 53).
pub fn decode_volume_space(b: &[u8]) -> Option<(u64, u64)> {
    if b.len() < VOLUME_SPACE {
        return None;
    }
    let (free, total) = (u64_at(b, 0)?, u64_at(b, 8)?);
    (total > 0 && free <= total).then(|| (total - free, total))
}

/// `DISK_PERFORMANCE` (88 bytes): BytesRead, BytesWritten, ReadTime, WriteTime, IdleTime (i64),
/// four u32 counts, QueryTime (i64) at 56, StorageDeviceNumber, StorageManagerName.
pub(crate) const DISK_PERFORMANCE: usize = 88;

/// A disk's cumulative counters from an `IOCTL_DISK_PERFORMANCE` reply; `None` when it is shorter
/// than the structure.
pub fn decode_disk_performance(b: &[u8]) -> Option<DiskCounters> {
    if b.len() < DISK_PERFORMANCE {
        return None;
    }
    Some(DiskCounters { read: i64_at(b, 0)?.max(0) as u64, written: i64_at(b, 8)?.max(0) as u64, idle: i64_at(b, 32)?, query: i64_at(b, 56)? })
}

/// `VOLUME_DISK_EXTENTS`: NumberOfDiskExtents (u32), then from offset 8 extents of 24 bytes that
/// start with the disk number (u32).
pub(crate) const VOLUME_EXTENTS_FIRST: usize = 8;
pub(crate) const DISK_EXTENT: usize = 24;

/// The disk numbers of a volume's extents from an `IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS` reply, in
/// order: as many as the count says and the buffer holds.
pub fn decode_volume_extents(b: &[u8]) -> Vec<u32> {
    let Some(count) = u32_at(b, 0) else { return Vec::new() };
    let room = b.len().saturating_sub(VOLUME_EXTENTS_FIRST) / DISK_EXTENT;
    (0..(count as usize).min(room)).filter_map(|e| u32_at(b, VOLUME_EXTENTS_FIRST + e * DISK_EXTENT)).collect()
}

/// `STORAGE_DEVICE_DESCRIPTOR` (40 bytes before its raw properties): the offsets of the vendor,
/// product, revision and serial number strings at 12, 16, 20 and 24.
pub(crate) const STORAGE_DEVICE_DESCRIPTOR: usize = 40;

/// A disk's model and firmware revision from an `IOCTL_STORAGE_QUERY_PROPERTY`
/// (`StorageDeviceProperty`) reply of `b.len()` bytes; both empty when it is shorter than the
/// descriptor. The serial number is not read.
pub fn decode_storage_descriptor(b: &[u8]) -> (String, String) {
    if b.len() < STORAGE_DEVICE_DESCRIPTOR {
        return Default::default();
    }
    let text = |at: usize| super::common::descriptor_text(b, u32_at(b, at).unwrap_or(0));
    (super::common::disk_model(&text(12), &text(16)), super::common::disk_firmware(&text(20)))
}

// ---------------------------------------------------------------------------------------------
// Network

/// `MIB_IF_TABLE2`: NumEntries (u32), then from offset 8 rows of `MIB_IF_ROW2` (1352 bytes).
pub(crate) const IF_TABLE_FIRST: usize = 8;
pub(crate) const IF_ROW: usize = 1352;
pub(crate) const IF_ROW_LUID: usize = 0;
pub(crate) const IF_ROW_DESCRIPTION: usize = 542;
pub(crate) const IF_ROW_ADDRESS_LENGTH: usize = 1056;
pub(crate) const IF_ROW_PERMANENT_ADDRESS: usize = 1092;
pub(crate) const IF_ROW_TYPE: usize = 1128;
pub(crate) const IF_ROW_FLAGS: usize = 1152;
pub(crate) const IF_ROW_OPER_STATUS: usize = 1156;
pub(crate) const IF_ROW_TRANSMIT_LINK_SPEED: usize = 1192;
pub(crate) const IF_ROW_RECEIVE_LINK_SPEED: usize = 1200;
pub(crate) const IF_ROW_IN_OCTETS: usize = 1208;
pub(crate) const IF_ROW_OUT_OCTETS: usize = 1280;

const IF_TYPE_SOFTWARE_LOOPBACK: u32 = 24;
/// `IfOperStatusUp`.
const IF_OPER_STATUS_UP: u32 = 1;

/// The counted interfaces of a `GetIfTable2` table: each up hardware interface that is not a
/// loopback as (LUID, received octets, sent octets), and their summed link speed (the faster
/// direction of each). Rows past the end of the buffer are not read.
///
/// On a Hyper-V or Azure virtual machine with accelerated networking the traffic runs through a
/// second adapter below the Hyper-V one, with the same permanent address, and both count it. Only
/// the Hyper-V adapter is counted then: it sees all traffic, also while the other is taken away.
pub fn decode_if_table(b: &[u8]) -> (Vec<(u64, u64, u64)>, u64) {
    let Some(n) = u32_at(b, 0) else { return (Vec::new(), 0) };
    let rows = b.get(IF_TABLE_FIRST..).unwrap_or_default().as_chunks::<IF_ROW>().0.iter().take(n as usize);
    // InterfaceAndOperStatusFlags: bit 0 is HardwareInterface.
    let physical = |r: &&[u8; IF_ROW]| r[IF_ROW_FLAGS] & 1 != 0 && u32_at(&r[..], IF_ROW_TYPE) != Some(IF_TYPE_SOFTWARE_LOOPBACK) && u32_at(&r[..], IF_ROW_OPER_STATUS) == Some(IF_OPER_STATUS_UP);
    let counted: Vec<&[u8; IF_ROW]> = rows.filter(physical).collect();
    let synthetic: Vec<&[u8]> = counted.iter().filter(|r| hyper_v_adapter(&r[..])).filter_map(|r| permanent_address(&r[..])).collect();
    let (mut ifs, mut link) = (Vec::new(), 0u64);
    for r in counted {
        if !hyper_v_adapter(r) && permanent_address(r).is_some_and(|a| synthetic.contains(&a)) {
            continue;
        }
        let field = |at| u64_at(r, at).unwrap_or(0);
        ifs.push((field(IF_ROW_LUID), field(IF_ROW_IN_OCTETS), field(IF_ROW_OUT_OCTETS)));
        link = link.saturating_add(field(IF_ROW_RECEIVE_LINK_SPEED).max(field(IF_ROW_TRANSMIT_LINK_SPEED)));
    }
    (ifs, link)
}

/// Whether an interface row describes itself as Hyper-V's ("Microsoft Hyper-V Network Adapter",
/// whose other words Windows translates).
fn hyper_v_adapter(row: &[u8]) -> bool {
    const NAME: &[u8] = b"H\0y\0p\0e\0r\0-\0V\0";
    row[IF_ROW_DESCRIPTION..IF_ROW_ADDRESS_LENGTH].windows(NAME.len()).any(|w| w == NAME)
}

/// An interface row's permanent hardware address; `None` without one.
fn permanent_address(row: &[u8]) -> Option<&[u8]> {
    let len = (u32_at(row, IF_ROW_ADDRESS_LENGTH)? as usize).min(32);
    Some(&row[IF_ROW_PERMANENT_ADDRESS..IF_ROW_PERMANENT_ADDRESS + len]).filter(|a| a.iter().any(|b| *b != 0))
}

// ---------------------------------------------------------------------------------------------
// GPU

/// `D3DKMT_ADAPTER_PERFDATA` (64 bytes): `Temperature` (deci-°C, u32) at 56.
pub(crate) const ADAPTER_PERFDATA: usize = 64;
pub(crate) const ADAPTER_PERFDATA_TEMPERATURE: usize = 56;

/// The GPU temperature of a `KMTQAITYPE_ADAPTERPERFDATA` reply: none when the driver reports none
/// (0) or the reply is shorter than the structure.
pub fn decode_adapter_perfdata(b: &[u8]) -> Option<f32> {
    if b.len() < ADAPTER_PERFDATA {
        return None;
    }
    super::common::deci_celsius(u32_at(b, ADAPTER_PERFDATA_TEMPERATURE)?)
}

// ---------------------------------------------------------------------------------------------
// PDH instance names (GPU engines and memory, processors)

/// Per-core MHz from `Processor Information(*)` instances (`"group,index"`), group 0 only to
/// match the logical-processor count; `None` unless each of the `n` cores has a reading.
pub(crate) fn per_core_perf_mhz(items: &[(String, f64)], base_mhz: u32, n: usize) -> Option<Vec<u32>> {
    if n == 0 {
        return None;
    }
    let mut out = vec![None; n];
    for (name, pct) in items {
        let Some(("0", idx)) = name.split_once(',') else { continue };
        let Ok(i) = idx.parse::<usize>() else { continue };
        if let Some(slot) = out.get_mut(i) {
            *slot = perf_mhz(base_mhz, *pct);
        }
    }
    out.into_iter().collect()
}

/// Parses `pid_1234_luid_0x..._0x..._phys_0_eng_3_engtype_3D` instance names.
pub(crate) fn parse_gpu_instance(name: &str) -> Option<(u32, String, String)> {
    let pid: u32 = name.strip_prefix("pid_")?.split('_').next()?.parse().ok()?;
    let luid_start = name.find("luid_")? + 5;
    let luid: String = name[luid_start..].split('_').take(2).collect::<Vec<_>>().join("_");
    let engtype = name.rsplit_once("engtype_")?.1.to_string();
    Some((pid, luid, engtype))
}

/// Pid (when the name has one) and lowercase LUID of a `GPU Process Memory` (`pid_1_luid_...`) or
/// `GPU Adapter Memory` (`luid_...`) instance, as [`dxgi_adapters`] writes the LUID.
pub(crate) fn parse_gpu_memory_instance(name: &str) -> Option<(Option<u32>, String)> {
    let pid = name.strip_prefix("pid_").and_then(|n| n.split('_').next()?.parse().ok());
    let luid_start = name.find("luid_")? + 5;
    let luid = name[luid_start..].split('_').take(2).collect::<Vec<_>>().join("_").to_ascii_lowercase();
    Some((pid, luid))
}

/// A byte count PDH gave as a double: none when it is negative, NaN or infinite (not a size, and
/// not 0 either); a value above `u64::MAX` is `u64::MAX`.
fn pdh_bytes(v: f64) -> Option<u64> {
    (v.is_finite() && v >= 0.0).then_some(v as u64)
}

/// A memory counter's values summed by adapter (physical GPUs of a linked adapter count as one).
/// An adapter with no value that is a size has no entry (no reading).
pub(crate) fn adapter_memory(items: &[(String, f64)]) -> HashMap<String, u64> {
    let mut out: HashMap<String, u64> = HashMap::new();
    for (name, v) in items {
        if let (Some((None, luid)), Some(v)) = (parse_gpu_memory_instance(name), pdh_bytes(*v)) {
            let e = out.entry(luid).or_default();
            *e = e.saturating_add(v);
        }
    }
    out
}

/// `GPU Process Memory` dedicated and shared values as (pid, adapter) -> (dedicated, shared).
pub(crate) fn process_memory(dedicated: &[(String, f64)], shared: &[(String, f64)]) -> HashMap<(u32, String), (u64, u64)> {
    let mut out: HashMap<(u32, String), (u64, u64)> = HashMap::new();
    for (items, is_shared) in [(dedicated, false), (shared, true)] {
        for (name, v) in items {
            if let (Some((Some(pid), luid)), Some(v)) = (parse_gpu_memory_instance(name), pdh_bytes(*v)) {
                let e = out.entry((pid, luid)).or_default();
                let slot = if is_shared { &mut e.1 } else { &mut e.0 };
                *slot = slot.saturating_add(v);
            }
        }
    }
    out
}

/// The PDH `GPU Engine(*)` instances as engine readings, the one way from those counters to both
/// [`fold_gpu`] (the grouped figures) and `fold_adapters` (each GPU and process), so they see the
/// same readings. Unparsable names are skipped, and so is a value that is not a share (negative,
/// NaN or infinite): no reading of that engine (rule 53).
pub(crate) fn engine_uses(items: &[(String, f64)]) -> impl Iterator<Item = EngineUse> + '_ {
    items.iter().filter(|(_, v)| v.is_finite() && *v >= 0.0).filter_map(|(name, v)| parse_gpu_instance(name).map(|(pid, luid, eng)| (pid, luid, eng, *v)))
}

/// The PDH `GPU Engine(*)` instances folded by [`fold_gpu`].
pub(crate) fn aggregate_gpu(items: &[(String, f64)]) -> (GpuSample, HashMap<u32, f32>) {
    fold_gpu(engine_uses(items))
}

// ---------------------------------------------------------------------------------------------
// Registry values

/// Registry value types (`REG_*`) the readers take.
pub(crate) const REG_SZ: u32 = 1;
pub(crate) const REG_EXPAND_SZ: u32 = 2;
pub(crate) const REG_BINARY: u32 = 3;
pub(crate) const REG_DWORD: u32 = 4;
pub(crate) const REG_QWORD: u32 = 11;

/// A registry value as `RegQueryValueExW` returned it: its type and its data.
pub type RegRaw = (u32, Vec<u8>);

/// A registry string (`REG_SZ`, `REG_EXPAND_SZ` unexpanded): its UTF-16 text up to the first NUL,
/// trimmed; `None` for another type or an empty string. An unpaired surrogate is U+FFFD.
pub fn reg_string((ty, data): &RegRaw) -> Option<String> {
    if *ty != REG_SZ && *ty != REG_EXPAND_SZ {
        return None;
    }
    let n = units(data).position(|u| u == 0).unwrap_or(data.len() / 2);
    Some(utf16_lossy(&data[..n * 2]).trim().to_string()).filter(|s| !s.is_empty())
}

/// The base clock of `HKLM\HARDWARE\DESCRIPTION\System\CentralProcessor\0\~MHz`: a `REG_DWORD`
/// (a `REG_QWORD` or a number in a string is taken too). No reading for 0, a value that does not
/// fit 32 bits, data cut short or another type: no processor runs at 0 MHz (rule 53).
pub fn reg_mhz(raw: &RegRaw) -> Option<u32> {
    let (ty, data) = raw;
    let v = match *ty {
        REG_DWORD => u32_at(data, 0),
        REG_QWORD => u64_at(data, 0).and_then(|v| u32::try_from(v).ok()),
        REG_SZ | REG_EXPAND_SZ => reg_string(raw)?.parse().ok(),
        _ => None,
    };
    v.filter(|m| *m > 0)
}

/// A size in a registry value as display drivers write it: a `REG_QWORD`, a `REG_DWORD`, or
/// `REG_BINARY` of 8 or 4 bytes (older drivers); `None` for anything else.
pub fn reg_size((ty, data): &RegRaw) -> Option<u64> {
    match *ty {
        REG_QWORD => u64_at(data, 0),
        REG_DWORD => u32_at(data, 0).map(u64::from),
        REG_BINARY if data.len() >= 8 => u64_at(data, 0),
        REG_BINARY => u32_at(data, 0).map(u64::from),
        _ => None,
    }
}

/// One subkey of the display adapter class (`{4d36e968-...}\NNNN`): its name and the values the
/// reader takes (`DriverDesc`, `HardwareInformation.qwMemorySize`, `HardwareInformation.MemorySize`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DisplayClassKey {
    pub subkey: String,
    pub driver_desc: Option<RegRaw>,
    pub qw_memory_size: Option<RegRaw>,
    pub memory_size: Option<RegRaw>,
}

/// (driver name, physical memory size) of each display driver: the class's numbered subkeys
/// ("0000") with a name and a size (the 64-bit value, else the older 32-bit one), in order. What
/// Task Manager shows as the dedicated memory size.
pub fn display_driver_memory(keys: &[DisplayClassKey]) -> Vec<(String, u64)> {
    keys.iter()
        .filter(|k| k.subkey.len() == 4 && k.subkey.bytes().all(|b| b.is_ascii_digit()))
        .filter_map(|k| {
            let name = reg_string(k.driver_desc.as_ref()?)?;
            let size = k.qw_memory_size.as_ref().and_then(reg_size).or_else(|| k.memory_size.as_ref().and_then(reg_size))?;
            Some((name, size))
        })
        .collect()
}

#[cfg(test)]
pub(crate) mod fixture {
    //! The container of a captured buffer under `tests/fixtures/windows`: the magic `TMOPFIX1`,
    //! the address the system filled the buffer at (u64), a count (u32, what the call returned
    //! beside the buffer: PDH's item count, else 0), 4 reserved bytes, then the buffer.

    pub const MAGIC: &[u8; 8] = b"TMOPFIX1";
    const HEAD: usize = 24;

    /// (base address, count, buffer) of a fixture file's bytes.
    pub fn read(file: &[u8]) -> (usize, usize, &[u8]) {
        assert_eq!(&file[..8], MAGIC, "not a TMOP fixture");
        let base = u64::from_le_bytes(file[8..16].try_into().unwrap()) as usize;
        let count = u32::from_le_bytes(file[16..20].try_into().unwrap()) as usize;
        (base, count, &file[HEAD..])
    }

    /// A fixture file's bytes.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub fn write(base: usize, count: usize, buf: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(HEAD + buf.len());
        out.extend_from_slice(MAGIC);
        out.extend_from_slice(&(base as u64).to_le_bytes());
        out.extend_from_slice(&(count as u32).to_le_bytes());
        out.extend_from_slice(&[0; 4]);
        out.extend_from_slice(buf);
        out
    }

    /// Programs that are part of Windows: their names stay in a captured process list, every other
    /// one becomes `appNN.exe`.
    pub const WINDOWS_PROGRAMS: &[&str] = &[
        "System", "Registry", "smss.exe", "csrss.exe", "wininit.exe", "services.exe", "lsass.exe", "svchost.exe", "winlogon.exe", "fontdrvhost.exe", "dwm.exe",
        "Memory Compression", "LsaIso.exe", "WUDFHost.exe", "spoolsv.exe", "MsMpEng.exe", "NisSrv.exe", "dasHost.exe", "SgrmBroker.exe", "audiodg.exe", "conhost.exe",
        "dllhost.exe", "sihost.exe", "taskhostw.exe", "explorer.exe", "RuntimeBroker.exe", "SearchHost.exe", "StartMenuExperienceHost.exe", "ctfmon.exe", "WmiPrvSE.exe",
        "TextInputHost.exe", "ShellExperienceHost.exe", "SecurityHealthService.exe", "SecurityHealthSystray.exe", "smartscreen.exe", "ApplicationFrameHost.exe", "SystemSettings.exe",
        "Secure System", "MpDefenderCoreService.exe", "AggregatorHost.exe", "unsecapp.exe", "wlanext.exe", "UserOOBEBroker.exe", "SearchIndexer.exe", "LockApp.exe",
    ];

    /// 2020-01-01T00:00:00Z as a FILETIME (100 ns since 1601): where the scrubbed time stamps of a
    /// capture start, so a fixture does not tell when the machine booted, when it was captured, or
    /// (from PDH's local time stamps) its time zone.
    pub const NEUTRAL_FILETIME: u64 = 132_223_104_000_000_000;
    /// The highest processor clock of a scrubbed `PROCESSOR_POWER_INFORMATION`, in MHz.
    pub const NEUTRAL_MHZ: u32 = 4000;
    /// The scrubbed strings of a storage descriptor, fitted to the length of the captured ones.
    pub const NEUTRAL_PRODUCT: &str = "NVMe SSD Model 0000";
    pub const NEUTRAL_VENDOR: &str = "Vendor0";
    pub const NEUTRAL_REVISION: &str = "FW000000";

    /// `template` made exactly `n` bytes long: cut, or filled up with '0'.
    fn fitted(template: &str, n: usize) -> Vec<u8> {
        template.bytes().chain(std::iter::repeat(b'0')).take(n).collect()
    }

    /// 2000-01-01 as a FILETIME. A time field below it is not a date (the idle process's threads
    /// have create times a few seconds after 1601) and tells nothing, so it is left as it is.
    pub const FIRST_DATE: u64 = 125_911_584_000_000_000;

    /// Shifts the u64 time stamps at `offsets` of `b` that are dates (from [`FIRST_DATE`]) by one
    /// constant so the earliest is [`NEUTRAL_FILETIME`]; the differences between them stay.
    fn shift_times(b: &mut [u8], offsets: &[usize]) {
        let read = |b: &[u8], o: usize| u64::from_le_bytes(b[o..o + 8].try_into().unwrap());
        let Some(min) = offsets.iter().map(|&o| read(b, o)).filter(|t| *t >= FIRST_DATE).min() else { return };
        for &o in offsets {
            let t = read(b, o);
            if t >= FIRST_DATE {
                b[o..o + 8].copy_from_slice(&(t - min + NEUTRAL_FILETIME).to_le_bytes());
            }
        }
    }

    /// A `STORAGE_DEVICE_DESCRIPTOR` reply: the vendor, product and revision strings replaced by
    /// neutral ones of the same length, the serial number by '0's (blanks kept), the raw device
    /// properties zeroed.
    pub fn scrub_storage_descriptor(b: &mut [u8]) {
        let string_at = |b: &[u8], field: usize| {
            let at = super::u32_at(b, field).unwrap_or(0) as usize;
            let len = b.get(at..).map_or(0, |t| t.iter().position(|c| *c == 0).unwrap_or(t.len()));
            (at > 0).then_some((at, len))
        };
        for (field, template) in [(12, NEUTRAL_VENDOR), (16, NEUTRAL_PRODUCT), (20, NEUTRAL_REVISION)] {
            if let Some((at, len)) = string_at(b, field) {
                b[at..at + len].copy_from_slice(&fitted(template, len));
            }
        }
        if let Some((at, len)) = string_at(b, 24) {
            for c in &mut b[at..at + len] {
                if *c != b' ' {
                    *c = b'0';
                }
            }
        }
        let raw_len = super::u32_at(b, 32).unwrap_or(0) as usize;
        let end = (36 + raw_len).min(b.len());
        if end > 36 {
            b[36..end].fill(0);
        }
    }

    /// `PROCESSOR_POWER_INFORMATION` entries: MaxMhz, CurrentMhz and MhzLimit scaled so the
    /// highest MaxMhz is [`NEUTRAL_MHZ`] (the ratios between them stay): the exact clock names the
    /// processor model.
    pub fn scrub_processor_power(b: &mut [u8]) {
        let entries = b.len() / super::PROCESSOR_POWER;
        let max = (0..entries).filter_map(|e| super::u32_at(b, e * super::PROCESSOR_POWER + 4)).max().unwrap_or(0);
        if max == 0 {
            return;
        }
        for e in 0..entries {
            for f in [4, 8, 12] {
                let o = e * super::PROCESSOR_POWER + f;
                let v = super::u32_at(b, o).unwrap() as u64 * NEUTRAL_MHZ as u64 / max as u64;
                b[o..o + 4].copy_from_slice(&(v as u32).to_le_bytes());
            }
        }
    }

    /// The memory clocks and bandwidths of a `D3DKMT_ADAPTER_PERFDATA` (bytes 8-48) zeroed: they
    /// name the GPU model. The temperature, which the reader uses, stays.
    pub fn scrub_adapter_perfdata(b: &mut [u8]) {
        b[8..48].fill(0);
    }

    /// The `QueryTime` (system time) of a `DISK_PERFORMANCE` set to [`NEUTRAL_FILETIME`].
    pub fn scrub_disk_performance(b: &mut [u8]) {
        b[56..64].copy_from_slice(&NEUTRAL_FILETIME.to_le_bytes());
    }

    /// Offset of `TimeStamp` (a FILETIME in local time, 4-byte aligned) in a `PDH_RAW_COUNTER_ITEM_W`.
    pub const PDH_RAW_ITEM_TIME: usize = 12;

    /// The local-time `TimeStamp`s of a PDH raw counter array shifted to start at
    /// [`NEUTRAL_FILETIME`].
    pub fn scrub_pdh_raw_times(b: &mut [u8], count: usize) {
        let offsets: Vec<usize> = (0..count.min(b.len() / super::PDH_RAW_ITEM)).map(|i| i * super::PDH_RAW_ITEM + PDH_RAW_ITEM_TIME).collect();
        shift_times(b, &offsets);
    }

    /// Offset of `CreateTime` in a `SYSTEM_THREAD_INFORMATION`.
    pub const THREAD_CREATE_TIME: usize = 16;
    /// Offset of `StartAddress` in a `SYSTEM_THREAD_INFORMATION`.
    pub const THREAD_START_ADDRESS: usize = 32;
    /// Offset of the image name's `MaximumLength` (u16) in a `SYSTEM_PROCESS_INFORMATION`.
    pub const IMAGE_NAME_MAXIMUM_LENGTH: usize = 58;

    /// The offsets of the records of a `SystemProcessInformation` buffer and their thread counts.
    pub fn process_records(b: &[u8]) -> Vec<(usize, usize)> {
        use crate::process::windecode::{NEXT_ENTRY_OFFSET, NUMBER_OF_THREADS, RECORD};
        let mut out = Vec::new();
        let mut at = 0;
        while at + RECORD <= b.len() {
            out.push((at, super::u32_at(b, at + NUMBER_OF_THREADS).unwrap() as usize));
            match super::u32_at(b, at + NEXT_ENTRY_OFFSET).unwrap() {
                0 => break,
                next => at += next as usize,
            }
        }
        out
    }

    /// A `SystemProcessInformation` buffer: every process's and thread's `CreateTime` shifted so
    /// the earliest is [`NEUTRAL_FILETIME`] (they tell when the machine booted), every thread's
    /// start address zeroed, and each image name's `MaximumLength` set to its `Length` + 2 (the
    /// captured one tells the length of a name that was replaced).
    pub fn scrub_processes(b: &mut [u8]) {
        use crate::process::windecode::{CREATE_TIME, IMAGE_NAME_BUFFER, IMAGE_NAME_LENGTH, RECORD, THREAD};
        let records = process_records(b);
        let mut times = Vec::new();
        for &(at, threads) in &records {
            times.push(at + CREATE_TIME);
            for t in 0..threads {
                let o = at + RECORD + t * THREAD;
                if o + THREAD > b.len() {
                    break;
                }
                times.push(o + THREAD_CREATE_TIME);
                b[o + THREAD_START_ADDRESS..o + THREAD_START_ADDRESS + 8].fill(0);
            }
            if super::u64_at(b, at + IMAGE_NAME_BUFFER) != Some(0) {
                let len = super::u16_at(b, at + IMAGE_NAME_LENGTH).unwrap();
                b[at + IMAGE_NAME_MAXIMUM_LENGTH..at + IMAGE_NAME_MAXIMUM_LENGTH + 2].copy_from_slice(&(len + 2).to_le_bytes());
            }
        }
        shift_times(b, &times);
    }

    /// The address a scrubbed buffer with pointers is said to have been filled at, in place of the
    /// captured one (a heap address, which ASLR picks anew each run).
    pub const NEUTRAL_BASE: usize = 0x1_0000_0000;
    /// The text of a scrubbed command line.
    pub const NEUTRAL_COMMAND_LINE: &str = r#""C:\Program Files\App\app.exe" --option value"#;
    /// The base clock (`~MHz`) of a scrubbed registry capture: the captured one names the
    /// processor model.
    pub const NEUTRAL_BASE_MHZ: u32 = 3000;
    /// Display drivers that are part of Windows: their names stay in a captured display class,
    /// every other one becomes `Display adapter N`.
    pub const WINDOWS_DISPLAY_DRIVERS: &[&str] = &["Microsoft Basic Display Adapter", "Microsoft Basic Render Driver", "Microsoft Remote Display Adapter"];
    /// The value names the registry readers ask for.
    pub const REGISTRY_VALUE_NAMES: &[&str] = &["~MHz", "DriverDesc", "HardwareInformation.qwMemorySize", "HardwareInformation.MemorySize"];

    /// A `ProcessCommandLineInformation` reply filled at `base`: the `UNICODE_STRING` as captured,
    /// its text replaced by [`NEUTRAL_COMMAND_LINE`] and the pointer rewritten for [`NEUTRAL_BASE`];
    /// the bytes after the text (what the 32 KiB buffer held besides) left out. Panics unless the
    /// text follows the structure, as Windows writes it.
    pub fn scrub_command_line(b: &[u8], base: usize) -> Vec<u8> {
        let ptr = super::u64_at(b, 8).unwrap() as usize;
        assert_eq!(ptr - base, crate::process::windecode::UNICODE_STRING, "the text does not follow the structure");
        let text: Vec<u8> = NEUTRAL_COMMAND_LINE.encode_utf16().chain([0]).flat_map(|u| u.to_le_bytes()).collect();
        let mut out = b[..crate::process::windecode::UNICODE_STRING].to_vec();
        out[0..2].copy_from_slice(&((text.len() - 2) as u16).to_le_bytes());
        out[2..4].copy_from_slice(&(text.len() as u16).to_le_bytes());
        out[8..16].copy_from_slice(&((NEUTRAL_BASE + crate::process::windecode::UNICODE_STRING) as u64).to_le_bytes());
        out.extend(text);
        out
    }

    /// `GetProcessTimes`' reply: the creation time set to [`NEUTRAL_FILETIME`] (it tells when the
    /// process started), the exit time to 0 (a running process has none); the kernel and user
    /// times (durations) stay.
    pub fn scrub_process_times(b: &mut [u8]) {
        b[0..8].copy_from_slice(&NEUTRAL_FILETIME.to_le_bytes());
        b[8..16].fill(0);
    }

    /// One captured registry value: (subkey, value name, type, data).
    pub type RegRecord = (String, String, u32, Vec<u8>);

    /// Registry values as one buffer: per value the subkey and the value name (each a u16 count
    /// of UTF-16 units, then the units), the type (u32) and the data (a u32 length, then the bytes).
    pub fn encode_registry(records: &[RegRecord]) -> Vec<u8> {
        let mut out = Vec::new();
        for (subkey, name, ty, data) in records {
            for s in [subkey, name] {
                out.extend((s.encode_utf16().count() as u16).to_le_bytes());
                out.extend(s.encode_utf16().flat_map(|u| u.to_le_bytes()));
            }
            out.extend(ty.to_le_bytes());
            out.extend((data.len() as u32).to_le_bytes());
            out.extend(data);
        }
        out
    }

    /// The records of [`encode_registry`]'s buffer.
    pub fn decode_registry(mut b: &[u8]) -> Vec<RegRecord> {
        let mut out = Vec::new();
        let text = |b: &mut &[u8]| {
            let n = super::u16_at(b, 0).unwrap() as usize;
            let s = super::utf16(&b[2..2 + n * 2]).unwrap();
            *b = &b[2 + n * 2..];
            s
        };
        while !b.is_empty() {
            let (subkey, name) = (text(&mut b), text(&mut b));
            let (ty, len) = (super::u32_at(b, 0).unwrap(), super::u32_at(b, 4).unwrap() as usize);
            out.push((subkey, name, ty, b[8..8 + len].to_vec()));
            b = &b[8 + len..];
        }
        out
    }

    /// The display class's keys of [`decode_registry`]'s records, as `display_class_keys` reads them.
    pub fn display_class(records: &[RegRecord]) -> Vec<super::DisplayClassKey> {
        let mut keys: Vec<super::DisplayClassKey> = Vec::new();
        for (subkey, name, ty, data) in records {
            if keys.last().is_none_or(|k| k.subkey != *subkey) {
                keys.push(super::DisplayClassKey { subkey: subkey.clone(), ..Default::default() });
            }
            let k = keys.last_mut().unwrap();
            let raw = Some((*ty, data.clone()));
            match name.as_str() {
                "DriverDesc" => k.driver_desc = raw,
                "HardwareInformation.qwMemorySize" => k.qw_memory_size = raw,
                "HardwareInformation.MemorySize" => k.memory_size = raw,
                _ => {}
            }
        }
        keys
    }

    /// A display memory size of a scrubbed registry capture, for a 64-bit size above 4 GiB (the
    /// captured one narrows down the GPU model; the 32-bit one is capped below 4 GiB and stays).
    pub const NEUTRAL_VRAM: u64 = 8 << 30;

    /// Captured registry values: a subkey that only repeats a Windows driver already kept (the
    /// number of remote display adapters tells how the machine was used) is left out; a
    /// `DriverDesc` that is not one of [`WINDOWS_DISPLAY_DRIVERS`] becomes `Display adapter N` (N
    /// counting the replaced ones), a `~MHz` becomes [`NEUTRAL_BASE_MHZ`], a `qwMemorySize` above
    /// 4 GiB becomes [`NEUTRAL_VRAM`]; other sizes stay. Strings stay `REG_SZ` with their NUL.
    pub fn scrub_registry(records: &mut Vec<RegRecord>) {
        let desc = |r: &RegRecord| (r.1 == "DriverDesc").then(|| super::reg_string(&(r.2, r.3.clone()))).flatten();
        let mut seen: Vec<String> = Vec::new();
        let mut repeated: Vec<String> = Vec::new();
        for r in records.iter() {
            if let Some(d) = desc(r).filter(|d| WINDOWS_DISPLAY_DRIVERS.contains(&d.as_str())) {
                let alone = records.iter().filter(|o| o.0 == r.0).count() == 1;
                if seen.contains(&d) && alone {
                    repeated.push(r.0.clone());
                }
                seen.push(d);
            }
        }
        records.retain(|r| !repeated.contains(&r.0));
        let mut n = 0;
        for (_, name, ty, data) in records.iter_mut() {
            match name.as_str() {
                "DriverDesc" => {
                    let kept = super::reg_string(&(*ty, data.clone())).is_some_and(|s| WINDOWS_DISPLAY_DRIVERS.contains(&s.as_str()));
                    if !kept {
                        *data = format!("Display adapter {n}").encode_utf16().chain([0]).flat_map(|u| u.to_le_bytes()).collect();
                        *ty = super::REG_SZ;
                        n += 1;
                    }
                }
                "HardwareInformation.qwMemorySize" if super::reg_size(&(*ty, data.clone())).is_some_and(|v| v > 1 << 32) => {
                    *data = NEUTRAL_VRAM.to_le_bytes().to_vec();
                    *ty = super::REG_QWORD;
                }
                "~MHz" => {
                    *data = NEUTRAL_BASE_MHZ.to_le_bytes().to_vec();
                    *ty = super::REG_DWORD;
                }
                _ => {}
            }
        }
    }

    /// The size of a scrubbed volume: 1 TiB. The captured one is the size of the machine's disk.
    pub const NEUTRAL_VOLUME: u64 = 1 << 40;

    /// `GetDiskFreeSpaceExW`'s two answers (free to the caller, size): the size set to
    /// [`NEUTRAL_VOLUME`], the free space to the same share of it in whole GiB (at least 1 GiB
    /// free and 1 GiB used), so neither tells the machine's exact disk or how full it is to the
    /// byte.
    pub fn scrub_volume_space(b: &mut [u8]) {
        let (free, total) = (super::u64_at(b, 0).unwrap(), super::u64_at(b, 8).unwrap());
        let gib = 1u64 << 30;
        let share = if total == 0 { 0.5 } else { free.min(total) as f64 / total as f64 };
        let free = ((share * (NEUTRAL_VOLUME / gib) as f64).round() as u64).clamp(1, NEUTRAL_VOLUME / gib - 1) * gib;
        b[0..8].copy_from_slice(&free.to_le_bytes());
        b[8..16].copy_from_slice(&NEUTRAL_VOLUME.to_le_bytes());
    }

    /// The fixture `name` (a file in `tests/fixtures/windows`), read when the test runs.
    pub fn load(name: &str) -> Vec<u8> {
        let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/windows").join(name);
        std::fs::read(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))
    }
}

#[cfg(test)]
mod props;

#[cfg(test)]
mod tests;
