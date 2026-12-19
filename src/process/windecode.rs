//! The decoding half of the Windows process list (#244): the buffer
//! `NtQuerySystemInformation(SystemProcessInformation)` fills, walked record by record with no
//! system call and no `unsafe`, so it runs on captured buffers (`tests/fixtures/windows`) and on
//! any bytes a property test makes up (`process::windecode::props`).
//!
//! The buffer is a chain of variable-length records: each `SYSTEM_PROCESS_INFORMATION` (256 bytes
//! on 64-bit Windows) is followed by its `SYSTEM_THREAD_INFORMATION` entries (80 bytes each) and,
//! somewhere in the buffer, its image name, which the record points to by absolute address. A
//! record's `NextEntryOffset` leads to the next one; 0 ends the chain. The walk reads only inside
//! the buffer, ends at an offset of 0, at a record that does not fit and after
//! [`MAX_RECORDS`] records, so no input makes it loop without end.

#![cfg_attr(not(windows), allow(dead_code))]
// The decoders read bytes with safe slicing only, so Miri has nothing to find in them (#244).
#![deny(unsafe_code)]

use crate::metrics::windecode::{i64_at, u16_at, u32_at, u64_at, utf16_lossy};

/// The fixed part of `SYSTEM_PROCESS_INFORMATION` on 64-bit Windows.
pub(crate) const RECORD: usize = 256;
/// `SYSTEM_THREAD_INFORMATION` on 64-bit Windows; `ThreadState` at 68, `WaitReason` at 72.
pub(crate) const THREAD: usize = 80;
/// More records than any system has; ends a chain that would not end.
pub(crate) const MAX_RECORDS: usize = 100_000;

// Field offsets of SYSTEM_PROCESS_INFORMATION (64-bit).
pub(crate) const NEXT_ENTRY_OFFSET: usize = 0;
pub(crate) const NUMBER_OF_THREADS: usize = 4;
pub(crate) const WORKING_SET_PRIVATE_SIZE: usize = 8;
pub(crate) const CREATE_TIME: usize = 32;
pub(crate) const USER_TIME: usize = 40;
pub(crate) const KERNEL_TIME: usize = 48;
pub(crate) const IMAGE_NAME_LENGTH: usize = 56;
pub(crate) const IMAGE_NAME_BUFFER: usize = 64;
pub(crate) const BASE_PRIORITY: usize = 72;
pub(crate) const UNIQUE_PROCESS_ID: usize = 80;
pub(crate) const INHERITED_FROM_UNIQUE_PROCESS_ID: usize = 88;
pub(crate) const HANDLE_COUNT: usize = 96;
pub(crate) const SESSION_ID: usize = 100;
pub(crate) const PAGE_FAULT_COUNT: usize = 128;
pub(crate) const PEAK_WORKING_SET_SIZE: usize = 136;
pub(crate) const WORKING_SET_SIZE: usize = 144;
pub(crate) const PAGEFILE_USAGE: usize = 184;
pub(crate) const READ_TRANSFER_COUNT: usize = 232;
pub(crate) const WRITE_TRANSFER_COUNT: usize = 240;
pub(crate) const OTHER_TRANSFER_COUNT: usize = 248;
pub(crate) const THREAD_STATE: usize = 68;
pub(crate) const THREAD_WAIT_REASON: usize = 72;

/// One process as the system lists it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ProcessRecord {
    pub pid: u32,
    pub parent_pid: u32,
    /// The image name; "System Idle Process" for pid 0 without one, "Process N" when there is none
    /// or it lies outside the buffer.
    pub name: String,
    pub threads: u32,
    pub handles: u32,
    pub session_id: u32,
    pub base_priority: i32,
    /// 100 ns ticks since 1601, the process's identity together with its pid.
    pub create_time: i64,
    /// User plus kernel time, 100 ns.
    pub cpu_time: u64,
    /// Bytes read, and half of the "other" transfers (as Task Manager counts them).
    pub read: u64,
    /// Bytes written, and the other half of the "other" transfers.
    pub write: u64,
    pub peak_working_set: u64,
    pub page_faults: u32,
    pub private_working_set: u64,
    pub working_set: u64,
    pub commit: u64,
    /// Every thread waits with the Suspended reason (only asked for pids above 4).
    pub suspended: bool,
}

