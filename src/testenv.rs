//! For tests that need something of the machine they run on (a Docker engine, an X server, root,
//! bind mounts, systemd): one place that decides whether such a test that cannot run skips or
//! fails, and that records what ran.
//!
//! Without its precondition a test skips (passes without testing) and says so on the terminal,
//! also in a normal `cargo test` run, which hides what passing tests print: the line is written
//! to stderr directly, past the harness's capture. Where a test is meant to really run (a CI
//! job), the job sets the group's `TMOP_TEST_REQUIRE_*` variable and a missing precondition is a
//! failure instead. With `TMOP_TEST_REPORT` set to a file, every outcome is appended to it as one
//! line, `ran <group> <test>` or `skipped <group> <test>: <why>`, for the job summary
//! (`scripts/test-report.sh`).
//!
//! Tests that need a folder or a file under the system temp folder use [`TempDir`], which removes
//! it again (#356).
//!
//! Part of the library (not `#[cfg(test)]`) so the integration tests in `tests/` can use it too.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

/// A kind of precondition and the variable that makes its absence a failure.
#[derive(Clone, Copy, Debug)]
pub struct Group {
    /// Short name in the report, e.g. `docker`.
    pub name: &'static str,
    /// Set (to anything) where the tests of this group must not skip.
    pub require: &'static str,
}

/// A reachable Docker engine running Linux containers (`tests/docker_*.rs`).
pub const DOCKER: Group = Group { name: "docker", require: "TMOP_TEST_REQUIRE_DOCKER" };
/// Bind mounts, so root or a mount namespace (the delete and Trash safety tests).
pub const MOUNT: Group = Group { name: "mount", require: "TMOP_TEST_REQUIRE_MOUNT" };
/// Running as root (tests that give files away).
pub const ROOT: Group = Group { name: "root", require: "TMOP_TEST_REQUIRE_ROOT" };
/// An X server named by `TMOP_TEST_X11_DISPLAY`.
pub const X11: Group = Group { name: "x11", require: "TMOP_TEST_REQUIRE_X11" };
/// `/dev/shm` as a writable file system of its own (a tmpfs).
pub const SHM: Group = Group { name: "shm", require: "TMOP_TEST_REQUIRE_SHM" };
/// `/` on a block device (not an overlay, as in a container).
pub const BLOCK_ROOT: Group = Group { name: "block-root", require: "TMOP_TEST_REQUIRE_BLOCK_ROOT" };
/// systemd as PID 1 and a manager this user may start units with (root, or a user manager).
pub const SYSTEMD: Group = Group { name: "systemd", require: "TMOP_TEST_REQUIRE_SYSTEMD" };
/// An elevated Windows process and an allow-listed service it may stop and start.
pub const WINDOWS_SERVICE: Group = Group { name: "windows-service", require: "TMOP_TEST_REQUIRE_WINDOWS_SERVICE" };
/// launchd that lets this user disable, bootstrap and kickstart a job of its own (macOS).
pub const LAUNCHD: Group = Group { name: "launchd", require: "TMOP_TEST_REQUIRE_LAUNCHD" };
/// The Windows Restart Manager, which names the processes that hold a file.
pub const RESTART_MANAGER: Group = Group { name: "restart-manager", require: "TMOP_TEST_REQUIRE_RESTART_MANAGER" };
/// A user name and a computer name that can be read (`tests/mcp.rs`).
pub const IDENTITY: Group = Group { name: "identity", require: "TMOP_TEST_REQUIRE_IDENTITY" };

/// A store for secrets this user can write to, and `TMOP_TEST_REAL_KEYSTORE=1`, which allows a test to
/// (`src/assistant/keystore/`).
pub const KEYSTORE: Group = Group { name: "keystore", require: "TMOP_TEST_REQUIRE_KEYSTORE" };

/// The program `curl`, which sends the assistant's requests on Linux and macOS (`src/assistant/net/`).
pub const CURL: Group = Group { name: "curl", require: "TMOP_TEST_REQUIRE_CURL" };
/// The program `openssl` (1.1.1 or later), which is the TLS server of a test in `src/assistant/net/`.
pub const OPENSSL: Group = Group { name: "openssl", require: "TMOP_TEST_REQUIRE_OPENSSL" };
/// `::1` can be listened on.
pub const IPV6: Group = Group { name: "ipv6", require: "TMOP_TEST_REQUIRE_IPV6" };

/// The name of the running test: libtest names each test's thread after it.
fn test_name() -> String {
    std::thread::current().name().unwrap_or("?").to_string()
}

/// True when `group`'s tests must not skip here.
pub fn required(group: Group) -> bool {
    std::env::var_os(group.require).is_some_and(|v| !v.is_empty())
}

/// The running test found its precondition and really runs.
pub fn ran(group: Group) {
    report(&format!("ran {} {}", group.name, test_name()));
}

