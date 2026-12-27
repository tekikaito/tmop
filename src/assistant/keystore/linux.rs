//! The Secret Service, through the program `secret-tool` of libsecret.
//!
//! What it does is read from its source, `tool/secret-tool.c` of libsecret 0.18.6, 0.20.5 and 0.21.7
//! (<https://gitlab.gnome.org/GNOME/libsecret>), and what lies behind it from `libsecret/secret-methods.c`:
//!
//! - `store` reads standard input to its end when that is not a terminal, and keeps every byte, also a line
//!   break at the end. So none is sent. It reads at most 8192 bytes; what is longer is cut off, with a
//!   message but with exit code 0. [`super::MAX_KEY_BYTES`] is below that.
//! - `lookup` prints the secret as it is. It adds a line break only when standard output is a terminal.
//! - `lookup` ends with 1 and no message when there is no entry, and in the same way when the entry is
//!   locked and the person closed the dialog.
//! - `clear` removes only entries that are not locked, and does not say when it left one.
//! - `search` finds locked entries too, and does not ask to unlock. This tells the cases above apart. Of an
//!   entry that is not locked it prints the secret as well (`secret = ...`), so its output is handled like
//!   that of `lookup`.
//! - `store` replaces an entry only in the default collection. One in a collection that was the default
//!   earlier stays, and `lookup` can then give that one.
//!
//! The key goes through pipes that `std` makes. On Linux they are closed in every other program from the
//! start (`pipe2` with `O_CLOEXEC`), so no other child of TMOP gets one. A program of the same user with
//! the right to look into other processes can still read them, as it can read TMOP's memory.

use super::super::provider::Secret;
use super::{checked, raw, stored, KeyError, KeyId, KeyStore, StoreKind, Wiped, ENV_KEY};
use std::ffi::{OsStr, OsString};
use std::io::{ErrorKind, Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{sync_channel, Receiver};
use std::time::{Duration, Instant};

/// For one run of the program. A person can be typing the password of the store in this time.
#[cfg(target_os = "linux")]
const LIMIT: Duration = Duration::from_secs(60);
/// The most that is read of each of its two outputs. What the three actions say about an entry of TMOP fits.
const MAX_OUTPUT: usize = 16 * 1024;
/// Variables with which GLib prints what it does, and D-Bus messages with it, between the output. The key
/// of [`ENV_KEY`] is nothing this program needs.
const LEFT_OUT: [&str; 3] = ["G_MESSAGES_DEBUG", "G_DBUS_DEBUG", ENV_KEY];

pub struct Store {
    /// The program and its first arguments (a test has some); empty when there is none.
    pub(super) program: Vec<OsString>,
    pub(super) limit: Duration,
}

/// The first `secret-tool` in the folders of PATH that are written from the root. An empty or relative
/// entry means the current folder, where anybody could have put one.
pub(super) fn find(path: &OsStr) -> Option<PathBuf> {
    std::env::split_paths(path)
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join("secret-tool"))
        .find(|file| std::fs::metadata(file).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0))
}

/// The arguments for one action. The id begins with a letter, a digit, `_` or `[`, so never like an option.
pub(super) fn arguments(action: &str, id: &KeyId) -> Vec<String> {
    let mut all = vec![action.to_string()];
    if action == "store" {
        all.push(format!("--label=TMOP assistant ({})", id.as_str()));
    }
    all.extend(["application", "tmop-assistant", "address", id.as_str()].map(String::from));
    all
}

struct Ran {
    code: Option<i32>,
    output: Wiped,
    messages: Wiped,
}

/// The child, in a process group of its own. Killed with that group and reaped when dropped before its end.
struct Running {
    child: Child,
    ended: bool,
}

