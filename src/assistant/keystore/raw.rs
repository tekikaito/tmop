//! What the raw results of the three systems mean (rule 174). Pure, so it is tested on every system.

use super::KeyError;

/// A Win32 error of `CredReadW`, `CredWriteW` or `CredDeleteW`; `None` is "there is no such entry".
/// The numbers are from winerror.h.
#[cfg(any(windows, test))]
pub fn windows(code: u32) -> Option<KeyError> {
    Some(match code {
        // ERROR_NOT_FOUND
        1168 => return None,
        // ERROR_NO_SUCH_LOGON_SESSION: this kind of session (some services and remote sign-ins) has no store.
        1312 => KeyError::NoStore,
        // ERROR_ACCESS_DENIED, ERROR_CANCELLED
        5 | 1223 => KeyError::Refused,
        other => KeyError::Failed(other as i32),
    })
}

/// The HRESULT the `windows` crate makes of the last error. A Win32 error is in its low half, with 0x8007
/// in the high one. Some errors of the Credential Manager are HRESULTs from the start (0x80090005, bad
/// data): their low half means something else, so they are kept whole.
#[cfg(any(windows, test))]
pub fn hresult(code: i32) -> Option<KeyError> {
    match code as u32 {
        win32 if win32 >> 16 == 0x8007 => windows(win32 & 0xFFFF),
        _ => Some(KeyError::Failed(code)),
    }
}

/// `errSecDuplicateItem`.
#[cfg(any(target_os = "macos", test))]
pub const DUPLICATE_ITEM: i32 = -25299;

/// Removes every entry, and says whether there was one. `delete` is one `SecItemDelete`, which removes one entry, although the person can
/// have more keychains with one each. An end is set for a keychain that says "removed" for ever.
#[cfg(any(target_os = "macos", test))]
pub fn delete_all(mut delete: impl FnMut() -> i32) -> Result<bool, KeyError> {
    for removed in 0..50 {
        match delete() {
            0 => {}
            status => return keychain(status).map_or(Ok(removed > 0), Err),
        }
    }
    Err(KeyError::Failed(0))
}

/// Leaves one entry, the new one. Again when somebody else added one between the two steps. When the new one
/// is not there at the end, the error says whether an earlier one is lost.
#[cfg(any(target_os = "macos", test))]
pub fn replace(mut delete: impl FnMut() -> i32, mut add: impl FnMut() -> i32) -> Result<(), KeyError> {
    let mut gone = false;
    let mut error = KeyError::Failed(DUPLICATE_ITEM);
    for _ in 0..3 {
        match delete_all(&mut delete) {
            Ok(removed) => gone |= removed,
            Err(e) => {
                error = e;
                break;
            }
        }
        match add() {
            0 => return Ok(()),
            DUPLICATE_ITEM => {}
            status => {
                error = keychain(status).unwrap_or(KeyError::Failed(status));
                break;
            }
        }
    }
    Err(if gone { KeyError::OldKeyGone } else { error })
}

/// An OSStatus of the `SecItem` functions other than success; `None` is "there is no such entry". The
/// numbers are from SecBase.h.
#[cfg(any(target_os = "macos", test))]
pub fn keychain(status: i32) -> Option<KeyError> {
    Some(match status {
        // errSecItemNotFound
        -25300 => return None,
        // errSecNotAvailable, errSecNoSuchKeychain, errSecNoDefaultKeychain
        -25291 | -25294 | -25307 => KeyError::NoStore,
        // errSecUserCanceled, errSecAuthFailed, errSecInteractionNotAllowed, errSecInteractionRequired,
        // errSecNoAccessForItem
        -128 | -25293 | -25308 | -25315 | -25243 => KeyError::Refused,
        other => KeyError::Failed(other),
    })
}

/// Why `secret-tool` ended with something other than 0 (`None`: a signal). It uses 1 for everything, so
/// its message decides. `LC_ALL=C` makes its own messages English; a text of the service comes from
/// another process, in its language. An unknown message is [`KeyError::Failed`], which does not lead to memory
/// in place of the store. Neither does a service that is installed and did not start.
///
/// [`KeyError::NoStore`] means "not reachable now" and no more: a service that a person has to start by hand,
/// and that is not started, gives the same message as none.
#[cfg(any(target_os = "linux", test))]
pub fn secret_tool(code: Option<i32>, messages: &[u8]) -> KeyError {
    let text = String::from_utf8_lossy(messages).to_ascii_lowercase();
    let says = |words: &[&str]| words.iter().any(|w| text.contains(w));
    // Of GLib, dbus-daemon and dbus-broker, when there is no session bus or nothing on it that keeps
    // secrets.
    if says(&["was not provided by any .service files", "not activatable", "autolaunch", "without a machine-id", "dbus-launch", "could not connect: no such file"]) {
        KeyError::NoStore
    } else if says(&["locked"]) {
        KeyError::Refused
    } else {
        KeyError::Failed(code.unwrap_or(-1))
    }
}

/// Why an entry that is there was not read, or not removed: what `lookup` or `clear` said. With no message
/// of `secret-tool` it is locked, and the person did not unlock it.
#[cfg(any(target_os = "linux", test))]
pub fn still_there(code: Option<i32>, messages: &[u8]) -> KeyError {
    let text = String::from_utf8_lossy(messages);
    if text.contains("does not contain a textual password") {
        KeyError::Unreadable
    } else if matches!(code, Some(0 | 1)) && !text.contains("secret-tool: ") {
        KeyError::Refused
    } else {
        secret_tool(code, messages)
    }
}

/// Whether `secret-tool search` found an entry. It ends with 0 also when there is none. It prints the path,
/// the label and the dates of one, also when that is locked, and `secret = ` with the key when it is not.
/// So the output is only looked at for being empty, and nothing of it is kept.
#[cfg(any(target_os = "linux", test))]
pub fn found(code: Option<i32>, output: &[u8], messages: &[u8]) -> Result<bool, KeyError> {
    match code {
        Some(0) => Ok(output.iter().any(|b| !b.is_ascii_whitespace())),
        _ => Err(secret_tool(code, messages)),
    }
}
