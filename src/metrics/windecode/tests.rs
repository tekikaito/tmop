//! The Windows decoders on buffers captured from a real machine (`tests/fixtures/windows`, see the
//! README there: Windows 11, 16 logical processors, one discrete and one integrated GPU plus a
//! virtual adapter, one NVMe disk, no battery) and on hand-written ones for hardware that machine
//! lacks.

use super::*;
use crate::metrics::clock::perf_mhz;
use fixture::{load, read};

/// A captured PDH formatted array, decoded.
fn fmt(name: &str) -> Vec<(String, f64)> {
    let file = load(name);
    let (base, count, b) = read(&file);
    decode_fmt_array(b, base, count)
}

/// A captured buffer without base or count.
fn bytes_of(name: &str) -> Vec<u8> {
    read(&load(name)).2.to_vec()
}

/// A PDH formatted array as PDH lays it out: the items, then their names, with the pointers for
/// a buffer at `base`. `status` 0 is valid data. For hand-written fixtures.
pub(crate) fn encode_fmt_array(base: usize, items: &[(&str, u32, f64)]) -> Vec<u8> {
    let mut b = vec![0u8; items.len() * PDH_FMT_ITEM];
    for (i, (name, status, v)) in items.iter().enumerate() {
        let at = i * PDH_FMT_ITEM;
        let ptr = (base + b.len()) as u64;
        b[at..at + 8].copy_from_slice(&ptr.to_le_bytes());
        b[at + PDH_FMT_ITEM_STATUS..at + PDH_FMT_ITEM_STATUS + 4].copy_from_slice(&status.to_le_bytes());
        b[at + PDH_FMT_ITEM_VALUE..at + PDH_FMT_ITEM_VALUE + 8].copy_from_slice(&v.to_le_bytes());
        b.extend(name.encode_utf16().chain([0]).flat_map(|u| u.to_le_bytes()));
    }
    b
}

#[test]
fn gpu_engine_counters_captured_on_a_two_gpu_machine() {
    let items = fmt("pdh_gpu_engine.bin");
    assert_eq!(items.len(), 43);
    // Every instance name is one the GPU reader understands, for each of the three adapters PDH
    // lists (the discrete GPU, the integrated one and a virtual adapter without a display).
    assert!(items.iter().all(|(n, _)| parse_gpu_instance(n).is_some()), "{items:?}");
    let (gpu, per_pid) = aggregate_gpu(&items);
    let util = gpu.utilization_pct.unwrap();
    // The busiest engine of the busiest adapter, summed over its processes: the discrete GPU's 3D.
    assert!((util - 4.0177007).abs() < 1e-4, "{util}");
    assert!(gpu.engines.iter().any(|e| e.0 == "VideoDecode") && gpu.engines.iter().any(|e| e.0 == "OFA_0"), "{:?}", gpu.engines);
    assert!((per_pid[&11784] - 3.8956243).abs() < 1e-4);
    assert!(per_pid.values().all(|v| (0.0..=100.0).contains(v)));
}

#[test]
fn gpu_memory_counters_captured() {
    let dedicated = fmt("pdh_gpu_adapter_dedicated.bin");
    assert_eq!(dedicated.iter().map(|d| d.1).collect::<Vec<_>>(), [1575555072.0, 0.0, 4739072.0]);
    assert_eq!(fmt("pdh_gpu_adapter_shared.bin").len(), 3);
    let process = fmt("pdh_gpu_process_dedicated.bin");
    assert_eq!(process.len(), 49);
    // The capture has a duplicate instance name, as PDH gives them: one process with two entries
    // on one adapter.
    let dup = "pid_15736_luid_0x00000000_0x000165E8_phys_0";
    assert_eq!(process.iter().filter(|p| p.0 == dup).count(), 2);
}

#[test]
fn processor_information_captured_gives_each_cores_clock() {
    let items = fmt("pdh_processor_performance.bin");
    assert_eq!(items.len(), 18);
    let cores = per_core_perf_mhz(&items, fixture::NEUTRAL_MHZ, 16).unwrap();
    assert_eq!(cores.len(), 16);
    assert_eq!((cores[0], cores[12]), (4448, 2222));
}

#[test]
fn physical_disk_counters_captured() {
    let idle = fmt("pdh_disk_idle.bin");
    let read_rate = fmt("pdh_disk_read.bin");
    assert_eq!(idle.iter().map(|i| i.0.as_str()).collect::<Vec<_>>(), ["0 C:", "_Total"]);
    let disks = crate::metrics::common::pdh_disks(&idle, &read_rate, &[]);
    assert_eq!(disks.len(), 1);
    assert_eq!((disks[0].0, disks[0].1.as_str()), (0, "C:"));
    assert!((disks[0].2 - 1.359_071_8).abs() < 1e-4 && (disks[0].3.unwrap() - 4091.898).abs() < 1e-2);
    // No write counter given: no write rate, not 0 (rule 55).
    assert_eq!(disks[0].4, None);
}

#[test]
fn energy_meter_raw_counters_captured() {
    let file = load("pdh_energy_meter_raw.bin");
    let (base, count, b) = read(&file);
    let energy = decode_raw_array(b, base, count);
    assert_eq!(energy.len(), 10);
    assert!(energy.contains(&("RAPL_Package0_PKG".to_string(), 914560393850000)));
}

#[test]
fn processor_times_captured() {
    let cores = decode_processor_performance(&bytes_of("processor_performance.bin"));
    assert_eq!(cores.len(), 16);
    assert!(cores.iter().all(|c| c.kernel >= c.idle && c.user > 0), "{cores:?}");
    assert_eq!(cores[0], Ticks { idle: 709347812500, kernel: 758328125000, user: 62692187500 });
    assert_eq!(decode_processor_power(&bytes_of("processor_power.bin")), Some((fixture::NEUTRAL_MHZ, fixture::NEUTRAL_MHZ)));
}

#[test]
fn memory_status_captured() {
    let m = decode_memory(&bytes_of("memory_status.bin"), Some(&bytes_of("performance_information.bin"))).unwrap();
    assert_eq!((m.total, m.available, m.commit_limit, m.commit_used), (33346146304, 17666392064, 42472951808, 25256476672));
    assert_eq!((m.swap_total, m.cached), (9126805504, Some(16591126528)));
    assert!((m.used_pct.unwrap() - 47.021187).abs() < 1e-4);
    // Without GetPerformanceInfo's answer there is no cache figure; a short status is no reading.
    assert_eq!(decode_memory(&bytes_of("memory_status.bin"), None).unwrap().cached, None);
    // #306: an answer of GetPerformanceInfo cut short is no cache reading either; the memory
    // figures stay readings.
    let short = decode_memory(&bytes_of("memory_status.bin"), Some(&bytes_of("performance_information.bin")[..PERFORMANCE_INFORMATION - 1])).unwrap();
    assert_eq!((short.cached, short.total, short.available), (None, 33346146304, 17666392064));
    assert!(short.used_pct.is_some());
    assert_eq!(decode_memory(&bytes_of("memory_status.bin")[..63], None), None);
}

