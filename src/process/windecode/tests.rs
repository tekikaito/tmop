// The typed walk below is the old reader, kept as the oracle; it reads the buffer as the old code did.
#![allow(unsafe_code)]

use super::*;

/// x64 `SYSTEM_PROCESS_INFORMATION` (fixed part) as the reader declared it before #244: the
/// oracle the offsets are checked against, and the typed walk the live test compares with.
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct SystemProcessInformation {
    next_entry_offset: u32,
    number_of_threads: u32,
    working_set_private_size: i64,
    hard_fault_count: u32,
    number_of_threads_high_watermark: u32,
    cycle_time: u64,
    create_time: i64,
    user_time: i64,
    kernel_time: i64,
    image_name_length: u16,
    image_name_maximum_length: u16,
    image_name_buffer: *const u16,
    base_priority: i32,
    unique_process_id: usize,
    inherited_from_unique_process_id: usize,
    handle_count: u32,
    session_id: u32,
    unique_process_key: usize,
    peak_virtual_size: usize,
    virtual_size: usize,
    page_fault_count: u32,
    peak_working_set_size: usize,
    working_set_size: usize,
    quota_peak_paged_pool_usage: usize,
    quota_paged_pool_usage: usize,
    quota_peak_non_paged_pool_usage: usize,
    quota_non_paged_pool_usage: usize,
    pagefile_usage: usize,
    peak_pagefile_usage: usize,
    private_page_count: usize,
    read_operation_count: i64,
    write_operation_count: i64,
    other_operation_count: i64,
    read_transfer_count: i64,
    write_transfer_count: i64,
    other_transfer_count: i64,
}

#[cfg(target_pointer_width = "64")]
#[test]
fn the_offsets_are_the_structures() {
    use std::mem::{offset_of, size_of};
    type S = SystemProcessInformation;
    assert_eq!(size_of::<S>(), RECORD);
    let pairs = [
        (offset_of!(S, next_entry_offset), NEXT_ENTRY_OFFSET),
        (offset_of!(S, number_of_threads), NUMBER_OF_THREADS),
        (offset_of!(S, working_set_private_size), WORKING_SET_PRIVATE_SIZE),
        (offset_of!(S, create_time), CREATE_TIME),
        (offset_of!(S, user_time), USER_TIME),
        (offset_of!(S, kernel_time), KERNEL_TIME),
        (offset_of!(S, image_name_length), IMAGE_NAME_LENGTH),
        (offset_of!(S, image_name_buffer), IMAGE_NAME_BUFFER),
        (offset_of!(S, base_priority), BASE_PRIORITY),
        (offset_of!(S, unique_process_id), UNIQUE_PROCESS_ID),
        (offset_of!(S, inherited_from_unique_process_id), INHERITED_FROM_UNIQUE_PROCESS_ID),
        (offset_of!(S, handle_count), HANDLE_COUNT),
        (offset_of!(S, session_id), SESSION_ID),
        (offset_of!(S, page_fault_count), PAGE_FAULT_COUNT),
        (offset_of!(S, peak_working_set_size), PEAK_WORKING_SET_SIZE),
        (offset_of!(S, working_set_size), WORKING_SET_SIZE),
        (offset_of!(S, pagefile_usage), PAGEFILE_USAGE),
        (offset_of!(S, read_transfer_count), READ_TRANSFER_COUNT),
        (offset_of!(S, write_transfer_count), WRITE_TRANSFER_COUNT),
        (offset_of!(S, other_transfer_count), OTHER_TRANSFER_COUNT),
    ];
    for (i, (layout, ours)) in pairs.iter().enumerate() {
        assert_eq!(layout, ours, "field {i}");
    }
}