/// The running test cannot run here because `why`. Fails the test when `group` is required,
/// else notes the skip on the terminal and in the report; the caller then returns.
#[track_caller]
pub fn skipped(group: Group, why: &str) {
    let test = test_name();
    if required(group) {
        report(&format!("failed {} {test}: {why}", group.name));
        panic!("{test} cannot run: {why}; {} is set, so it must not skip", group.require);
    }
    // Straight to stderr: eprintln! would be captured and hidden, as the test passes.
    let _ = writeln!(std::io::stderr(), "skipped {test} ({}): {why}", group.name);
    report(&format!("skipped {} {test}: {why}", group.name));
}

/// `ran` when `missing` is `None`, else `skipped` with that reason. True when the test runs.
#[track_caller]
pub fn check(group: Group, missing: Option<&str>) -> bool {
    match missing {
        None => {
            ran(group);
            true
        }
        Some(why) => {
            skipped(group, why);
            false
        }
    }
}

/// Appends one line to the file named by `TMOP_TEST_REPORT`, if set. One `write` per line, in
/// append mode, so tests running in parallel (or in other processes) do not mix their lines.
fn report(line: &str) {
    let Some(path) = std::env::var_os("TMOP_TEST_REPORT").filter(|p| !p.is_empty()) else { return };
    let line = format!("{}\n", line.replace('\n', " "));
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = f.write_all(line.as_bytes());
    }
}

/// A new, empty folder `tmop-<tag>-<pid>-<n>` under the system temp folder, removed with all it
/// holds when dropped, also when the test panics. Two calls never get the same folder. It
/// derefs to its [`Path`]; a file a test needs goes inside it.
///
/// Bind it to a name for as long as the folder is needed: `TempDir::new("x").join("y")` removes
/// the folder at once. Declare it before whatever writes into it, so that is dropped first.
#[derive(Debug)]
#[must_use]
pub struct TempDir(PathBuf);

impl TempDir {
    #[track_caller]
    pub fn new(tag: &str) -> TempDir {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        loop {
            let n = NEXT.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!("tmop-{tag}-{}-{n}", std::process::id()));
            match std::fs::create_dir(&path) {
                Ok(()) => return TempDir(path),
                // Left by an earlier process with the same id: not ours to reuse.
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(e) => panic!("cannot create {}: {e}", path.display()),
            }
        }
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl std::ops::Deref for TempDir {
    type Target = Path;

    fn deref(&self) -> &Path {
        &self.0
    }
}

impl AsRef<Path> for TempDir {
    fn as_ref(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        // A few tries: on Windows a scanner or an ending process can hold a file for a moment.
        for attempt in 0..5 {
            match std::fs::remove_dir_all(&self.0) {
                Ok(()) => return,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
                Err(e) if attempt == 4 => {
                    let _ = writeln!(std::io::stderr(), "LEFT BEHIND {}: {e}", self.0.display());
                }
                Err(_) => {
                    make_removable(&self.0);
                    std::thread::sleep(std::time::Duration::from_millis(50));
                }
            }
        }
    }
}

/// Gives the owner back the rights on every folder below `dir` (a test that failed may have
/// left one closed). Links are not followed.
#[cfg(unix)]
fn make_removable(dir: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let Ok(meta) = std::fs::symlink_metadata(dir) else { return };
    if !meta.is_dir() {
        return;
    }
    let mut mode = meta.permissions();
    mode.set_mode(mode.mode() | 0o700);
    let _ = std::fs::set_permissions(dir, mode);
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        make_removable(&entry.path());
    }
}

#[cfg(not(unix))]
fn make_removable(_dir: &Path) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_temp_dir_is_its_own_and_goes_with_its_content() {
        let (a, b) = (TempDir::new("guard"), TempDir::new("guard"));
        assert_ne!(a.path(), b.path());
        std::fs::create_dir_all(a.join("sub")).unwrap();
        std::fs::write(a.join("sub").join("f"), b"x").unwrap();
        let path = a.to_path_buf();
        drop(a);
        assert!(!path.exists() && b.is_dir());
    }

    #[test]
    fn a_temp_dir_goes_when_the_test_panics() {
        let dir = TempDir::new("guard-panic");
        let path = dir.to_path_buf();
        let caught = std::panic::catch_unwind(move || {
            std::fs::write(dir.join("f"), b"x").unwrap();
            std::panic::resume_unwind(Box::new("on purpose"));
        });
        assert!(caught.is_err() && !path.exists());
    }

    const NEVER: Group = Group { name: "never", require: "TMOP_TEST_REQUIRE_NEVER_SET_ANYWHERE" };

    #[test]
    fn a_group_is_required_only_with_its_variable() {
        assert!(!required(NEVER));
        assert!(required(Group { name: "path", require: "PATH" }));
    }

    #[test]
    fn the_test_name_is_the_threads() {
        assert!(test_name().ends_with("the_test_name_is_the_threads"), "{}", test_name());
    }
}
