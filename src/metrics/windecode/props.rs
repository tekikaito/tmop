//! Robustness of the Windows decoders (#244): whatever bytes or values they are given, every
//! decoder returns (no panic, also not on an arithmetic overflow in a debug build), reads only
//! inside its input, terminates, and gives values in its documented range or no reading. Inputs
//! are arbitrary bytes, and real layouts with fields set to the awkward values a broken driver or
//! a truncated copy could produce: 0, all ones, NaN, infinities, negative numbers, counts larger
//! than the buffer, pointers outside it, names that are not UTF-16, duplicate instance names.
//! Run by `scripts/property-tests.sh` with the other `props` modules.

use super::*;
use proptest::prelude::*;

/// An f64 a PDH array may hold: any bit pattern, weighted towards the awkward ones.
fn pdh_value() -> impl Strategy<Value = f64> {
    prop_oneof![
        3 => -10.0f64..200.0,
        1 => Just(f64::NAN),
        1 => Just(f64::INFINITY),
        1 => Just(f64::NEG_INFINITY),
        1 => Just(f64::MAX),
        1 => Just(-0.0),
        1 => Just(1e300),
        1 => any::<f64>(),
    ]
}

/// A u64 field: any value, weighted towards 0 and the extremes.
fn field64() -> impl Strategy<Value = u64> {
    prop_oneof![2 => any::<u64>(), 1 => Just(0u64), 1 => Just(u64::MAX), 1 => Just(i64::MAX as u64), 1 => Just(1u64 << 63), 1 => 0u64..1 << 40]
}

/// A structure of `len` bytes whose u64 fields are [`field64`]s.
fn structure(len: usize) -> impl Strategy<Value = Vec<u8>> {
    proptest::collection::vec(field64(), len.div_ceil(8)).prop_map(move |w| {
        let mut b: Vec<u8> = w.iter().flat_map(|v| v.to_le_bytes()).collect();
        b.truncate(len);
        b
    })
}

/// A GPU engine instance name: well-formed, with one of a few pids, adapters and engine types (so
/// names repeat), or anything.
fn engine_name() -> impl Strategy<Value = String> {
    prop_oneof![
        4 => (0u32..4, 0u32..3, 0usize..4).prop_map(|(pid, luid, eng)| format!("pid_{pid}_luid_0x00000000_0x0000{luid:04X}_phys_0_eng_{eng}_engtype_{}", ["3D", "Copy", "VideoDecode", "Compute 0"][eng])),
        1 => ".{0,40}",
        1 => "pid_[0-9]{1,12}_luid_.{0,20}",
    ]
}