/// The walk as the reader did it before #244 (typed reads of a live buffer, the name through its
/// pointer), for the live comparison in `process::win::tests`.
#[cfg(windows)]
pub(crate) fn typed_walk(buf: &[u8]) -> Vec<ProcessRecord> {
    let mut out = Vec::new();
    let mut offset = 0usize;
    loop {
        if out.len() >= MAX_RECORDS || offset + RECORD > buf.len() {
            break;
        }
        // SAFETY: bounds checked above; read_unaligned tolerates any alignment.
        let spi: SystemProcessInformation = unsafe { std::ptr::read_unaligned(buf.as_ptr().add(offset).cast()) };
        let pid = spi.unique_process_id as u32;
        let name = if spi.image_name_buffer.is_null() || spi.image_name_length == 0 {
            if pid == 0 { "System Idle Process".to_string() } else { format!("Process {pid}") }
        } else {
            let len = (spi.image_name_length / 2) as usize;
            let start = spi.image_name_buffer as usize;
            let base = buf.as_ptr() as usize;
            if start >= base && start + len * 2 <= base + buf.len() {
                // SAFETY: inside `buf`, as just checked.
                String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(spi.image_name_buffer, len) })
            } else {
                format!("Process {pid}")
            }
        };
        out.push(ProcessRecord {
            pid,
            parent_pid: spi.inherited_from_unique_process_id as u32,
            name,
            threads: spi.number_of_threads,
            handles: spi.handle_count,
            session_id: spi.session_id,
            base_priority: spi.base_priority,
            create_time: spi.create_time,
            cpu_time: (spi.user_time.max(0) + spi.kernel_time.max(0)) as u64,
            read: (spi.read_transfer_count.max(0) + spi.other_transfer_count.max(0) / 2) as u64,
            write: (spi.write_transfer_count.max(0) + spi.other_transfer_count.max(0) / 2) as u64,
            peak_working_set: spi.peak_working_set_size as u64,
            page_faults: spi.page_fault_count,
            private_working_set: spi.working_set_private_size.max(0) as u64,
            working_set: spi.working_set_size as u64,
            commit: spi.pagefile_usage as u64,
            suspended: pid > 4 && all_threads_suspended(buf, offset + RECORD, spi.number_of_threads as usize),
        });
        if spi.next_entry_offset == 0 {
            break;
        }
        offset += spi.next_entry_offset as usize;
    }
    out
}

/// One hand-written record: (pid, parent, name, threads as (state, wait reason)), laid out as the
/// system does, the name after the threads.
pub(crate) struct Rec<'a> {
    pub pid: u64,
    pub parent: u64,
    pub name: Option<&'a str>,
    pub threads: &'a [(u32, u32)],
}

/// A `SystemProcessInformation` buffer of `recs` for a buffer at `base`, each record's
/// `NextEntryOffset` its own length (the last 0). Counters are filled from the pid so they differ.
pub(crate) fn encode(base: usize, recs: &[Rec]) -> Vec<u8> {
    let mut out = Vec::new();
    for (i, r) in recs.iter().enumerate() {
        let at = out.len();
        let name: Vec<u8> = r.name.map(|n| n.encode_utf16().chain([0]).flat_map(|u| u.to_le_bytes()).collect()).unwrap_or_default();
        let len = (RECORD + r.threads.len() * THREAD + name.len()).div_ceil(8) * 8;
        out.resize(at + len, 0);
        let mut put = |o: usize, v: &[u8]| out[at + o..at + o + v.len()].copy_from_slice(v);
        if i + 1 < recs.len() {
            put(NEXT_ENTRY_OFFSET, &(len as u32).to_le_bytes());
        }
        put(NUMBER_OF_THREADS, &(r.threads.len() as u32).to_le_bytes());
        put(UNIQUE_PROCESS_ID, &r.pid.to_le_bytes());
        put(INHERITED_FROM_UNIQUE_PROCESS_ID, &r.parent.to_le_bytes());
        put(CREATE_TIME, &(r.pid as i64 * 1000).to_le_bytes());
        put(USER_TIME, &(r.pid as i64 * 10).to_le_bytes());
        put(KERNEL_TIME, &(r.pid as i64).to_le_bytes());
        put(READ_TRANSFER_COUNT, &100i64.to_le_bytes());
        put(OTHER_TRANSFER_COUNT, &11i64.to_le_bytes());
        put(WORKING_SET_SIZE, &(r.pid * 4096).to_le_bytes());
        put(HANDLE_COUNT, &7u32.to_le_bytes());
        for (t, (state, reason)) in r.threads.iter().enumerate() {
            put(RECORD + t * THREAD + THREAD_STATE, &state.to_le_bytes());
            put(RECORD + t * THREAD + THREAD_WAIT_REASON, &reason.to_le_bytes());
        }
        if r.name.is_some() {
            let n = RECORD + r.threads.len() * THREAD;
            put(IMAGE_NAME_LENGTH, &((name.len() - 2) as u16).to_le_bytes());
            put(IMAGE_NAME_BUFFER, &((base + at + n) as u64).to_le_bytes());
            put(n, &name);
        }
    }
    out
}