#[test]
fn disk_replies_captured() {
    let d = decode_disk_performance(&bytes_of("disk_performance.bin")).unwrap();
    assert_eq!(d, DiskCounters { read: 934441386496, written: 1165719902208, idle: 785200676997, query: fixture::NEUTRAL_FILETIME as i64 });
    assert_eq!(decode_storage_descriptor(&bytes_of("storage_device_descriptor.bin")), (fixture::NEUTRAL_PRODUCT.to_string(), fixture::NEUTRAL_REVISION.to_string()));
    assert_eq!(decode_volume_extents(&bytes_of("volume_disk_extents.bin")), [0]);
}

#[test]
fn interface_table_captured() {
    // Five rows kept of the machine's table: one wired adapter up at 1 Gb/s, four others
    // (filters, a loopback, adapters that are down) that are not counted.
    let b = bytes_of("if_table.bin");
    assert_eq!(u32_at(&b, 0), Some(5));
    let (ifs, link) = decode_if_table(&b);
    assert_eq!(ifs, [(1689399616077824, 16030092346, 1295916526)]);
    assert_eq!(link, 1_000_000_000);
}

/// Accelerated networking on Azure, as the nightly comparison found it (#246): the traffic of the
/// Hyper-V adapter runs through a second one with the same address and is in the counters of both.
#[test]
fn an_adapter_below_the_hyper_v_one_is_not_counted_again() {
    let row = |luid: u64, description: &str, address: [u8; 6], received: u64, status: u32| {
        let mut r = vec![0u8; IF_ROW];
        r[IF_ROW_LUID..][..8].copy_from_slice(&luid.to_le_bytes());
        let name: Vec<u8> = description.encode_utf16().flat_map(u16::to_le_bytes).collect();
        r[IF_ROW_DESCRIPTION..][..name.len()].copy_from_slice(&name);
        r[IF_ROW_ADDRESS_LENGTH..][..4].copy_from_slice(&6u32.to_le_bytes());
        r[IF_ROW_PERMANENT_ADDRESS..][..6].copy_from_slice(&address);
        r[IF_ROW_TYPE..][..4].copy_from_slice(&6u32.to_le_bytes());
        r[IF_ROW_FLAGS] = 1;
        r[IF_ROW_OPER_STATUS..][..4].copy_from_slice(&status.to_le_bytes());
        r[IF_ROW_RECEIVE_LINK_SPEED..][..8].copy_from_slice(&1000u64.to_le_bytes());
        r[IF_ROW_IN_OCTETS..][..8].copy_from_slice(&received.to_le_bytes());
        r
    };
    let table = |rows: &[Vec<u8>]| [&(rows.len() as u32).to_le_bytes()[..], &[0; 4], &rows.concat()].concat();
    let (a, b) = ([2, 0, 0, 0, 0, 1], [2, 0, 0, 0, 0, 2]);
    let below = row(1, "Microsoft Azure Network Adapter", a, 451, 1);
    let hyper_v = row(2, "Microsoft Hyper-V Network Adapter #3", a, 440, 1);
    // In either order.
    assert_eq!(decode_if_table(&table(&[below.clone(), hyper_v.clone()])), (vec![(2, 440, 0)], 1000));
    assert_eq!(decode_if_table(&table(&[hyper_v.clone(), below.clone()])), (vec![(2, 440, 0)], 1000));
    // Another address, two Hyper-V adapters, two others with one address, no address: all counted.
    for other in [row(3, "Microsoft Azure Network Adapter", b, 7, 1), row(3, "Microsoft Hyper-V Network Adapter #4", a, 7, 1)] {
        assert_eq!(decode_if_table(&table(&[hyper_v.clone(), other])).0, [(2, 440, 0), (3, 7, 0)]);
    }
    assert_eq!(decode_if_table(&table(&[below.clone(), row(3, "Wired", a, 7, 1)])).0, [(1, 451, 0), (3, 7, 0)]);
    assert_eq!(decode_if_table(&table(&[row(1, "Microsoft Hyper-V Network Adapter", [0; 6], 5, 1), row(3, "Wired", [0; 6], 7, 1)])).0, [(1, 5, 0), (3, 7, 0)]);
    // The Hyper-V adapter is down: the other one is counted.
    assert_eq!(decode_if_table(&table(&[below, row(2, "Microsoft Hyper-V Network Adapter", a, 440, 2)])).0, [(1, 451, 0)]);
}

#[test]
fn adapter_perfdata_captured() {
    let temps: Vec<Option<f32>> = (0..3).map(|i| decode_adapter_perfdata(&bytes_of(&format!("adapter_perfdata_{i}.bin")))).collect();
    assert_eq!(temps, [Some(37.4), Some(42.0), Some(37.4)]);
}

// --- Hand-written, from Microsoft's documentation, for hardware the capturing machine lacks ---

/// An Intel iGPU's engines, as Task Manager names them on Intel drivers (hand-written: the
/// capturing machine has none). The engine types differ from NVIDIA's and AMD's; the reader
/// folds them the same way.
#[test]
fn intel_gpu_engines_hand_written() {
    let base = 0x1000;
    let b = encode_fmt_array(
        base,
        &[
            ("pid_1200_luid_0x00000000_0x0000EA51_phys_0_eng_0_engtype_3D", 0, 12.5),
            ("pid_1200_luid_0x00000000_0x0000EA51_phys_0_eng_1_engtype_VideoProcessing", 0, 30.0),
            ("pid_1300_luid_0x00000000_0x0000EA51_phys_0_eng_2_engtype_VideoDecode", 0, 20.0),
            ("pid_1300_luid_0x00000000_0x0000EA51_phys_0_eng_3_engtype_GSC", 0, 0.0),
            ("pid_1300_luid_0x00000000_0x0000EA51_phys_0_eng_4_engtype_Compute", 0, 5.0),
            // Marked not valid by PDH (PDH_CSTATUS_INVALID_DATA): left out.
            ("pid_1400_luid_0x00000000_0x0000EA51_phys_0_eng_0_engtype_3D", 0xC000_0BC6, 99.0),
        ],
    );
    let items = decode_fmt_array(&b, base, 6);
    assert_eq!(items.len(), 5);
    let (gpu, per_pid) = aggregate_gpu(&items);
    assert_eq!(gpu.utilization_pct, Some(30.0));
    assert_eq!(gpu.engines.len(), 5);
    assert_eq!((per_pid[&1200], per_pid[&1300]), (30.0, 20.0));
}

