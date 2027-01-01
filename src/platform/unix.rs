//! What Linux and macOS share: libc local time, host name and effective uid, and spawning
//! helper programs without leaving zombies.

use std::path::PathBuf;
use std::process::{Command, Stdio};

/// Local wall-clock time as (year, month, day, hour, minute, second), via `localtime_r`.
pub fn local_time() -> (u16, u16, u16, u16, u16, u16) {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let now = secs as libc::time_t;
    // SAFETY: an all-zero `tm` is valid; localtime_r only reads `now` and writes `tm`.
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    if unsafe { libc::localtime_r(&now, &mut tm) }.is_null() {
        return (1970, 1, 1, ((secs / 3600) % 24) as u16, ((secs / 60) % 60) as u16, (secs % 60) as u16);
    }
    ((tm.tm_year + 1900) as u16, (tm.tm_mon + 1) as u16, tm.tm_mday as u16, tm.tm_hour as u16, tm.tm_min as u16, tm.tm_sec.min(59) as u16)
}

/// [`local_time`] at `unix` seconds since 1970, with the summer time of that day; `None` for a time
/// that has none.
pub fn local_time_at(unix: i64) -> Option<(u16, u16, u16, u16, u16, u16)> {
    let t = libc::time_t::try_from(unix).ok()?;
    // SAFETY: as in [`local_time`].
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    if unsafe { libc::localtime_r(&t, &mut tm) }.is_null() {
        return None;
    }
    Some((u16::try_from(tm.tm_year.checked_add(1900)?).ok()?, (tm.tm_mon + 1) as u16, tm.tm_mday as u16, tm.tm_hour as u16, tm.tm_min as u16, tm.tm_sec.min(59) as u16))
}

/// The host name from `gethostname` alone, never from the environment.
pub fn system_hostname() -> Option<String> {
    let mut buf = [0u8; 256];
    // SAFETY: the buffer is valid for its length; the name is NUL-terminated when it fits.
    let rc = unsafe { libc::gethostname(buf.as_mut_ptr().cast(), buf.len()) };
    let name = (rc == 0).then(|| {
        let end = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
        String::from_utf8_lossy(&buf[..end]).trim().to_string()
    });
    name.filter(|n| !n.is_empty())
}

/// The host name from `gethostname`, else `$HOSTNAME`.
pub fn hostname() -> Option<String> {
    system_hostname().or_else(|| std::env::var("HOSTNAME").ok().filter(|v| !v.trim().is_empty()))
}

/// True when running as root (effective uid 0).
pub fn is_elevated() -> bool {
    // SAFETY: geteuid has no preconditions and cannot fail.
    unsafe { libc::geteuid() == 0 }
}

/// No console windows to hide off Windows.
pub fn hide_console(_cmd: &mut Command) {}

/// Starts `cmd` with null stdio and reaps it on a background thread.
pub(super) fn spawn_reaped(cmd: &mut Command) -> Result<(), String> {
    let program = cmd.get_program().to_string_lossy().into_owned();
    let mut child = cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().map_err(|e| format!("could not start {program}: {e}"))?;
    std::thread::spawn(move || child.wait());
    Ok(())
}

/// `$HOME` when it is absolute, else the home directory in the passwd entry of the effective uid.
pub fn home() -> Option<PathBuf> {
    std::env::var_os("HOME").map(PathBuf::from).filter(|h| h.is_absolute()).or_else(passwd_home)
}

/// The account of the real uid: its name and home directory from the passwd entry (not from the
/// environment). `None` without an entry.
pub fn account() -> Option<(String, Option<String>)> {
    // SAFETY: getuid has no preconditions and cannot fail.
    passwd(|pw, buf, res| unsafe { libc::getpwuid_r(libc::getuid(), pw, buf.as_mut_ptr().cast(), buf.len(), res) })
}

/// The name and home directory of the account `name` (for the user `sudo` was started from).
pub fn account_named(name: &str) -> Option<(String, Option<String>)> {
    let c = std::ffi::CString::new(name).ok()?;
    // SAFETY: `c` is NUL-terminated; the buffers are valid for their length.
    passwd(|pw, buf, res| unsafe { libc::getpwnam_r(c.as_ptr(), pw, buf.as_mut_ptr().cast(), buf.len(), res) })
}

fn passwd(call: impl FnOnce(&mut libc::passwd, &mut [u8], &mut *mut libc::passwd) -> libc::c_int) -> Option<(String, Option<String>)> {
    let mut buf = vec![0u8; 16 * 1024];
    // SAFETY: an all-zero passwd is valid; the call fills it and `buf` and sets `res` on success.
    let mut pw: libc::passwd = unsafe { std::mem::zeroed() };
    let mut res: *mut libc::passwd = std::ptr::null_mut();
    if call(&mut pw, &mut buf, &mut res) != 0 || res.is_null() || pw.pw_name.is_null() {
        return None;
    }
    // SAFETY: pw_name and pw_dir point into `buf` and are NUL-terminated.
    let name = unsafe { std::ffi::CStr::from_ptr(pw.pw_name) }.to_string_lossy().into_owned();
    let dir = (!pw.pw_dir.is_null()).then(|| unsafe { std::ffi::CStr::from_ptr(pw.pw_dir) }.to_string_lossy().into_owned());
    Some((name, dir)).filter(|(n, _)| !n.is_empty())
}

fn passwd_home() -> Option<PathBuf> {
    use std::os::unix::ffi::OsStrExt;
    let mut buf = vec![0u8; 16 * 1024];
    // SAFETY: an all-zero passwd is valid; getpwuid_r writes into `pw` and `buf` (valid for its
    // length) and sets `res` to `&pw` on success.
    let mut pw: libc::passwd = unsafe { std::mem::zeroed() };
    let mut res: *mut libc::passwd = std::ptr::null_mut();
    let rc = unsafe { libc::getpwuid_r(libc::geteuid(), &mut pw, buf.as_mut_ptr().cast(), buf.len(), &mut res) };
    if rc != 0 || res.is_null() || pw.pw_dir.is_null() {
        return None;
    }
    // SAFETY: pw_dir points into `buf` and is NUL-terminated.
    let dir = unsafe { std::ffi::CStr::from_ptr(pw.pw_dir) };
    Some(PathBuf::from(std::ffi::OsStr::from_bytes(dir.to_bytes()))).filter(|h| h.is_absolute())
}

/// Last resort without any home: `<temp>/<name>-<uid>`, created 0700 and used only when it is a
/// real directory we own that no one else can open; else a fresh `<temp>/<name>-<uid>-<pid>`.
/// Never a shared folder another user could have prepared.
pub fn private_temp(name: &str) -> PathBuf {
    use std::os::unix::fs::{DirBuilderExt, MetadataExt};
    // SAFETY: geteuid has no preconditions and cannot fail.
    let uid = unsafe { libc::geteuid() };
    let make = |p: &std::path::Path| std::fs::DirBuilder::new().mode(0o700).create(p);
    let ours = |p: &std::path::Path| std::fs::symlink_metadata(p).is_ok_and(|m| m.is_dir() && m.uid() == uid && m.mode() & 0o077 == 0);
    let shared = std::env::temp_dir().join(format!("{name}-{uid}"));
    let _ = make(&shared);
    if ours(&shared) {
        return shared;
    }
    let own = std::env::temp_dir().join(format!("{name}-{uid}-{}", std::process::id()));
    let _ = make(&own);
    own
}
