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

/// `errSecDuplicateItem`: the entry is there already, so it is updated.
#[cfg(any(target_os = "macos", test))]
pub const DUPLICATE_ITEM: i32 = -25299;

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
/// its message decides, in English because of `LC_ALL=C`. An unknown message is [`KeyError::Failed`].
#[cfg(any(target_os = "linux", test))]
pub fn secret_tool(code: Option<i32>, messages: &[u8]) -> KeyError {
    let text = String::from_utf8_lossy(messages).to_ascii_lowercase();
    let says = |words: &[&str]| words.iter().any(|w| text.contains(w));
    // Of GLib, dbus-daemon and dbus-broker, when there is no session bus or nothing on it that keeps
    // secrets.
    if says(&["was not provided by any .service files", "not activatable", "autolaunch", "dbus-launch", "could not connect", "org.freedesktop.secrets exited", "could not activate remote peer"]) {
        KeyError::NoStore
    } else if says(&["locked"]) {
        KeyError::Refused
    } else {
        KeyError::Failed(code.unwrap_or(-1))
    }
}

/// Whether `secret-tool search` found an entry. It ends with 0 also when there is none, and prints the
/// entry (`[/path]`, `label = ...`) also when it is locked.
#[cfg(any(target_os = "linux", test))]
pub fn found(code: Option<i32>, output: &[u8], messages: &[u8]) -> Result<bool, KeyError> {
    match code {
        Some(0) => Ok(output.iter().any(|b| !b.is_ascii_whitespace())),
        _ => Err(secret_tool(code, messages)),
    }
}