/// A machine with more than 64 logical processors has processor groups: `Processor Information`
/// names instances "group,index", and the per-core clock counts group 0 only, as the per-core
/// times (`SystemProcessorPerformanceInformation` answers for the caller's group). Hand-written.
#[test]
fn processor_groups_hand_written() {
    let mut items: Vec<(String, u32, f64)> = Vec::new();
    for g in 0..2 {
        for i in 0..64 {
            items.push((format!("{g},{i}"), 0, if g == 0 { 100.0 } else { 50.0 }));
        }
        items.push((format!("{g},_Total"), 0, 75.0));
    }
    items.push(("_Total".into(), 0, 75.0));
    let refs: Vec<(&str, u32, f64)> = items.iter().map(|(n, s, v)| (n.as_str(), *s, *v)).collect();
    let decoded = decode_fmt_array(&encode_fmt_array(0x10_0000, &refs), 0x10_0000, refs.len());
    assert_eq!(decoded.len(), 131);
    assert_eq!(per_core_perf_mhz(&decoded, 2000, 64), Some(vec![2000; 64]));
    // The machine's 128 processors are more than group 0 has: no per-core clock, not a wrong one.
    assert_eq!(per_core_perf_mhz(&decoded, 2000, 128), None);
    // 64 processors' times of group 0 in a buffer of 64 entries.
    assert_eq!(decode_processor_performance(&vec![0u8; 64 * PROCESSOR_PERFORMANCE]).len(), 64);
}

/// ACPI thermal zones as `Thermal Zone Information(*)\Temperature` reports them (Kelvin), with a
/// zone whose sensor is not implemented reading 0 (hand-written: the capturing machine has no
/// zones; the names are those of Microsoft's thermal zone documentation).
#[test]
fn thermal_zones_hand_written() {
    let b = encode_fmt_array(0x2000, &[(r"\_TZ.TZ00", 0, 300.15), (r"\_TZ.TZ01", 0, 0.0), (r"\_TZ.THRM", 0, 345.15)]);
    let zones = thermal_zones(decode_fmt_array(&b, 0x2000, 3));
    assert_eq!(zones, [(r"\_TZ.TZ00".to_string(), 27.0), (r"\_TZ.THRM".to_string(), 72.0)]);
}

/// `D3DKMT_ADAPTER_PERFDATA` of a driver that reports no temperature (older WDDM): 0 is no
/// reading. Hand-written.
#[test]
fn adapter_perfdata_without_a_temperature() {
    assert_eq!(decode_adapter_perfdata(&[0u8; ADAPTER_PERFDATA]), None);
    let mut b = [0u8; ADAPTER_PERFDATA];
    b[ADAPTER_PERFDATA_TEMPERATURE..ADAPTER_PERFDATA_TEMPERATURE + 4].copy_from_slice(&655u32.to_le_bytes());
    assert_eq!(decode_adapter_perfdata(&b), Some(65.5));
    assert_eq!(decode_adapter_perfdata(&b[..ADAPTER_PERFDATA - 1]), None);
}

/// A SATA disk's descriptor: vendor "ATA", product with its vendor's name (hand-written, from the
/// `STORAGE_DEVICE_DESCRIPTOR` documentation; SATA drives behind the inbox driver report so).
#[test]
fn sata_storage_descriptor_hand_written() {
    let mut b = vec![0u8; 40];
    b[0..4].copy_from_slice(&1u32.to_le_bytes());
    let put = |at: usize, s: &str, b: &mut Vec<u8>| {
        let o = b.len() as u32;
        b[at..at + 4].copy_from_slice(&o.to_le_bytes());
        b.extend(s.bytes().chain([0]));
    };
    put(12, "ATA     ", &mut b);
    put(16, "Samsung SSD 870 EVO 1TB ", &mut b);
    put(20, "SVT02B6Q", &mut b);
    assert_eq!(decode_storage_descriptor(&b), ("Samsung SSD 870 EVO 1TB".to_string(), "SVT02B6Q".to_string()));
    // An offset past the bytes returned: no string, not a panic.
    b[16..20].copy_from_slice(&5000u32.to_le_bytes());
    assert_eq!(decode_storage_descriptor(&b).0, "");
}

/// The offsets the decoders read are those of the SDK's structures as the `windows` crate lays
/// them out (on every Windows target TMOP builds for).
#[cfg(windows)]
#[test]
fn the_offsets_are_the_sdks() {
    use std::mem::{offset_of, size_of};
    use windows::Wdk::Graphics::Direct3D::D3DKMT_ADAPTER_PERFDATA as PERF;
    use windows::Win32::NetworkManagement::IpHelper::{MIB_IF_ROW2 as ROW, MIB_IF_TABLE2 as TABLE};
    use windows::Win32::System::Ioctl::{DISK_EXTENT, DISK_PERFORMANCE as DP, STORAGE_DEVICE_DESCRIPTOR as SDD, VOLUME_DISK_EXTENTS as VDE};
    use windows::Win32::System::Performance::{PDH_FMT_COUNTERVALUE as FV, PDH_FMT_COUNTERVALUE_ITEM_W as FI, PDH_RAW_COUNTER as RV, PDH_RAW_COUNTER_ITEM_W as RI};
    use windows::Win32::System::Power::PROCESSOR_POWER_INFORMATION as PPI;
    use windows::Win32::System::ProcessStatus::PERFORMANCE_INFORMATION as PI;
    use windows::Win32::System::SystemInformation::MEMORYSTATUSEX as MS;
    assert_eq!((size_of::<FI>(), offset_of!(FI, FmtValue) + offset_of!(FV, CStatus), offset_of!(FI, FmtValue) + offset_of!(FV, Anonymous)), (PDH_FMT_ITEM, PDH_FMT_ITEM_STATUS, PDH_FMT_ITEM_VALUE));
    assert_eq!((size_of::<RI>(), offset_of!(RI, RawValue) + offset_of!(RV, CStatus), offset_of!(RI, RawValue) + offset_of!(RV, FirstValue)), (PDH_RAW_ITEM, PDH_RAW_ITEM_STATUS, PDH_RAW_ITEM_FIRST));
    assert_eq!((size_of::<PPI>(), offset_of!(PPI, MaxMhz), offset_of!(PPI, MhzLimit)), (PROCESSOR_POWER, 4, 12));
    assert_eq!((size_of::<MS>(), offset_of!(MS, ullTotalPhys), offset_of!(MS, ullAvailPhys), offset_of!(MS, ullTotalPageFile), offset_of!(MS, ullAvailPageFile)), (MEMORY_STATUS, 8, 16, 24, 32));
    assert_eq!((size_of::<PI>(), offset_of!(PI, SystemCache), offset_of!(PI, PageSize)), (PERFORMANCE_INFORMATION, 48, 80));
    assert_eq!((size_of::<DP>(), offset_of!(DP, BytesRead), offset_of!(DP, BytesWritten), offset_of!(DP, IdleTime), offset_of!(DP, QueryTime)), (DISK_PERFORMANCE, 0, 8, 32, 56));
    assert_eq!((offset_of!(VDE, Extents), size_of::<DISK_EXTENT>(), offset_of!(DISK_EXTENT, DiskNumber)), (VOLUME_EXTENTS_FIRST, DISK_EXTENT, 0));
    assert_eq!((offset_of!(SDD, VendorIdOffset), offset_of!(SDD, ProductIdOffset), offset_of!(SDD, ProductRevisionOffset), offset_of!(SDD, SerialNumberOffset), offset_of!(SDD, RawDeviceProperties)), (12, 16, 20, 24, 36));
    assert_eq!(size_of::<SDD>(), STORAGE_DEVICE_DESCRIPTOR);
    assert_eq!((offset_of!(TABLE, Table), size_of::<ROW>()), (IF_TABLE_FIRST, IF_ROW));
    assert_eq!(
        [offset_of!(ROW, InterfaceLuid), offset_of!(ROW, Type), offset_of!(ROW, InterfaceAndOperStatusFlags), offset_of!(ROW, OperStatus), offset_of!(ROW, TransmitLinkSpeed), offset_of!(ROW, ReceiveLinkSpeed), offset_of!(ROW, InOctets), offset_of!(ROW, OutOctets)],
        [IF_ROW_LUID, IF_ROW_TYPE, IF_ROW_FLAGS, IF_ROW_OPER_STATUS, IF_ROW_TRANSMIT_LINK_SPEED, IF_ROW_RECEIVE_LINK_SPEED, IF_ROW_IN_OCTETS, IF_ROW_OUT_OCTETS]
    );
    // The fields the capture scrubs.
    assert_eq!([offset_of!(ROW, InterfaceGuid), offset_of!(ROW, Alias), offset_of!(ROW, Description), offset_of!(ROW, PhysicalAddressLength), offset_of!(ROW, PhysicalAddress), offset_of!(ROW, PermanentPhysicalAddress), offset_of!(ROW, NetworkGuid)], [12, 28, IF_ROW_DESCRIPTION, IF_ROW_ADDRESS_LENGTH, 1060, IF_ROW_PERMANENT_ADDRESS, 1168]);
    assert_eq!((size_of::<PERF>(), offset_of!(PERF, Temperature)), (ADAPTER_PERFDATA, ADAPTER_PERFDATA_TEMPERATURE));
}