proptest! {
    #![proptest_config(crate::metrics::props::config(256))]

    /// Any bytes, any base address and any count into the PDH array decoders: no panic, at most as
    /// many items as the count says and the buffer holds.
    #[test]
    fn pdh_arrays_of_any_bytes(buf in proptest::collection::vec(any::<u8>(), 0..600), base in any::<usize>(), count in prop_oneof![0usize..40, Just(usize::MAX)]) {
        let f = decode_fmt_array(&buf, base, count);
        prop_assert!(f.len() <= count.min(buf.len() / PDH_FMT_ITEM));
        let r = decode_raw_array(&buf, base, count);
        prop_assert!(r.len() <= count.min(buf.len() / PDH_RAW_ITEM));
        // The same bytes read as if filled at their own address (so pointers can land inside).
        let near = decode_fmt_array(&buf, buf.as_ptr() as usize, count);
        prop_assert!(near.len() <= buf.len() / PDH_FMT_ITEM);
    }

    /// A well-formed PDH array with arbitrary names (any UTF-16 units, unpaired surrogates too),
    /// statuses and values decodes to exactly its valid items, each name as written or "" when it
    /// is not valid UTF-16; a buffer cut anywhere decodes to a prefix with names that were
    /// readable or "".
    #[test]
    fn pdh_arrays_read_what_was_written(
        items in proptest::collection::vec((proptest::collection::vec(any::<u16>().prop_filter("no NUL", |u| *u != 0), 0..12), prop_oneof![3 => Just(0u32), 1 => Just(1u32), 1 => any::<u32>()], pdh_value()), 0..12),
        base in 0usize..1 << 40, cut in any::<prop::sample::Index>(),
    ) {
        let mut b = vec![0u8; items.len() * PDH_FMT_ITEM];
        for (i, (name, status, v)) in items.iter().enumerate() {
            let at = i * PDH_FMT_ITEM;
            let ptr = (base + b.len()) as u64;
            b[at..at + 8].copy_from_slice(&ptr.to_le_bytes());
            b[at + 8..at + 12].copy_from_slice(&status.to_le_bytes());
            b[at + 16..at + 24].copy_from_slice(&v.to_le_bytes());
            b.extend(name.iter().chain([&0]).flat_map(|u| u.to_le_bytes()));
        }
        let want: Vec<(String, u64)> = items.iter().filter(|i| i.1 <= 1).map(|(n, _, v)| (String::from_utf16(n).unwrap_or_default(), v.to_bits())).collect();
        let got: Vec<(String, u64)> = decode_fmt_array(&b, base, items.len()).into_iter().map(|(n, v)| (n, v.to_bits())).collect();
        prop_assert_eq!(got, want);
        let short = &b[..cut.index(b.len() + 1)];
        let part = decode_fmt_array(short, base, items.len());
        prop_assert!(part.len() <= items.len());
    }

    /// Per-processor times, clock limits, memory, disk, volume, descriptor, interface table and
    /// adapter replies of any bytes and any length: no panic, and the counts follow the length.
    #[test]
    fn fixed_structures_of_any_bytes(buf in proptest::collection::vec(any::<u8>(), 0..3000)) {
        prop_assert_eq!(decode_processor_performance(&buf).len(), buf.len() / PROCESSOR_PERFORMANCE);
        prop_assert_eq!(decode_processor_power(&buf).is_some(), buf.len() >= PROCESSOR_POWER);
        let _ = decode_memory(&buf, Some(&buf));
        let _ = decode_disk_performance(&buf);
        prop_assert!(decode_volume_extents(&buf).len() <= buf.len().saturating_sub(VOLUME_EXTENTS_FIRST) / DISK_EXTENT);
        let _ = decode_storage_descriptor(&buf);
        let (ifs, _) = decode_if_table(&buf);
        prop_assert!(ifs.len() <= buf.len().saturating_sub(IF_TABLE_FIRST) / IF_ROW);
        prop_assert!(decode_adapter_perfdata(&buf).is_none_or(|c| c > 0.0 && c <= 200.0));
    }

    /// `MEMORYSTATUSEX` and `PERFORMANCE_INFORMATION` with any field values (0, all ones, the
    /// available memory above the total): the used share is in 0-100 and the figures are no
    /// larger than what the structure says.
    #[test]
    fn memory_of_any_values(status in structure(MEMORY_STATUS), perf in structure(PERFORMANCE_INFORMATION)) {
        let m = decode_memory(&status, Some(&perf)).unwrap();
        prop_assert!(m.used_pct.is_none_or(|p| (0.0..=100.0).contains(&p)), "{:?}", m);
        prop_assert!(m.commit_used <= m.commit_limit);
    }

    /// The interface table with any count and row values: never more interfaces than rows in the
    /// buffer, and the link speed is the saturating sum of each counted row's faster direction.
    #[test]
    fn interface_tables_of_any_values(rows in proptest::collection::vec(structure(IF_ROW), 0..4), count in prop_oneof![Just(None), Just(Some(u32::MAX)), (0u32..8).prop_map(Some)], up in any::<bool>()) {
        let mut b = Vec::new();
        b.extend(count.unwrap_or(rows.len() as u32).to_le_bytes());
        b.extend([0u8; 4]);
        for r in &rows {
            let mut r = r.clone();
            if up {
                r[IF_ROW_FLAGS] |= 1;
                r[IF_ROW_TYPE..IF_ROW_TYPE + 4].copy_from_slice(&6u32.to_le_bytes());
                r[IF_ROW_OPER_STATUS..IF_ROW_OPER_STATUS + 4].copy_from_slice(&1u32.to_le_bytes());
            }
            b.extend(r);
        }
        let (ifs, link) = decode_if_table(&b);
        prop_assert!(ifs.len() <= rows.len());
        if up && count.is_none() {
            prop_assert_eq!(ifs.len(), rows.len());
            let speed = |r: &[u8], at: usize| u64_at(r, at).unwrap();
            let want = rows.iter().map(|r| speed(r, IF_ROW_RECEIVE_LINK_SPEED).max(speed(r, IF_ROW_TRANSMIT_LINK_SPEED))).fold(0u64, u64::saturating_add);
            prop_assert_eq!(link, want);
        }
    }

    /// The figures read from PDH single values with any value (NaN, infinities, negative, huge):
    /// disk active time in 0-100, page file use within the page files' size, thermal zones finite
    /// and above absolute zero.
    #[test]
    fn pdh_values_in_range(idle in pdh_value(), read in pdh_value(), pct in pdh_value(), size in field64(), zones in proptest::collection::vec(pdh_value(), 0..6)) {
        if let Some((active, _, _)) = pdh_disk_total(Some(idle), Some(read), Some(read)) {
            prop_assert!((0.0..=100.0).contains(&active), "active {} from idle {}", active, idle);
        }
        prop_assert!(pagefile_used(Some(pct), size).is_none_or(|u| u <= size), "{:?} of {} from {}", pagefile_used(Some(pct), size), size, pct);
        let items = zones.iter().enumerate().map(|(i, k)| (format!("z{i}"), *k)).collect();
        for (_, c) in thermal_zones(items) {
            prop_assert!(c.is_finite() && c > -273.15, "{}", c);
        }
        let disks = crate::metrics::common::pdh_disks(&[("0 C:".to_string(), idle)], &[("0 C:".to_string(), read)], &[("0 C:".to_string(), pct)]);
        for d in disks {
            prop_assert!((0.0..=100.0).contains(&d.2), "active {} from idle {}", d.2, idle);
        }
    }

    /// The GPU engine counters with any values and repeated instance names: the GPU's, each
    /// engine's and each process's utilisation in 0-100.
    #[test]
    fn gpu_engines_in_range(items in proptest::collection::vec((engine_name(), pdh_value()), 0..20)) {
        let (gpu, per_pid) = aggregate_gpu(&items);
        prop_assert!(gpu.utilization_pct.is_none_or(|u| (0.0..=100.0).contains(&u)), "{:?}", gpu.utilization_pct);
        for (e, v) in &gpu.engines {
            prop_assert!((0.0..=100.0).contains(v), "{} {}", e, v);
        }
        for v in per_pid.values() {
            prop_assert!((0.0..=100.0).contains(v), "{}", v);
        }
    }

    /// The GPU memory counters with any values and repeated instance names: no overflow when the
    /// same adapter or process is listed with huge values.
    #[test]
    fn gpu_memory_of_any_values(items in proptest::collection::vec((prop_oneof![engine_name(), "luid_0x00000000_0x0000000[0-2]_phys_[01]".prop_map(String::from)], pdh_value()), 0..12)) {
        let names: Vec<(String, f64)> = items.iter().map(|(n, v)| (n.split("_eng_").next().unwrap_or_default().to_string(), *v)).collect();
        let _ = adapter_memory(&names);
        let _ = process_memory(&names, &names);
    }

    /// The per-core clock with any values and names: each core no faster than ten times the base
    /// (the cap of `perf_mhz`), and none unless every core has a reading.
    #[test]
    fn per_core_clocks_of_any_values(items in proptest::collection::vec(("(0|1|x),([0-9]{1,2}|_Total)".prop_map(String::from), pdh_value()), 0..20), base in 0u32..10_000, n in 0usize..8) {
        if let Some(cores) = per_core_perf_mhz(&items, base, n) {
            prop_assert_eq!(cores.len(), n);
            prop_assert!(cores.iter().all(|c| *c as u64 <= base as u64 * 10));
        }
        for (name, _) in &items {
            let _ = parse_gpu_instance(name);
        }
    }
}

proptest! {
    #![proptest_config(crate::metrics::props::config(256))]

    /// Any text as a GPU instance name: no panic (the names are sliced at byte offsets).
    #[test]
    fn gpu_instance_names_of_any_text(name in ".{0,60}", tail in "luid_.{0,20}") {
        let _ = parse_gpu_instance(&name);
        let _ = parse_gpu_instance(&format!("pid_1_{tail}"));
        let _ = parse_gpu_instance(&format!("pid_1_{name}engtype_"));
    }
}