/// True when every one of the `n` threads from `first` waits with the Suspended wait reason;
/// false without threads or when one does not fit in the buffer.
pub(crate) fn all_threads_suspended(buf: &[u8], first: usize, n: usize) -> bool {
    if n == 0 {
        return false;
    }
    for i in 0..n {
        let o = first + i * THREAD;
        if o + THREAD > buf.len() {
            return false;
        }
        if u32_at(buf, o + THREAD_STATE) != Some(5) || u32_at(buf, o + THREAD_WAIT_REASON) != Some(5) {
            return false;
        }
    }
    true
}

/// The records of a `SystemProcessInformation` buffer the system filled at address `base`.
pub fn decode_processes(buf: &[u8], base: usize) -> Records<'_> {
    Records { buf, base, offset: Some(0), seen: 0 }
}

/// The walk of [`decode_processes`]: one [`ProcessRecord`] per record, no allocation but the name.
pub struct Records<'a> {
    buf: &'a [u8],
    base: usize,
    /// The next record's offset; `None` once the chain ended.
    offset: Option<usize>,
    seen: usize,
}

impl Records<'_> {
    fn read(&self, at: usize) -> Option<(ProcessRecord, u32)> {
        let b = self.buf;
        if at + RECORD > b.len() {
            return None;
        }
        let r = &b[at..at + RECORD];
        let u32f = |o| u32_at(r, o).unwrap_or(0);
        let i64f = |o| i64_at(r, o).unwrap_or(0);
        let usz = |o| u64_at(r, o).unwrap_or(0);
        let pid = usz(UNIQUE_PROCESS_ID) as u32;
        let name_len = u16_at(r, IMAGE_NAME_LENGTH).unwrap_or(0) as usize;
        let name_ptr = usz(IMAGE_NAME_BUFFER) as usize;
        let name = if name_ptr == 0 || name_len == 0 {
            if pid == 0 { "System Idle Process".to_string() } else { format!("Process {pid}") }
        } else {
            // The name points into the buffer; whole code units only, as the length counts bytes.
            let len = name_len / 2 * 2;
            let start = name_ptr.wrapping_sub(self.base);
            if name_ptr >= self.base && start.checked_add(len).is_some_and(|end| end <= b.len()) {
                utf16_lossy(&b[start..start + len])
            } else {
                format!("Process {pid}")
            }
        };
        let threads = u32f(NUMBER_OF_THREADS);
        // Sums saturate: counters near the top of their range (a broken record) do not wrap.
        let pos = |o| i64f(o).max(0) as u64;
        let cpu_time = pos(USER_TIME).saturating_add(pos(KERNEL_TIME));
        let other = pos(OTHER_TRANSFER_COUNT) / 2;
        let read = pos(READ_TRANSFER_COUNT).saturating_add(other);
        let write = pos(WRITE_TRANSFER_COUNT).saturating_add(other);
        let rec = ProcessRecord {
            pid,
            parent_pid: usz(INHERITED_FROM_UNIQUE_PROCESS_ID) as u32,
            name,
            threads,
            handles: u32f(HANDLE_COUNT),
            session_id: u32f(SESSION_ID),
            base_priority: u32f(BASE_PRIORITY) as i32,
            create_time: i64f(CREATE_TIME),
            cpu_time,
            read,
            write,
            peak_working_set: usz(PEAK_WORKING_SET_SIZE),
            page_faults: u32f(PAGE_FAULT_COUNT),
            private_working_set: i64f(WORKING_SET_PRIVATE_SIZE).max(0) as u64,
            working_set: usz(WORKING_SET_SIZE),
            commit: usz(PAGEFILE_USAGE),
            suspended: pid > 4 && all_threads_suspended(b, at + RECORD, threads as usize),
        };
        Some((rec, u32f(NEXT_ENTRY_OFFSET)))
    }
}

impl Iterator for Records<'_> {
    type Item = ProcessRecord;

    fn next(&mut self) -> Option<ProcessRecord> {
        let at = self.offset.take()?;
        self.seen += 1;
        if self.seen > MAX_RECORDS {
            return None;
        }
        let (rec, next) = self.read(at)?;
        if next != 0 {
            self.offset = Some(at + next as usize);
        }
        Some(rec)
    }
}

#[cfg(test)]
mod props;

#[cfg(test)]
pub(crate) mod tests;