#[test]
fn gpu_instance_parsing_and_aggregation() {
    let n = "pid_1234_luid_0x00000000_0x0000D1B5_phys_0_eng_3_engtype_3D";
    assert_eq!(parse_gpu_instance(n), Some((1234, "0x00000000_0x0000D1B5".into(), "3D".into())));
    let items = vec![
        (n.to_string(), 30.0),
        ("pid_1_luid_0x00000000_0x0000D1B5_phys_0_eng_3_engtype_3D".into(), 25.0),
        ("pid_1_luid_0x00000000_0x0000D1B5_phys_0_eng_5_engtype_VideoDecode".into(), 40.0),
    ];
    let (g, per) = aggregate_gpu(&items);
    assert!((g.utilization_pct.unwrap() - 55.0).abs() < 0.01);
    assert_eq!(per[&1], 40.0);
    assert_eq!(per[&1234], 30.0);
}

#[test]
fn gpu_memory_instances_fold_by_lowercase_luid() {
    let adapter = [("luid_0x00000000_0x0000D1B5_phys_0".to_string(), 10.0), ("luid_0x00000000_0x0000D1B5_phys_1".to_string(), 5.0), ("pid_7_luid_0x00000000_0x0000D1B5_phys_0".to_string(), 99.0)];
    assert_eq!(adapter_memory(&adapter)["0x00000000_0x0000d1b5"], 15);
    let dedicated = [("pid_7_luid_0x00000000_0x0000D1B5_phys_0".to_string(), 3.0), ("luid_0x00000000_0x0000D1B5_phys_0".to_string(), 99.0), ("nonsense".to_string(), 1.0)];
    let shared = [("pid_7_luid_0x00000000_0x0000D1B5_phys_0".to_string(), 4.0), ("pid_8_luid_0x00000000_0x0000AAAA_phys_0".to_string(), 2.0)];
    let m = process_memory(&dedicated, &shared);
    assert_eq!(m[&(7, "0x00000000_0x0000d1b5".to_string())], (3, 4));
    assert_eq!(m[&(8, "0x00000000_0x0000aaaa".to_string())], (0, 2));
    assert_eq!(m.len(), 2);
}

#[test]
fn clock_from_processor_performance() {
    assert_eq!(perf_mhz(3000, 100.0), Some(3000));
    assert_eq!(perf_mhz(3000, 150.0), Some(4500));
    assert_eq!(perf_mhz(3000, 1e9), Some(30000));
    assert_eq!(perf_mhz(0, 150.0), None);
    assert_eq!(perf_mhz(3000, 0.0), None);
    assert_eq!(perf_mhz(3000, f64::NAN), None);
    let items = vec![
        ("_Total".to_string(), 120.0),
        ("0,_Total".into(), 120.0),
        ("0,1".into(), 110.0),
        ("0,0".into(), 130.0),
        ("1,0".into(), 90.0),
    ];
    assert_eq!(per_core_perf_mhz(&items, 2000, 2), Some(vec![2600, 2200]));
    assert_eq!(per_core_perf_mhz(&items, 2000, 3), None);
    assert_eq!(per_core_perf_mhz(&items, 2000, 0), None);
}

/// The smallest inputs the robustness properties (`windecode::props`) found; each was a panic in a
/// debug build or a value outside its range before the decoders were fixed.
#[test]
fn broken_values_are_no_reading() {
    // A thermal zone of 1e300 K was an infinite temperature.
    assert!(thermal_zones(vec![("z".into(), 1e300), ("n".into(), f64::NAN)]).is_empty());
    // A cache of more pages than fit in 64 bits overflowed; more available than total memory
    // underflowed the used share.
    let mut status = vec![0u8; MEMORY_STATUS];
    status[8..16].copy_from_slice(&100u64.to_le_bytes());
    status[16..24].copy_from_slice(&200u64.to_le_bytes());
    let mut perf = vec![0u8; PERFORMANCE_INFORMATION];
    perf[48..56].copy_from_slice(&u64::MAX.to_le_bytes());
    perf[80..88].copy_from_slice(&4096u64.to_le_bytes());
    let m = decode_memory(&status, Some(&perf)).unwrap();
    assert_eq!((m.used_pct, m.cached), (None, None));
    // An engine at -inf was a utilisation of -inf; one at 1e300 is capped at 100.
    let engine = |v| ("pid_0_luid_0x00000000_0x00000000_phys_0_eng_0_engtype_3D".to_string(), v);
    assert_eq!(aggregate_gpu(&[engine(f64::NEG_INFINITY)]).0.utilization_pct, None);
    assert_eq!(aggregate_gpu(&[engine(1e300), engine(78.0)]).0.utilization_pct, Some(100.0));
    // Two huge memory values of one process overflowed the sum; NaN is no size, not 0 bytes.
    let mem = |v| ("pid_1_luid_0x00000000_0x00000002_phys_0".to_string(), v);
    assert_eq!(process_memory(&[mem(1e300), mem(1e300)], &[]).values().next(), Some(&(u64::MAX, 0)));
    assert!(adapter_memory(&[("luid_0x00000000_0x00000002_phys_0".into(), f64::NAN)]).is_empty());
    // A NaN idle time was a NaN active time; a NaN or negative page file share is none.
    assert_eq!(pdh_disk_total(Some(f64::NAN), Some(0.0), Some(0.0)), None);
    assert_eq!(pagefile_used(Some(f64::NAN), 100), None);
    assert_eq!(pagefile_used(Some(-5.0), 100), None);
    assert_eq!(pagefile_used(Some(150.0), 100), Some(100));
}