impl Drop for Running {
    fn drop(&mut self) {
        if !self.ended {
            // SAFETY: plain system call. The child is not reaped yet, so its id is still its own.
            unsafe { libc::kill(-(self.child.id() as libc::pid_t), libc::SIGKILL) };
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

/// The error of a system call.
fn failed(e: std::io::Error) -> KeyError {
    KeyError::Failed(e.raw_os_error().unwrap_or(-1))
}

/// Reads a pipe to its end, or to [`MAX_OUTPUT`]. A part is never given as the whole. The buffer has its
/// size from the start, so no copy of a key is left behind by one that grows.
pub(super) fn read_all(mut pipe: impl Read) -> Result<Wiped, KeyError> {
    let mut all = Wiped(vec![0; MAX_OUTPUT]);
    let mut length = 0;
    loop {
        match pipe.read(&mut all.0[length..]) {
            Ok(0) => break,
            Ok(n) => length += n,
            Err(e) if e.kind() == ErrorKind::Interrupted => {}
            Err(e) => return Err(failed(e)),
        }
    }
    all.0.truncate(length);
    Ok(all)
}

/// [`read_all`] on a thread, which ends with the pipe.
fn read(pipe: impl Read + Send + 'static) -> Result<Receiver<Result<Wiped, KeyError>>, KeyError> {
    let (tell, told) = sync_channel(1);
    let work = move || {
        let _ = tell.send(read_all(pipe));
    };
    std::thread::Builder::new().name("assistant-keystore".into()).spawn(work).map_err(failed)?;
    Ok(told)
}

impl Store {
    #[cfg(target_os = "linux")]
    pub fn find() -> Self {
        let program = std::env::var_os("PATH").and_then(|p| find(&p));
        Self { program: program.map(PathBuf::into_os_string).into_iter().collect(), limit: LIMIT }
    }

    pub(super) fn command(&self, action: &str, id: &KeyId) -> Option<Command> {
        let (first, rest) = self.program.split_first()?;
        let mut command = Command::new(first);
        command.args(rest).args(arguments(action, id)).env("LC_ALL", "C").process_group(0);
        for name in LEFT_OUT {
            command.env_remove(name);
        }
        Some(command)
    }

    fn run(&self, action: &str, id: &KeyId, key: Option<&Secret>) -> Result<Ran, KeyError> {
        let mut command = self.command(action, id).ok_or(KeyError::NoStore)?;
        command.stdin(if key.is_some() { Stdio::piped() } else { Stdio::null() }).stdout(Stdio::piped()).stderr(Stdio::piped());
        let end = Instant::now() + self.limit;
        let child = command.spawn().map_err(|e| match e.kind() {
            ErrorKind::NotFound | ErrorKind::PermissionDenied => KeyError::NoStore,
            _ => failed(e),
        })?;
        let ran = Self::finish(Running { child, ended: false }, key, end);
        match action {
            // The service works on when `secret-tool` is ended or crashes, so without an exit code there is a
            // doubt.
            "store" | "clear" => ran.ok().filter(|r| r.code.is_some()).ok_or(KeyError::Unconfirmed),
            _ => ran,
        }
    }

    fn finish(mut run: Running, key: Option<&Secret>, end: Instant) -> Result<Ran, KeyError> {
        let (Some(output), Some(messages)) = (run.child.stdout.take(), run.child.stderr.take()) else {
            return Err(KeyError::Failed(-1));
        };
        let (output, messages) = (read(output)?, read(messages)?);
        // One write that fits into the pipe: it does not wait, and all of the key arrives or nothing.
        let sent = match (run.child.stdin.take(), key) {
            (Some(mut input), Some(key)) => input.write_all(key.expose().as_bytes()).is_ok(),
            _ => key.is_none(),
        };
        let left = || end.saturating_duration_since(Instant::now());
        let output = output.recv_timeout(left()).map_err(|_| KeyError::TimedOut)??;
        let messages = messages.recv_timeout(left()).map_err(|_| KeyError::TimedOut)??;
        let status = loop {
            match run.child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) if left().is_zero() => return Err(KeyError::TimedOut),
                Ok(None) => std::thread::sleep(Duration::from_millis(5)),
                Err(e) => return Err(failed(e)),
            }
        };
        run.ended = true;
        // Without the key it can only have stored nothing or an empty text.
        if !sent && status.success() {
            return Err(KeyError::Failed(-1));
        }
        Ok(Ran { code: status.code(), output, messages })
    }

    fn is_there(&self, id: &KeyId) -> Result<bool, KeyError> {
        let ran = self.run("search", id, None)?;
        raw::found(ran.code, &ran.output.0, &ran.messages.0)
    }
}

impl KeyStore for Store {
    fn get(&self, id: &KeyId) -> Result<Option<Secret>, KeyError> {
        let ran = self.run("lookup", id, None)?;
        // A full buffer is far more than a key. Nobody read the rest, so the exit code says nothing.
        if ran.code == Some(0) || ran.output.0.len() == MAX_OUTPUT {
            return stored(&ran.output.0).map(Some);
        }
        // Not there, locked, not a text, or no service: the exit code is the same.
        if self.is_there(id)? {
            Err(raw::still_there(ran.code, &ran.messages.0))
        } else {
            Ok(None)
        }
    }

    fn set(&self, id: &KeyId, key: &Secret) -> Result<(), KeyError> {
        let ran = self.run("store", id, Some(&checked(key.expose())?))?;
        match ran.code {
            Some(0) => Ok(()),
            code => Err(raw::secret_tool(code, &ran.messages.0)),
        }
    }

    fn remove(&self, id: &KeyId) -> Result<(), KeyError> {
        // Asks the person to unlock the entry, as `clear` leaves a locked one where it is.
        self.run("lookup", id, None)?;
        let ran = self.run("clear", id, None)?;
        if ran.code != Some(0) && raw::secret_tool(ran.code, &ran.messages.0) == KeyError::NoStore {
            return Err(KeyError::NoStore);
        }
        // Without an answer here the key can be gone or not.
        if self.is_there(id).map_err(|_| KeyError::Unconfirmed)? {
            Err(raw::still_there(ran.code, &ran.messages.0))
        } else {
            Ok(())
        }
    }

    fn kind(&self) -> StoreKind {
        StoreKind::System
    }
}
