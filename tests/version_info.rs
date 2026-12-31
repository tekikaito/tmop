//! TMOP.exe carries a version resource (build.rs): what Explorer shows under *Properties →
//! Details*, and the product name and version the code signing service checks (#436). Only MSVC
//! builds get the resource.
#![cfg(all(windows, target_env = "msvc"))]

use windows::core::PCWSTR;
use windows::Win32::Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW, VS_FIXEDFILEINFO};

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

/// The version resource of a file.
struct VersionInfo(Vec<u8>);

impl VersionInfo {
    fn of(path: &str) -> Self {
        let path = wide(path);
        // SAFETY: a null-terminated path; the size query says how large the buffer has to be.
        unsafe {
            let size = GetFileVersionInfoSizeW(PCWSTR(path.as_ptr()), None);
            assert!(size > 0, "no version resource");
            let mut data = vec![0u8; size as usize];
            GetFileVersionInfoW(PCWSTR(path.as_ptr()), None, size, data.as_mut_ptr().cast()).expect("read the version resource");
            Self(data)
        }
    }

    /// The value at `block`: where it starts and its length (characters for text, bytes else).
    fn value(&self, block: &str) -> (*const core::ffi::c_void, usize) {
        let q = wide(block);
        let mut ptr = std::ptr::null_mut();
        let mut len = 0u32;
        // SAFETY: the buffer holds a version resource; the pointer returned points into it.
        let found = unsafe { VerQueryValueW(self.0.as_ptr().cast(), PCWSTR(q.as_ptr()), &mut ptr, &mut len) };
        assert!(found.as_bool() && len > 0, "no {block} in the version resource");
        (ptr, len as usize)
    }

    fn string(&self, key: &str) -> String {
        let (ptr, len) = self.value(&format!(r"\StringFileInfo\040904b0\{key}"));
        // SAFETY: a text value of `len` characters inside the buffer of `self`.
        let s = unsafe { std::slice::from_raw_parts(ptr.cast::<u16>(), len) };
        String::from_utf16_lossy(s).trim_end_matches('\0').to_string()
    }

    fn fixed(&self) -> VS_FIXEDFILEINFO {
        let (ptr, len) = self.value(r"\");
        assert_eq!(len, std::mem::size_of::<VS_FIXEDFILEINFO>());
        // SAFETY: the root value is a VS_FIXEDFILEINFO, of the length checked above.
        unsafe { ptr.cast::<VS_FIXEDFILEINFO>().read_unaligned() }
    }
}

#[test]
fn the_exe_names_its_product_and_version() {
    let info = VersionInfo::of(env!("CARGO_BIN_EXE_TMOP"));
    let version = env!("CARGO_PKG_VERSION");
    for (key, expected) in [
        ("ProductName", "TMOP"),
        ("ProductVersion", version),
        ("FileVersion", version),
        ("FileDescription", "TMOP \u{2013} Task Manager OverPowered"),
        ("OriginalFilename", "TMOP.exe"),
        ("InternalName", "TMOP"),
        ("CompanyName", "tekikaito"),
        ("LegalCopyright", "Copyright (c) tekikaito"),
    ] {
        assert_eq!(info.string(key), expected, "{key}");
    }

    let number = |s: &str| s.parse::<u32>().unwrap();
    let ms = number(env!("CARGO_PKG_VERSION_MAJOR")) << 16 | number(env!("CARGO_PKG_VERSION_MINOR"));
    let ls = number(env!("CARGO_PKG_VERSION_PATCH")) << 16;
    let fixed = info.fixed();
    assert_eq!((fixed.dwFileVersionMS, fixed.dwFileVersionLS), (ms, ls));
    assert_eq!((fixed.dwProductVersionMS, fixed.dwProductVersionLS), (ms, ls));
}