/// Every captured buffer cut at every length (the larger ones at about a thousand places, plus the
/// lengths around each cut) and given to every decoder: none panics, a fixed structure cut short
/// is no reading, and a cut array gives a prefix of what the whole one gives (an item whose name
/// was cut off has the name "", its value unchanged), never an item that is not in the capture.
#[test]
fn every_capture_cut_short() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/windows");
    let mut files: Vec<_> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().path()).filter(|p| p.extension().is_some_and(|x| x == "bin")).collect();
    files.sort();
    assert_eq!(files.len(), 32, "a new capture: add it here and to tests/fixtures/README.md");
    for path in files {
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let file = std::fs::read(&path).unwrap();
        let (base, count, whole) = read(&file);
        let full_fmt = decode_fmt_array(whole, base, count);
        let full_raw = decode_raw_array(whole, base, count);
        let step = (whole.len() / 1000).max(1);
        for cut in (0..whole.len()).step_by(step).flat_map(|c| [c, c + 1, c + 7]).filter(|c| *c < whole.len()) {
            let b = &whole[..cut];
            if name.starts_with("pdh_") {
                let part = decode_fmt_array(b, base, count);
                assert!(part.len() <= full_fmt.len(), "{name} cut at {cut}");
                for (p, f) in part.iter().zip(&full_fmt) {
                    assert!(p.1.to_bits() == f.1.to_bits() && (p.0 == f.0 || p.0.is_empty()), "{name} cut at {cut}: {p:?} vs {f:?}");
                }
                let part = decode_raw_array(b, base, count);
                for (p, f) in part.iter().zip(&full_raw) {
                    assert!(p.1 == f.1 && (p.0 == f.0 || p.0.is_empty()), "{name} cut at {cut}");
                }
            }
            let _ = decode_processor_performance(b);
            let _ = decode_processor_power(b);
            let _ = decode_volume_extents(b);
            let _ = decode_storage_descriptor(b);
            let _ = decode_if_table(b);
            let _ = crate::process::windecode::decode_processes(b, base).count();
            let _ = (decode_system_times(b), decode_volume_space(b), decode_page_reads(b, count.min(cut)));
            let _ = (crate::process::windecode::decode_command_line(b, base), crate::process::windecode::decode_architecture(b), crate::process::windecode::decode_creation_time(b));
            // The fixed structures: whole or no reading.
            match name.as_str() {
                "system_times.bin" => assert_eq!(decode_system_times(b), None),
                "volume_space.bin" => assert_eq!(decode_volume_space(b), None),
                "process_times.bin" => assert_eq!(crate::process::windecode::decode_creation_time(b), None),
                "process_architecture.bin" => assert_eq!(crate::process::windecode::decode_architecture(b), ""),
                // The text whole or no reading, never a part of it.
                "process_command_line.bin" => {
                    let part = crate::process::windecode::decode_command_line(b, base);
                    assert!(part.is_none() || part == crate::process::windecode::decode_command_line(whole, base), "cut at {cut}: {part:?}");
                    assert_eq!(part.is_some(), cut >= crate::process::windecode::UNICODE_STRING + 2 * fixture::NEUTRAL_COMMAND_LINE.len(), "cut at {cut}");
                }
                "system_performance_information.bin" => {
                    let (reads, pages) = decode_page_reads(b, count);
                    assert!(reads.is_none() || cut >= 88, "cut at {cut}");
                    assert!(pages.is_none() || cut >= 84, "cut at {cut}");
                }
                // Each registry value's data cut short.
                n if n.starts_with("registry_") => {
                    for (_, _, ty, data) in fixture::decode_registry(whole) {
                        let short = (ty, data[..cut.min(data.len())].to_vec());
                        let (_, _, _) = (reg_string(&short), reg_size(&short), reg_mhz(&short));
                        if cut < data.len() && ty == REG_QWORD {
                            assert_eq!(reg_size(&short), None);
                        }
                    }
                }
                "memory_status.bin" => assert_eq!(decode_memory(b, None), None),
                "performance_information.bin" => assert_eq!(decode_memory(&bytes_of("memory_status.bin"), Some(b)).unwrap().cached, None),
                "disk_performance.bin" => assert_eq!(decode_disk_performance(b), None),
                n if n.starts_with("adapter_perfdata") => assert_eq!(decode_adapter_perfdata(b), None),
                "storage_device_descriptor.bin" if cut < STORAGE_DEVICE_DESCRIPTOR => assert_eq!(decode_storage_descriptor(b), Default::default()),
                _ => {}
            }
        }
    }
}

