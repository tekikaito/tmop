//! The languages of the system's user interface: for the choice of fonts (#397) and of TMOP's own language (#398).

#[cfg(any(test, not(any(windows, target_os = "macos"))))]
use super::xdg::Env;

/// The language tags of a Unix environment: the list in `LANGUAGE`, then the locale of messages
/// (the first of `LC_ALL`, `LC_MESSAGES` and `LANG` that is set).
#[cfg(any(test, not(any(windows, target_os = "macos"))))]
fn env_tags(env: Env) -> Vec<String> {
    let get = |k: &str| env(k).map(|v| v.to_string_lossy().into_owned()).filter(|v| !v.is_empty());
    let mut out: Vec<String> = get("LANGUAGE").map(|l| l.split(':').filter(|t| !t.is_empty()).map(str::to_string).collect()).unwrap_or_default();
    out.extend(["LC_ALL", "LC_MESSAGES", "LANG"].into_iter().find_map(get));
    out
}

/// The languages of this system's user interface, the most wanted first.
pub fn preferred() -> Vec<String> {
    #[cfg(windows)]
    {
        windows_tags()
    }
    #[cfg(target_os = "macos")]
    {
        objc2_foundation::NSLocale::preferredLanguages().to_vec().iter().map(|s| s.to_string()).collect()
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        env_tags(&|k: &str| std::env::var_os(k))
    }
}

#[cfg(windows)]
fn windows_tags() -> Vec<String> {
    use windows::core::PWSTR;
    use windows::Win32::Globalization::{GetUserPreferredUILanguages, MUI_LANGUAGE_NAME};
    let (mut count, mut len) = (0u32, 0u32);
    // SAFETY: the first call has no buffer and only gives the length; the second gets a buffer of
    // that length and writes no more than that.
    unsafe {
        if GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &mut count, None, &mut len).is_err() {
            return Vec::new();
        }
        let mut buf = vec![0u16; len as usize];
        if GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &mut count, Some(PWSTR(buf.as_mut_ptr())), &mut len).is_err() {
            return Vec::new();
        }
        buf.split(|u| *u == 0).filter(|t| !t.is_empty()).map(String::from_utf16_lossy).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsString;

    #[test]
    fn languages_of_the_environment() {
        let tags = |vars: &[(&str, &str)]| env_tags(&|k: &str| vars.iter().find(|v| v.0 == k).map(|v| OsString::from(v.1)));
        assert_eq!(tags(&[("LANGUAGE", "ja:zh_TW::en"), ("LANG", "de_DE.UTF-8")]), ["ja", "zh_TW", "en", "de_DE.UTF-8"]);
        assert_eq!(tags(&[("LC_ALL", "ko_KR.UTF-8"), ("LC_MESSAGES", "ja_JP"), ("LANG", "zh_CN")]), ["ko_KR.UTF-8"]);
        assert_eq!(tags(&[("LC_ALL", ""), ("LC_MESSAGES", "ja_JP"), ("LANG", "zh_CN")]), ["ja_JP"]);
        assert_eq!(tags(&[("LANG", "zh_CN.UTF-8")]), ["zh_CN.UTF-8"]);
        assert!(tags(&[]).is_empty());
    }
}