/// The capture: the first 40 records of the machine's list, as the system wrote them (names
/// outside Windows renamed, see `tests/fixtures/README.md`).
#[test]
fn the_captured_process_list() {
    let file = crate::metrics::windecode::fixture::load("system_process_information.bin");
    let (base, _, buf) = crate::metrics::windecode::fixture::read(&file);
    let recs: Vec<ProcessRecord> = decode_processes(buf, base).collect();
    assert_eq!(recs.len(), 40);
    assert_eq!((recs[0].pid, recs[0].name.as_str()), (0, "System Idle Process"));
    assert_eq!((recs[1].pid, recs[1].name.as_str(), recs[1].threads), (4, "System", 480));
    // "Secure System" (VBS) lists no threads.
    assert_eq!((recs[2].name.as_str(), recs[2].threads), ("Secure System", 0));
    assert_eq!(recs.iter().filter(|r| r.name == "svchost.exe").count(), 24);
    assert!(recs.iter().all(|r| !r.suspended && r.session_id <= 1));
    assert!(recs.iter().skip(1).all(|r| r.create_time > 0 && r.working_set > 0 || r.pid == 236), "{recs:?}");
    assert_eq!(recs.iter().map(|r| r.threads as usize).sum::<usize>(), 796);
    assert_eq!(recs[3], ProcessRecord { pid: 280, parent_pid: 4, name: "Registry".into(), ..recs[3].clone() });
}

/// Hand-written records for what the capture lacks: a suspended process (every thread waiting
/// with reason Suspended, 5), one with a running thread among suspended ones, pid 0 without a name,
/// a name pointing outside the buffer, and a chain that ends with an offset of 0.
#[test]
fn hand_written_records() {
    let base = 0x7000_0000;
    let mut buf = encode(
        base,
        &[
            Rec { pid: 0, parent: 0, name: None, threads: &[(2, 0)] },
            Rec { pid: 4, parent: 0, name: Some("System"), threads: &[(5, 5)] },
            Rec { pid: 900, parent: 4, name: Some("Suspended.exe"), threads: &[(5, 5), (5, 5)] },
            Rec { pid: 901, parent: 4, name: Some("Half.exe"), threads: &[(5, 5), (2, 0)] },
            Rec { pid: 902, parent: 4, name: Some("Elsewhere.exe"), threads: &[] },
        ],
    );
    // Point the last record's name past the buffer.
    let mut at = 0;
    for _ in 0..4 {
        at += crate::metrics::windecode::u32_at(&buf, at).unwrap() as usize;
    }
    let outside = (base + buf.len() + 64) as u64;
    buf[at + IMAGE_NAME_BUFFER..at + IMAGE_NAME_BUFFER + 8].copy_from_slice(&outside.to_le_bytes());
    let recs: Vec<ProcessRecord> = decode_processes(&buf, base).collect();
    let names: Vec<&str> = recs.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(names, ["System Idle Process", "System", "Suspended.exe", "Half.exe", "Process 902"]);
    // Pid 4 is never suspended, whatever its threads say.
    assert_eq!(recs.iter().map(|r| r.suspended).collect::<Vec<_>>(), [false, false, true, false, false]);
    assert_eq!((recs[2].cpu_time, recs[2].read, recs[2].write, recs[2].handles), (9900, 105, 5, 7));
    // The same buffer read at another base address: every name is outside it.
    assert!(decode_processes(&buf, base + 1_000_000).skip(2).all(|r| r.name.starts_with("Process ")));
}