/// The captured files describe no machine beyond what the tests need (see
/// `tests/fixtures/README.md`): every time stamp the capture scrubs starts at the neutral date,
/// the descriptor's strings are the neutral ones, no image name's maximum length tells the length
/// of a replaced name, the GPU memory clocks are gone, and every UTF-16 text in any file is a
/// counter instance, a neutral name or a program that is part of Windows.
#[test]
fn fixtures_hold_no_machine_data() {
    use crate::process::windecode::{CREATE_TIME, IMAGE_NAME_BUFFER, IMAGE_NAME_LENGTH, RECORD, THREAD};
    use fixture::*;
    let day = 24 * 3600 * 10_000_000u64;
    let neutral = |t: u64, within: u64| t < FIRST_DATE || (NEUTRAL_FILETIME..NEUTRAL_FILETIME + within).contains(&t);
    let file = load("system_process_information.bin");
    let b = read(&file).2;
    let mut earliest = u64::MAX;
    let records = process_records(b);
    assert_eq!(records.len(), 40);
    for &(at, threads) in &records {
        let mut times = vec![u64_at(b, at + CREATE_TIME).unwrap()];
        for t in 0..threads {
            let o = at + RECORD + t * THREAD;
            times.push(u64_at(b, o + THREAD_CREATE_TIME).unwrap());
            assert_eq!(u64_at(b, o + THREAD_START_ADDRESS), Some(0), "a thread start address in the record at {at}");
        }
        for t in times {
            assert!(neutral(t, 365 * day), "a create time {t} in the record at {at}");
            if t >= FIRST_DATE {
                earliest = earliest.min(t);
            }
        }
        if u64_at(b, at + IMAGE_NAME_BUFFER) != Some(0) {
            assert_eq!(u16_at(b, at + IMAGE_NAME_MAXIMUM_LENGTH), u16_at(b, at + IMAGE_NAME_LENGTH).map(|l| l + 2), "the record at {at}");
        }
    }
    assert_eq!(earliest, NEUTRAL_FILETIME);
    assert_eq!(u64_at(&bytes_of("disk_performance.bin"), 56), Some(NEUTRAL_FILETIME));
    let file = load("pdh_energy_meter_raw.bin");
    let (_, count, b) = read(&file);
    let times: Vec<u64> = (0..count).map(|i| u64_at(b, i * PDH_RAW_ITEM + PDH_RAW_ITEM_TIME).unwrap()).collect();
    assert!(times.iter().all(|t| neutral(*t, day)) && times.contains(&NEUTRAL_FILETIME), "{times:?}");
    let power = bytes_of("processor_power.bin");
    assert_eq!(power.as_chunks::<PROCESSOR_POWER>().0.iter().filter_map(|e| u32_at(e, 4)).max(), Some(NEUTRAL_MHZ));
    for i in 0..3 {
        assert!(bytes_of(&format!("adapter_perfdata_{i}.bin"))[8..48].iter().all(|b| *b == 0));
    }
    let d = bytes_of("storage_device_descriptor.bin");
    let text = |field: usize| crate::metrics::common::descriptor_text(&d, u32_at(&d, field).unwrap());
    for (field, template) in [(12, NEUTRAL_VENDOR), (16, NEUTRAL_PRODUCT), (20, NEUTRAL_REVISION)] {
        let t = text(field);
        assert!(t.is_empty() || template.starts_with(&t) || t.starts_with(template) && t[template.len()..].bytes().all(|c| c == b'0'), "{t}");
    }
    assert!(text(24).bytes().all(|c| c == b'0' || c == b' '));
    // No ASCII text in the descriptor outside its four string fields.
    let fields: Vec<std::ops::Range<usize>> = [12, 16, 20, 24]
        .iter()
        .filter_map(|&f| {
            let at = u32_at(&d, f).unwrap() as usize;
            (at > 0).then(|| at..at + d[at..].iter().position(|c| *c == 0).unwrap_or(d.len() - at))
        })
        .collect();
    let mut run = 0;
    for (i, c) in d.iter().enumerate() {
        run = if (b' '..=b'~').contains(c) && !fields.iter().any(|r| r.contains(&i)) { run + 1 } else { 0 };
        assert!(run < 4, "ASCII text at byte {i} of the descriptor");
    }
    // The interface table: GUIDs zeroed, hardware addresses 02:00:00:00:00:0N.
    let t = bytes_of("if_table.bin");
    for (i, r) in t[IF_TABLE_FIRST..].as_chunks::<IF_ROW>().0.iter().enumerate() {
        assert!(r[12..28].iter().chain(&r[1168..1184]).all(|b| *b == 0), "a GUID in row {i}");
        let len = u32_at(r, 1056).unwrap() as usize;
        let mut want = [0u8; 32];
        if len > 0 {
            assert_eq!(len, 6, "row {i}");
            want[..6].copy_from_slice(&[2, 0, 0, 0, 0, i as u8 + 1]);
        }
        assert_eq!((&r[1060..1092], &r[1092..1124]), (&want[..], &want[..]), "the hardware addresses of row {i}");
    }
    // Every UTF-16 text of four or more printable characters in every file.
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/windows");
    let known = |s: &str| {
        ["pid_", "luid_", "RAPL_", "Interface ", "Network adapter ", "_Total"].iter().any(|p| s.starts_with(p))
            || s.split_once(',').is_some_and(|(g, i)| g.bytes().all(|c| c.is_ascii_digit()) && (i == "_Total" || i.bytes().all(|c| c.is_ascii_digit())))
            || s.strip_suffix(':').and_then(|s| s.split_once(' ')).is_some_and(|(n, _)| n.bytes().all(|c| c.is_ascii_digit()))
            || WINDOWS_PROGRAMS.contains(&s)
            || s.trim() == "Partmgr" // DISK_PERFORMANCE.StorageManagerName
            || s.strip_prefix("app").and_then(|s| s.strip_suffix(".exe")).is_some_and(|n| n.len() == 2 && n.bytes().all(|c| c.is_ascii_digit()))
            || s == NEUTRAL_COMMAND_LINE
            || crate::pro::drivers::windecode::fixture::WINDOWS_DRIVERS.contains(&s)
            || s.strip_prefix("driver").is_some_and(|n| n.len() == 2 && n.bytes().all(|c| c.is_ascii_digit()))
            || s == r"\SystemRoot\System32\drivers\disk.sys"
    };
    for entry in std::fs::read_dir(&dir).unwrap() {
        let path = entry.unwrap().path();
        let b = std::fs::read(&path).unwrap();
        // The registry captures are checked value by value below: their length fields can read as
        // characters and run into the text.
        if path.file_name().unwrap().to_string_lossy().starts_with("registry_") {
            continue;
        }
        for start in [0, 1] {
            let mut run = String::new();
            for u in units(&b[start.min(b.len())..]).chain([0]) {
                match char::from_u32(u as u32).filter(|c| (' '..='~').contains(c)) {
                    Some(c) => run.push(c),
                    None => {
                        assert!(run.len() < 4 || known(&run), "{}: {run:?}", path.display());
                        run.clear();
                    }
                }
            }
        }
    }
    // The captures of the second part (#244): registry values only those the readers ask for,
    // under numbered subkeys, with neutral or Windows' own driver names and the neutral clock; the
    // command line neutral at the neutral address; the process's creation time the neutral date;
    // no ASCII text in any of them.
    for name in ["registry_cpu_mhz.bin", "registry_display_class.bin"] {
        for (subkey, value, ty, data) in decode_registry(read(&load(name)).2) {
            assert!(subkey.is_empty() || subkey.len() == 4 && subkey.bytes().all(|c| c.is_ascii_digit()), "{name}: subkey {subkey:?}");
            assert!(REGISTRY_VALUE_NAMES.contains(&value.as_str()), "{name}: value {value:?}");
            if let Some(s) = reg_string(&(ty, data.clone())) {
                let neutral = s.strip_prefix("Display adapter ").is_some_and(|n| n.bytes().all(|c| c.is_ascii_digit()));
                assert!(neutral || WINDOWS_DISPLAY_DRIVERS.contains(&s.as_str()), "{name}: {s:?}");
            }
            match value.as_str() {
                "~MHz" => assert_eq!(reg_mhz(&(ty, data)), Some(NEUTRAL_BASE_MHZ)),
                "HardwareInformation.qwMemorySize" => assert!(reg_size(&(ty, data)).is_some_and(|v| v <= 1 << 32 || v == NEUTRAL_VRAM)),
                _ => {}
            }
        }
    }
    // The volume: the neutral size, the free space in whole GiB.
    let v = bytes_of("volume_space.bin");
    assert_eq!(u64_at(&v, 8), Some(NEUTRAL_VOLUME));
    assert!(u64_at(&v, 0).is_some_and(|f| f % (1 << 30) == 0 && f < NEUTRAL_VOLUME));
    // The display class: no Windows driver twice.
    let class = decode_registry(read(&load("registry_display_class.bin")).2);
    let descs: Vec<String> = class.iter().filter(|r| r.1 == "DriverDesc").filter_map(|r| reg_string(&(r.2, r.3.clone()))).filter(|d| WINDOWS_DISPLAY_DRIVERS.contains(&d.as_str())).collect();
    assert!(descs.iter().enumerate().all(|(i, d)| !descs[..i].contains(d)), "{descs:?}");
    // The driver list: every renamed driver after every Windows one.
    let file = load("services_drivers.bin");
    let names: Vec<String> = crate::pro::drivers::windecode::decode_services(read(&file).2, read(&file).0, read(&file).1).into_iter().map(|s| s.name).collect();
    let first_renamed = names.iter().position(|n| n.starts_with("driver")).unwrap_or(names.len());
    assert!(names[first_renamed..].iter().all(|n| n.starts_with("driver")), "{names:?}");
    assert_eq!(read(&load("process_command_line.bin")).0, NEUTRAL_BASE);
    // The driver list: Windows' drivers and renamed ones, each display name its name.
    let file = load("services_drivers.bin");
    let (base, count, b) = read(&file);
    assert_eq!(base, NEUTRAL_BASE);
    for s in crate::pro::drivers::windecode::decode_services(b, base, count) {
        assert_eq!(s.display, s.name);
    }
    let times = bytes_of("process_times.bin");
    assert_eq!((u64_at(&times, 0), u64_at(&times, 8)), (Some(NEUTRAL_FILETIME), Some(0)));
    // Kernel and user time: durations of the capturing test, under an hour, no date.
    let hour = 3600 * 10_000_000u64;
    assert!([16, 24].iter().all(|&o| u64_at(&times, o).is_some_and(|t| t < hour)), "a time in process_times.bin");
    assert_eq!(times.len(), crate::process::windecode::PROCESS_TIMES);
    for name in ["system_times.bin", "system_performance_information.bin", "volume_space.bin", "process_command_line.bin", "process_architecture.bin", "process_times.bin", "registry_cpu_mhz.bin", "registry_display_class.bin", "system_power_status.bin", "system_battery_state.bin", "services_drivers.bin", "service_config_disk.bin"] {
        let b = bytes_of(name);
        let mut run = 0;
        for (i, c) in b.iter().enumerate() {
            run = if (b' '..=b'~').contains(c) { run + 1 } else { 0 };
            assert!(run < 4, "{name}: ASCII text at byte {i}");
        }
    }
}

