//! The system calls of the drive health source: each physical drive's description and, for an NVMe
//! drive, its health log. Reading only, without read or write access to the drive
//! ([`crate::metrics::drive_temp::win::ask`]). Nothing here decides anything ([`super::ask_all`],
//! [`super::report`]).

use super::{ask_all, drive_numbers, RawDrive};
use crate::metrics::drive_temp::win::ask;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{GetLastError, ERROR_INSUFFICIENT_BUFFER};
use windows::Win32::Storage::FileSystem::QueryDosDeviceW;

/// The answer to `input` from drive `n`, at most `size` bytes.
fn answer(n: u32, input: &[u8], size: usize) -> Result<Vec<u8>, u32> {
    let mut buf = vec![0u64; size.div_ceil(8)];
    let len = ask(n, input, &mut buf)?;
    let mut bytes: Vec<u8> = buf.iter().flat_map(|w| w.to_ne_bytes()).collect();
    bytes.truncate(len);
    Ok(bytes)
}

/// The names Windows has for devices, each with a NUL after it, or the error code.
fn names() -> Result<Vec<u16>, u32> {
    let mut buf = vec![0u16; 64 * 1024];
    loop {
        // SAFETY: the buffer is writable for its length; no name asks for the list of all.
        let len = unsafe { QueryDosDeviceW(PCWSTR::null(), Some(&mut buf)) } as usize;
        if len > 0 {
            buf.truncate(len);
            return Ok(buf);
        }
        // SAFETY: no arguments; directly after the failed call.
        let error = unsafe { GetLastError() };
        if error != ERROR_INSUFFICIENT_BUFFER || buf.len() >= 4 * 1024 * 1024 {
            return Err(error.0);
        }
        buf.resize(buf.len() * 2, 0);
    }
}

pub fn read() -> Result<Vec<RawDrive>, u32> {
    Ok(ask_all(&drive_numbers(&names()?), answer))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::findings::drives::{decode_descriptor, health_query, read_drive, report, Bus, LOG};
    use crate::findings::SourceState;
    use std::mem::{offset_of, size_of};
    use windows::Win32::Storage::FileSystem as fs;
    use windows::Win32::Storage::Nvme::{NVME_HEALTH_INFO_LOG, NVME_LOG_PAGE_HEALTH_INFO};
    use windows::Win32::System::Ioctl::*;

    /// The offsets and numbers the decoders use are those of the Windows headers.
    #[test]
    fn the_layouts_are_windows_own() {
        assert_eq!(size_of::<NVME_HEALTH_INFO_LOG>(), LOG);
        assert_eq!([offset_of!(NVME_HEALTH_INFO_LOG, CriticalWarning), offset_of!(NVME_HEALTH_INFO_LOG, AvailableSpare), offset_of!(NVME_HEALTH_INFO_LOG, AvailableSpareThreshold), offset_of!(NVME_HEALTH_INFO_LOG, PercentageUsed), offset_of!(NVME_HEALTH_INFO_LOG, MediaErrors), offset_of!(NVME_HEALTH_INFO_LOG, Temperature), offset_of!(NVME_HEALTH_INFO_LOG, DataUnitRead), offset_of!(NVME_HEALTH_INFO_LOG, ErrorInfoLogEntryCount)], [0, 3, 4, 5, 160, 1, 32, 176]);
        assert_eq!((offset_of!(STORAGE_DEVICE_DESCRIPTOR, ProductIdOffset), offset_of!(STORAGE_DEVICE_DESCRIPTOR, BusType)), (16, 28));
        type P = STORAGE_PROTOCOL_SPECIFIC_DATA;
        assert_eq!((size_of::<P>(), size_of::<STORAGE_PROTOCOL_DATA_DESCRIPTOR>(), offset_of!(STORAGE_PROTOCOL_DATA_DESCRIPTOR, ProtocolSpecificData)), (40, 48, 8));
        assert_eq!((offset_of!(P, ProtocolDataOffset), offset_of!(P, ProtocolDataLength)), (16, 20));
        assert_eq!((size_of::<STORAGE_PROPERTY_QUERY>(), offset_of!(STORAGE_PROPERTY_QUERY, AdditionalParameters)), (12, 8));
        let q = health_query();
        let field = |i: usize| u32::from_le_bytes(q[i * 4..i * 4 + 4].try_into().unwrap()) as i32;
        assert_eq!([field(0), field(1), field(2), field(3), field(4)], [StorageDeviceProtocolSpecificProperty.0, PropertyStandardQuery.0, ProtocolTypeNvme.0, NVMeDataTypeLogPage.0, NVME_LOG_PAGE_HEALTH_INFO.0]);
        assert_eq!([fs::BusTypeNvme.0, fs::BusTypeRAID.0, fs::BusTypeAta.0, fs::BusTypeSata.0, fs::BusTypeFileBackedVirtual.0], [17, 8, 3, 11, 15]);
    }

    /// The real calls: every drive found is read or has a reason, and what they return makes a
    /// report. Prints only counts, nothing that names a drive.
    #[test]
    fn the_live_read_reads_each_drive_or_says_why() {
        let raw = read().expect("the names of the devices");
        let nvme = raw.iter().filter(|d| d.descriptor.as_ref().ok().and_then(|b| decode_descriptor(b)).is_some_and(|d| d.bus == Bus::Nvme)).count();
        let read = raw.iter().filter(|d| matches!(read_drive(d), Ok(Some(_)))).count();
        println!("drives: {}, NVMe: {nvme}, health read: {read}, administrator: {}", raw.len(), crate::platform::is_elevated());
        let r = report(Ok(&raw), 0);
        match r.state {
            SourceState::Readable => assert_eq!(r.examined as usize, read),
            SourceState::NotReadable(why) => assert!(read == 0 && !why.is_empty()),
            SourceState::NotAvailable => panic!("Windows has this source"),
        }
    }
}
