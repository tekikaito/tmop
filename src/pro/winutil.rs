//! Small Win32 helpers shared by the inventory back ends (registry access, strings).

use windows::core::PCWSTR;
use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Registry::{
    RegCloseKey, RegEnumKeyExW, RegEnumValueW, RegOpenKeyExW, RegQueryValueExW, HKEY, KEY_READ, KEY_WOW64_32KEY, KEY_WOW64_64KEY, REG_BINARY, REG_DWORD,
    REG_EXPAND_SZ, REG_QWORD, REG_SAM_FLAGS, REG_SZ, REG_VALUE_TYPE,
};

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn from_wide(buf: &[u16]) -> String {
    let end = buf.iter().position(|c| *c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

/// The Win32 error code of a `windows` error; the whole HRESULT when it holds none.
pub fn win32_code(e: &windows::core::Error) -> u32 {
    windows::Win32::Foundation::WIN32_ERROR::from_error(e).map_or(e.code().0 as u32, |w| w.0)
}

/// Registry view to open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    Default,
    Wow64_64,
    Wow64_32,
}

/// An open registry key, closed on drop.
pub struct Key(HKEY);

impl Key {
    pub fn open(root: HKEY, path: &str, view: View) -> Option<Key> {
        let w = wide(path);
        let mut sam: REG_SAM_FLAGS = KEY_READ;
        match view {
            View::Default => {}
            View::Wow64_64 => sam |= KEY_WOW64_64KEY,
            View::Wow64_32 => sam |= KEY_WOW64_32KEY,
        }
        let mut h = HKEY::default();
        // SAFETY: valid NUL-terminated path; `h` receives the handle.
        let st = unsafe { RegOpenKeyExW(root, PCWSTR(w.as_ptr()), None, sam, &mut h) };
        (st == ERROR_SUCCESS).then_some(Key(h))
    }

    /// The raw handle, for COM calls that take an open key. Valid while `self` lives.
    pub fn raw(&self) -> HKEY {
        self.0
    }

    pub fn subkey(&self, name: &str) -> Option<Key> {
        let w = wide(name);
        let mut h = HKEY::default();
        // SAFETY: as above, relative to an open key.
        let st = unsafe { RegOpenKeyExW(self.0, PCWSTR(w.as_ptr()), None, KEY_READ, &mut h) };
        (st == ERROR_SUCCESS).then_some(Key(h))
    }

    /// Names of all subkeys.
    pub fn subkeys(&self) -> Vec<String> {
        let mut out = Vec::new();
        let mut i = 0u32;
        loop {
            let mut buf = [0u16; 512];
            let mut len = buf.len() as u32;
            // SAFETY: buffer and length describe valid writable memory.
            let st = unsafe { RegEnumKeyExW(self.0, i, Some(windows::core::PWSTR(buf.as_mut_ptr())), &mut len, None, None, None, None) };
            if st != ERROR_SUCCESS {
                break;
            }
            out.push(String::from_utf16_lossy(&buf[..len as usize]));
            i += 1;
        }
        out
    }

    /// All values as (name, decoded value). Binary values are returned as raw bytes.
    pub fn values(&self) -> Vec<(String, Value)> {
        let mut out = Vec::new();
        let mut i = 0u32;
        loop {
            let mut name = [0u16; 512];
            let mut name_len = name.len() as u32;
            let mut ty = 0u32;
            let mut data = vec![0u8; 4096];
            let mut data_len = data.len() as u32;
            // SAFETY: all buffers are valid for the lengths passed.
            let st = unsafe {
                RegEnumValueW(self.0, i, Some(windows::core::PWSTR(name.as_mut_ptr())), &mut name_len, None, Some(&mut ty), Some(data.as_mut_ptr()), Some(&mut data_len))
            };
            if st != ERROR_SUCCESS {
                break;
            }
            data.truncate(data_len as usize);
            out.push((String::from_utf16_lossy(&name[..name_len as usize]), decode(REG_VALUE_TYPE(ty), data)));
            i += 1;
        }
        out
    }

    pub fn value(&self, name: &str) -> Option<Value> {
        let (ty, data) = self.raw_value(name)?;
        Some(decode(REG_VALUE_TYPE(ty), data))
    }

    /// The value `name` as `RegQueryValueExW` returned it: its type (`REG_*`) and its data.
    pub fn raw_value(&self, name: &str) -> Option<(u32, Vec<u8>)> {
        let w = wide(name);
        let mut ty = REG_VALUE_TYPE(0);
        let mut len = 0u32;
        // SAFETY: first call only queries the size.
        let st = unsafe { RegQueryValueExW(self.0, PCWSTR(w.as_ptr()), None, Some(&mut ty), None, Some(&mut len)) };
        if st != ERROR_SUCCESS || len > 1 << 20 {
            return None;
        }
        let mut data = vec![0u8; len as usize + 2];
        let mut len2 = len;
        // SAFETY: buffer is at least `len` bytes.
        let st = unsafe { RegQueryValueExW(self.0, PCWSTR(w.as_ptr()), None, Some(&mut ty), Some(data.as_mut_ptr()), Some(&mut len2)) };
        if st != ERROR_SUCCESS {
            return None;
        }
        data.truncate(len2 as usize);
        Some((ty.0, data))
    }

    pub fn string(&self, name: &str) -> Option<String> {
        match self.value(name)? {
            Value::Str(s) => Some(s).filter(|s| !s.is_empty()),
            Value::U32(v) => Some(v.to_string()),
            Value::U64(v) => Some(v.to_string()),
            Value::Bytes(_) => None,
        }
    }

    pub fn u32(&self, name: &str) -> Option<u32> {
        match self.value(name)? {
            Value::U32(v) => Some(v),
            Value::U64(v) => Some(v as u32),
            Value::Str(s) => s.trim().parse().ok(),
            Value::Bytes(_) => None,
        }
    }
}

/// Writes the REG_BINARY value `name` of `root\path` (the key is created when missing), in the
/// default view. The error carries the system's message ("Access is denied." and the like).
pub fn set_binary(root: HKEY, path: &str, name: &str, data: &[u8]) -> Result<(), String> {
    use windows::Win32::System::Registry::{RegCreateKeyExW, RegSetValueExW, KEY_SET_VALUE, REG_OPTION_NON_VOLATILE};
    let (wp, wn) = (wide(path), wide(name));
    let mut h = HKEY::default();
    // SAFETY: valid NUL-terminated path; `h` receives the handle, closed by `Key` on drop.
    unsafe { RegCreateKeyExW(root, PCWSTR(wp.as_ptr()), None, PCWSTR::null(), REG_OPTION_NON_VOLATILE, KEY_SET_VALUE, None, &mut h, None) }.ok().map_err(|e| format!("could not open {path}: {}", e.message()))?;
    let key = Key(h);
    // SAFETY: an open key, a NUL-terminated name and a byte slice.
    unsafe { RegSetValueExW(key.0, PCWSTR(wn.as_ptr()), None, REG_BINARY, Some(data)) }.ok().map_err(|e| format!("could not write {name} in {path}: {}", e.message()))
}

/// Deletes the value `name` of `root\path` (tests only: TMOP itself never deletes values).
#[cfg(test)]
pub fn delete_value(root: HKEY, path: &str, name: &str) -> Result<(), String> {
    use windows::Win32::System::Registry::RegDeleteKeyValueW;
    let (wp, wn) = (wide(path), wide(name));
    // SAFETY: NUL-terminated path and name.
    unsafe { RegDeleteKeyValueW(root, PCWSTR(wp.as_ptr()), PCWSTR(wn.as_ptr())) }.ok().map_err(|e| e.message())
}

impl Drop for Key {
    fn drop(&mut self) {
        // SAFETY: the key was opened by RegOpenKeyExW.
        unsafe {
            let _ = RegCloseKey(self.0);
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Str(String),
    U32(u32),
    U64(u64),
    Bytes(Vec<u8>),
}

fn decode(ty: REG_VALUE_TYPE, data: Vec<u8>) -> Value {
    match ty {
        REG_SZ | REG_EXPAND_SZ => {
            let u: Vec<u16> = data.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
            let s = from_wide(&u);
            if ty == REG_EXPAND_SZ {
                Value::Str(expand_env(&s))
            } else {
                Value::Str(s)
            }
        }
        REG_DWORD if data.len() >= 4 => Value::U32(u32::from_le_bytes([data[0], data[1], data[2], data[3]])),
        REG_QWORD if data.len() >= 8 => Value::U64(u64::from_le_bytes(data[..8].try_into().unwrap_or([0; 8]))),
        REG_BINARY => Value::Bytes(data),
        _ => Value::Bytes(data),
    }
}

/// Path of a known folder (`FOLDERID_*`).
pub fn known_folder(id: &windows::core::GUID) -> Option<std::path::PathBuf> {
    use windows::Win32::UI::Shell::{SHGetKnownFolderPath, KF_FLAG_DEFAULT};
    // SAFETY: the returned string is copied and then freed with CoTaskMemFree.
    unsafe {
        let p = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).ok()?;
        let s = p.to_string().ok();
        windows::Win32::System::Com::CoTaskMemFree(Some(p.0 as *const _));
        s.map(std::path::PathBuf::from)
    }
}

/// The 8.3 short form of an existing path (`GetShortPathNameW`); `None` when it does not exist.
pub fn short_path(p: &std::path::Path) -> Option<std::path::PathBuf> {
    use windows::Win32::Storage::FileSystem::GetShortPathNameW;
    let w = wide(&p.to_string_lossy());
    let mut buf = vec![0u16; 1024];
    // SAFETY: NUL-terminated input, output buffer sized as passed.
    let n = unsafe { GetShortPathNameW(PCWSTR(w.as_ptr()), Some(&mut buf)) } as usize;
    (n > 0 && n < buf.len()).then(|| std::path::PathBuf::from(String::from_utf16_lossy(&buf[..n])))
}

/// Expands 8.3 short names (`GetLongPathNameW`); `None` when the path does not exist.
pub fn long_path(p: &std::path::Path) -> Option<std::path::PathBuf> {
    use windows::Win32::Storage::FileSystem::GetLongPathNameW;
    let w = wide(&p.to_string_lossy());
    let mut buf = vec![0u16; 1024];
    // SAFETY: NUL-terminated input, output buffer sized as passed.
    let n = unsafe { GetLongPathNameW(PCWSTR(w.as_ptr()), Some(&mut buf)) } as usize;
    (n > 0 && n < buf.len()).then(|| std::path::PathBuf::from(String::from_utf16_lossy(&buf[..n])))
}

pub use super::expand_env;

/// Test helper: a directory junction `link` -> `target` (needs no privilege, unlike a symlink).
#[cfg(test)]
pub(crate) fn make_junction(link: &std::path::Path, target: &std::path::Path) -> bool {
    std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(link)
        .arg(target)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
        && std::fs::symlink_metadata(link).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::System::Registry::HKEY_LOCAL_MACHINE;

    #[test]
    fn a_windows_error_gives_its_win32_code() {
        use windows::Win32::Foundation::{ERROR_ACCESS_DENIED, E_UNEXPECTED};
        assert_eq!(win32_code(&ERROR_ACCESS_DENIED.into()), 5);
        assert_eq!(win32_code(&E_UNEXPECTED.into()), 0x8000_ffff);
    }

    #[test]
    fn reads_current_version() {
        let k = Key::open(HKEY_LOCAL_MACHINE, r"SOFTWARE\Microsoft\Windows NT\CurrentVersion", View::Default).expect("open CurrentVersion");
        assert!(k.string("CurrentBuild").is_some());
        assert!(!k.subkeys().is_empty() || !k.values().is_empty());
    }
}