/// An engine value that is not a share (NaN, +inf, -inf, negative) is no reading in the grouped
/// figure and in each GPU's and process's alike: both come through `engine_uses`.
#[test]
fn grouped_and_per_adapter_gpu_figures_agree_on_bad_values() {
    use crate::metrics::common::{fold_adapters, GpuMemory};
    let name = |pid: u32| format!("pid_{pid}_luid_0x00000000_0x0000AB12_phys_0_eng_0_engtype_3D");
    let known = [("0x00000000_0x0000ab12".to_string(), "GPU".to_string(), None, None)];
    for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, -5.0] {
        for items in [vec![(name(7), bad)], vec![(name(7), bad), (name(8), 30.0)]] {
            let (grouped, per_pid) = aggregate_gpu(&items);
            let uses: Vec<EngineUse> = engine_uses(&items).map(|(p, l, e, v)| (p, l.to_ascii_lowercase(), e, v)).collect();
            let (adapters, processes) = fold_adapters(&known, &uses, &GpuMemory::default(), true);
            assert_eq!(adapters[0].utilization_pct, grouped.utilization_pct, "{bad} in {items:?}");
            assert_eq!(adapters[0].engines, grouped.engines, "{bad}");
            assert!(!per_pid.contains_key(&7) && processes.iter().all(|p| p.pid != 7), "{bad}: {processes:?}");
            assert_eq!(grouped.utilization_pct, (items.len() == 2).then_some(30.0));
        }
    }
}

/// The edges of rule 53's checks, one assertion each.
#[test]
fn rule_53_boundaries() {
    // Thermal zones: above 200 K and below 1000 K.
    let zones = thermal_zones(vec![("a".into(), 200.0), ("b".into(), 200.5), ("c".into(), 999.5), ("d".into(), 1000.0)]);
    assert_eq!(zones.iter().map(|z| z.0.as_str()).collect::<Vec<_>>(), ["b", "c"]);
    // A negative read or write rate is no reading; 0 is one.
    assert_eq!(pdh_disk_total(Some(10.0), Some(-1.0), Some(0.0)), None);
    assert_eq!(pdh_disk_total(Some(10.0), Some(0.0), Some(-1.0)), None);
    assert_eq!(pdh_disk_total(Some(10.0), Some(0.0), Some(0.0)), Some((90.0, 0.0, 0.0)));
    // A negative size is no reading; sizes of one adapter saturate.
    let luid = "luid_0x00000000_0x00000002_phys_0".to_string();
    assert!(adapter_memory(&[(luid.clone(), -5.0)]).is_empty());
    assert!(process_memory(&[(format!("pid_1_{luid}"), -5.0)], &[]).is_empty());
    assert_eq!(adapter_memory(&[(luid.clone(), 1e300), (luid.clone(), 1e300)]).values().next(), Some(&u64::MAX));
    assert_eq!(adapter_memory(&[(luid.clone(), 0.0)]).values().next(), Some(&0));
    // PDH's CStatus: 0 (valid) and 1 (new data) are readings, 2 and above are not.
    let base = 0x1000;
    let arr = encode_fmt_array(base, &[("a", 0, 1.0), ("b", 1, 2.0), ("c", 2, 3.0)]);
    assert_eq!(decode_fmt_array(&arr, base, 3), [("a".to_string(), 1.0), ("b".to_string(), 2.0)]);
    // The interface table: no more rows than its count, though more are in the buffer; the link
    // speeds add up saturating.
    let mut row = vec![0u8; IF_ROW];
    row[IF_ROW_FLAGS] = 1;
    row[IF_ROW_OPER_STATUS..IF_ROW_OPER_STATUS + 4].copy_from_slice(&1u32.to_le_bytes());
    row[IF_ROW_RECEIVE_LINK_SPEED..IF_ROW_RECEIVE_LINK_SPEED + 8].copy_from_slice(&(u64::MAX - 1).to_le_bytes());
    let table = |count: u32| [&count.to_le_bytes()[..], &[0; 4], &row, &row].concat();
    assert_eq!(decode_if_table(&table(1)), (vec![(0, 0, 0)], u64::MAX - 1));
    assert_eq!(decode_if_table(&table(2)).1, u64::MAX);
    // A process record that fills the buffer exactly is read.
    use crate::process::windecode::{decode_processes, tests::{encode, Rec}, RECORD};
    let one = encode(0, &[Rec { pid: 9, parent: 4, name: None, threads: &[] }]);
    assert_eq!(one.len(), RECORD);
    assert_eq!(decode_processes(&one, 0).map(|r| r.pid).collect::<Vec<_>>(), [9]);
}

