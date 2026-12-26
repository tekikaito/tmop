//! The system calls of the devices source: the present devices of every class, their status and
//! names. Reading only. Nothing here decides anything ([`super::report`]), except that names are
//! asked for only where a device has a problem.

use super::{problem_of, DevStatus, Raw, RawDevice, MAX_DEVICES};
use crate::pro::winutil::from_wide;
use windows::core::{GUID, PCWSTR};
use windows::Win32::Devices::DeviceAndDriverInstallation::{
    CM_Get_DevNode_Status, SetupDiDestroyDeviceInfoList, SetupDiEnumDeviceInfo, SetupDiGetClassDescriptionW, SetupDiGetClassDevsW, SetupDiGetDeviceRegistryPropertyW, CM_DEVNODE_STATUS_FLAGS, CM_PROB, CR_SUCCESS,
    DIGCF_ALLCLASSES, DIGCF_PRESENT, HDEVINFO, SETUP_DI_REGISTRY_PROPERTY, SPDRP_CLASS, SPDRP_DEVICEDESC, SPDRP_FRIENDLYNAME, SP_DEVINFO_DATA,
};
use windows::Win32::Foundation::{ERROR_NO_MORE_ITEMS, WIN32_ERROR};

/// A device information set, destroyed when dropped.
struct Set(HDEVINFO);

impl Drop for Set {
    fn drop(&mut self) {
        // SAFETY: the set came from SetupDiGetClassDevsW and is destroyed once, here.
        let _ = unsafe { SetupDiDestroyDeviceInfoList(self.0) };
    }
}

/// The Win32 error code of a `windows` error.
fn code(e: &windows::core::Error) -> u32 {
    WIN32_ERROR::from_error(e).map_or(e.code().0 as u32, |w| w.0)
}

pub fn read() -> Result<Raw, u32> {
    // SAFETY: no class, enumerator or window; the returned set is owned by `Set`.
    let set = Set(unsafe { SetupDiGetClassDevsW(None, PCWSTR::null(), None, DIGCF_ALLCLASSES | DIGCF_PRESENT) }.map_err(|e| code(&e))?);
    let mut raw = Raw::default();
    for index in 0u32.. {
        let mut info = SP_DEVINFO_DATA { cbSize: std::mem::size_of::<SP_DEVINFO_DATA>() as u32, ..Default::default() };
        // SAFETY: `info` is writable and holds its size, as the call requires.
        if let Err(e) = unsafe { SetupDiEnumDeviceInfo(set.0, index, &mut info) } {
            let c = code(&e);
            raw.stopped = (c != ERROR_NO_MORE_ITEMS.0).then_some(c);
            break;
        }
        if raw.devices.len() >= MAX_DEVICES {
            raw.capped = true;
            break;
        }
        let (mut status, mut problem) = (CM_DEVNODE_STATUS_FLAGS(0), CM_PROB(0));
        // SAFETY: both outputs are writable; the device instance is the one just listed.
        let r = unsafe { CM_Get_DevNode_Status(&mut status, &mut problem, info.DevInst, 0) };
        let status = if r == CR_SUCCESS { DevStatus::Read { status: status.0, problem: problem.0 } } else { DevStatus::Failed(r.0) };
        let mut d = RawDevice { status, ..RawDevice::default() };
        if problem_of(status).is_some() {
            d.friendly = property(&set, &info, SPDRP_FRIENDLYNAME);
            d.description = property(&set, &info, SPDRP_DEVICEDESC);
            d.class = class(&info.ClassGuid).unwrap_or_else(|| super::decode_string(&property(&set, &info, SPDRP_CLASS)));
        }
        raw.devices.push(d);
    }
    Ok(raw)
}

/// A string property's bytes; empty when the device has none.
fn property(set: &Set, info: &SP_DEVINFO_DATA, which: SETUP_DI_REGISTRY_PROPERTY) -> Vec<u8> {
    let mut buf = vec![0u8; 1024];
    for _ in 0..2 {
        let mut needed = 0u32;
        // SAFETY: the buffer is writable for its length; `needed` receives the property's size.
        let ok = unsafe { SetupDiGetDeviceRegistryPropertyW(set.0, info, which, None, Some(&mut buf), Some(&mut needed)) }.is_ok();
        let needed = needed as usize;
        if ok {
            buf.truncate(needed);
            return buf;
        }
        if needed <= buf.len() || needed > 64 * 1024 {
            break;
        }
        buf.resize(needed, 0);
    }
    Vec::new()
}

/// The class's description in the system's language ("Network adapters").
fn class(guid: &GUID) -> Option<String> {
    let mut buf = [0u16; 256];
    // SAFETY: the buffer is writable for its length.
    unsafe { SetupDiGetClassDescriptionW(guid, &mut buf, None) }.ok()?;
    Some(from_wide(&buf)).filter(|s| !s.trim().is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::findings::SourceState;

    /// The real calls list the present devices as the user running the tests. Nothing they return
    /// is printed or kept.
    #[test]
    fn the_live_read_lists_devices() {
        let raw = read().unwrap_or_else(|c| panic!("the devices could not be read: {}", super::super::reason(c)));
        assert!(!raw.devices.is_empty() && raw.stopped.is_none());
        let r = super::super::report(Ok(raw), 0);
        assert!(r.state == SourceState::Readable && r.examined > r.skipped);
    }

    #[test]
    fn the_constants_are_windows_own() {
        use windows::Win32::Devices::DeviceAndDriverInstallation as d;
        assert_eq!(super::super::DN_HAS_PROBLEM, d::DN_HAS_PROBLEM.0);
        assert_eq!(super::super::CR_NO_SUCH_DEVNODE, d::CR_NO_SUCH_DEVNODE.0);
        assert_eq!(super::super::NOT_CONNECTED, d::CM_PROB_PHANTOM.0);
        for (code, windows) in [(10, d::CM_PROB_FAILED_START), (22, d::CM_PROB_DISABLED), (28, d::CM_PROB_FAILED_INSTALL), (43, d::CM_PROB_FAILED_POST_START), (57, d::CM_PROB_GUEST_ASSIGNMENT_FAILED)] {
            assert_eq!(windows.0, code);
        }
    }
}