// ---------------------------------------------------------------------------------------------
// The second part of #244: system times, hard-fault counters, volume space, registry values.

#[test]
fn system_times_captured() {
    let t = decode_system_times(&bytes_of("system_times.bin")).unwrap();
    assert_eq!((t.idle, t.kernel, t.user), (23_086_439_218_750, 24_641_543_593_750, 2_197_042_187_500));
    assert!(t.idle <= t.kernel, "the kernel time counts the idle time");
}

#[test]
fn page_reads_captured() {
    let file = load("system_performance_information.bin");
    let (_, filled, b) = read(&file);
    assert_eq!(filled, b.len());
    assert_eq!(decode_page_reads(b, filled), (Some(33_532_509), Some(346_344_106)));
    // A reply that stops before the counters: no reading, not 0.
    assert_eq!(decode_page_reads(b, 84), (None, Some(346_344_106)));
    assert_eq!(decode_page_reads(b, 80), (None, None));
}

#[test]
fn volume_space_captured() {
    // Scrubbed to 1 TiB with 195 GiB free (`fixture::scrub_volume_space`).
    let (used, total) = decode_volume_space(&bytes_of("volume_space.bin")).unwrap();
    assert_eq!((used, total), ((1024 - 195) << 30, 1 << 40));
}

/// Free and size as `GetDiskFreeSpaceExW` gives them, hand-written: no medium, and more free than
/// the size (not what Windows writes) are no reading; a full volume is.
#[test]
fn volume_space_hand_written() {
    let v = |free: u64, total: u64| decode_volume_space(&[free.to_le_bytes(), total.to_le_bytes()].concat());
    assert_eq!(v(0, 0), None);
    assert_eq!(v(11, 10), None);
    assert_eq!(v(0, 10), Some((10, 10)));
    assert_eq!(v(10, 10), Some((0, 10)));
}

/// The registry values captured: the base clock (scrubbed to the neutral one) and the display
/// class, in which only the two GPUs give a size (the virtual adapter and Windows' remote display
/// adapters give none).
#[test]
fn registry_values_captured() {
    use fixture::{decode_registry, display_class, NEUTRAL_BASE_MHZ, NEUTRAL_VRAM};
    let file = load("registry_cpu_mhz.bin");
    let (_, count, b) = read(&file);
    let mhz = decode_registry(b);
    assert_eq!(mhz.len(), count);
    assert_eq!(reg_mhz(&(mhz[0].2, mhz[0].3.clone())), Some(NEUTRAL_BASE_MHZ));
    let file = load("registry_display_class.bin");
    let (_, count, b) = read(&file);
    let records = decode_registry(b);
    assert_eq!(records.len(), count);
    let keys = display_class(&records);
    assert_eq!(keys.len(), 4);
    assert_eq!(display_driver_memory(&keys), [("Display adapter 0".to_string(), NEUTRAL_VRAM), ("Display adapter 1".to_string(), 512 << 20)]);
    // The 32-bit size of the larger one is capped below 4 GiB: the 64-bit one is read first.
    assert_eq!(keys[0].memory_size.as_ref().and_then(reg_size), Some(0xFFF0_0000));
}

/// Registry values hand-written from the documented value types (`REG_*`): what an older display
/// driver writes (the size as 4 or 8 bytes of `REG_BINARY`, or a `REG_DWORD`), a key that is not
/// a numbered adapter, and values of the wrong type or cut short.
#[test]
fn registry_values_hand_written() {
    let sz = |s: &str| (REG_SZ, s.encode_utf16().chain([0]).flat_map(|u| u.to_le_bytes()).collect::<Vec<u8>>());
    let key = |subkey: &str, desc: Option<RegRaw>, qw: Option<RegRaw>, dw: Option<RegRaw>| DisplayClassKey { subkey: subkey.into(), driver_desc: desc, qw_memory_size: qw, memory_size: dw };
    let keys = [
        key("0000", Some(sz("Old adapter")), None, Some((REG_BINARY, 256u32.to_le_bytes().to_vec()))),
        key("0001", Some(sz("Newer adapter")), None, Some((REG_BINARY, (5u64 << 30).to_le_bytes().to_vec()))),
        key("0002", Some(sz("Dword adapter")), Some((REG_QWORD, vec![1, 2])), Some((REG_DWORD, 64u32.to_le_bytes().to_vec()))),
        key("Properties", Some(sz("Not an adapter")), Some((REG_QWORD, 1u64.to_le_bytes().to_vec())), None),
        key("0003", Some((REG_DWORD, 7u32.to_le_bytes().to_vec())), Some((REG_QWORD, 1u64.to_le_bytes().to_vec())), None),
        key("0004", Some(sz("  ")), Some((REG_QWORD, 1u64.to_le_bytes().to_vec())), None),
        key("0005", Some(sz("No size")), None, Some((REG_BINARY, vec![1, 2, 3]))),
    ];
    assert_eq!(
        display_driver_memory(&keys),
        [("Old adapter".to_string(), 256), ("Newer adapter".to_string(), 5 << 30), ("Dword adapter".to_string(), 64)]
    );
    // The base clock: a DWORD, a QWORD or a number in a string; 0, too large, cut short or of
    // another type is no reading.
    assert_eq!(reg_mhz(&(REG_DWORD, 3400u32.to_le_bytes().to_vec())), Some(3400));
    assert_eq!(reg_mhz(&(REG_QWORD, 3400u64.to_le_bytes().to_vec())), Some(3400));
    assert_eq!(reg_mhz(&sz(" 3400 ")), Some(3400));
    assert_eq!(reg_mhz(&(REG_DWORD, 0u32.to_le_bytes().to_vec())), None);
    assert_eq!(reg_mhz(&(REG_QWORD, (1u64 << 32).to_le_bytes().to_vec())), None);
    assert_eq!(reg_mhz(&(REG_QWORD, ((1u64 << 32) + 3400).to_le_bytes().to_vec())), None, "not cut to its low 32 bits");
    assert_eq!(reg_mhz(&(REG_DWORD, vec![0x48, 0x0d])), None);
    assert_eq!(reg_mhz(&(REG_BINARY, 3400u32.to_le_bytes().to_vec())), None);
    // A string without its NUL, and one with text after the NUL.
    assert_eq!(reg_string(&(REG_SZ, "ab".encode_utf16().flat_map(|u| u.to_le_bytes()).collect())), Some("ab".into()));
    assert_eq!(reg_string(&(REG_SZ, "a\0b".encode_utf16().flat_map(|u| u.to_le_bytes()).collect())), Some("a".into()));
}
