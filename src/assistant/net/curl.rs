//! The request through the program `curl`, on Linux and macOS.
//!
//! The command line is always `curl -q -K -`. The address, the headers and with them the key go to its
//! standard input as a config file, the body through a pipe of its own that only this child gets: a
//! config line cannot hold a NUL, and curl 7.71 to 8.1 end at a line of 100 KB
//! (`MAX_CONFIG_LINE_LENGTH` in `src/tool_parsecfg.c`; 10 MB since 8.2.0). Nothing is written to a file.
//!
//! The oldest curl that works is 7.63.0, the first with `%{stderr}` in `--write-out`: the status
//! goes there, so standard output is the body and nothing else.

use super::super::provider::{NetError, Outgoing};
use std::time::Duration;

/// The whole command line, after the program. `-q` counts only as the first argument.
#[cfg(unix)]
const ARGS: [&str; 3] = ["-q", "-K", "-"];
/// What comes before the status on standard error.
const STATUS: &str = "tmop-status=";

/// Whole seconds, rounded up. Older versions of curl read a fraction by the rules of the system's
/// language, so "1.5" fails where a comma is used; and 0 would mean "no limit".
fn seconds(d: Duration) -> u64 {
    (d.as_secs() + u64::from(d.subsec_nanos() > 0)).max(1)
}

/// `s` as a value in a config file.
fn quoted(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' | '\\' => out.extend(['\\', c]),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// The config file for a request. `body`: where curl reads the body, when there is one.
pub(super) fn config(r: &Outgoing, loopback: bool, body: Option<&str>, connect: Duration, total: Duration) -> String {
    let mut lines: Vec<String> = ["silent", "no-buffer", "globoff", "path-as-is"].map(String::from).to_vec();
    let mut set = |name: &str, value: &str| lines.push(format!("{name} = {}", quoted(value)));
    set("url", &r.url);
    set("proto", "=http,https");
    set("request", r.method);
    if loopback {
        set("noproxy", "*");
    }
    for (name, value) in &r.headers {
        let value = value.expose();
        // A header without a value ends with a semicolon; with a colon curl would leave it out.
        set("header", &if value.is_empty() { format!("{name};") } else { format!("{name}: {value}") });
    }
    // What curl adds by itself is left out, as the preview does not show it. `Expect` would also make
    // curl wait before a large body.
    for name in ["Accept", "User-Agent", "Content-Type", "Expect"] {
        if !r.headers.iter().any(|(n, _)| n.eq_ignore_ascii_case(name)) {
            set("header", &format!("{name}:"));
        }
    }
    match body {
        Some(path) => set("data-binary", &format!("@{path}")),
        None if r.method == "POST" => set("data-binary", ""),
        None => {}
    }
    set("connect-timeout", &seconds(connect).to_string());
    // The caller's clock is the one that counts. This one ends curl should TMOP not be there any more.
    set("max-time", &(seconds(total) + 5).to_string());
    set("write-out", &format!("%{{stderr}}{STATUS}%{{http_code}}"));
    lines.push(String::new());
    lines.join("\n")
}

/// The status from what curl wrote to standard error. `None`: it did not write one.
pub(super) fn status(stderr: &str) -> Option<u16> {
    let (_, after) = stderr.rsplit_once(STATUS)?;
    after.get(..3)?.parse().ok()
}

/// The error for an exit code of curl (<https://curl.se/docs/manpage.html#EXIT>), `None` for a signal.
pub(super) fn error(code: Option<i32>) -> NetError {
    match code {
        Some(28) => NetError::TimedOut,
        // An unsupported protocol, which HTTP/0.9 is, and a reply that makes no sense.
        Some(1 | 8) => NetError::NotHttp,
        // It could not start, does not know an option or could not read the body; the shell found no curl.
        Some(2 | 4 | 26 | 27 | 48 | 126 | 127) => NetError::NoCurl,
        // The address, the name, the connection, TLS.
        Some(3 | 5 | 6 | 7 | 35 | 45 | 51 | 53 | 54 | 58 | 59 | 60 | 64 | 66 | 77 | 80 | 82 | 83 | 90 | 91 | 97) => NetError::NoConnection,
        _ => NetError::Interrupted,
    }
}

#[cfg(unix)]
pub(super) use run::send;

#[cfg(unix)]
mod run {
    use super::super::{take, NetTransport, Watch};
    use super::*;
    use crate::assistant::provider::Incoming;
    use std::io::{Read, Write};
    use std::os::fd::AsRawFd;
    use std::os::unix::process::CommandExt;
    use std::process::{Child, Command, ExitStatus, Stdio};
    use std::sync::mpsc::{channel, sync_channel};
    use std::thread;

    /// Read size for the body.
    const CHUNK: usize = 16 * 1024;
    /// Standard error holds the status and at most a few warnings.
    const MAX_STDERR: u64 = 64 * 1024;

    /// The child, in a process group of its own. Killed with that group and reaped when dropped before
    /// its end.
    struct Running {
        child: Child,
        ended: bool,
    }

    impl Running {
        fn wait(&mut self, watch: &Watch) -> Result<ExitStatus, NetError> {
            loop {
                if let Some(status) = self.child.try_wait().map_err(|_| NetError::Interrupted)? {
                    self.ended = true;
                    return Ok(status);
                }
                watch.check()?;
                thread::sleep(Duration::from_millis(2));
            }
        }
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

    pub(in super::super) fn send(net: &NetTransport, r: &Outgoing, loopback: bool, watch: &Watch) -> Result<Incoming, NetError> {
        let (program, before) = net.curl.split_first().ok_or(NetError::NoCurl)?;
        let mut command = Command::new(program);
        command.args(before).args(ARGS).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).process_group(0);

        let pipe = if r.body.is_empty() { None } else { Some(std::io::pipe().map_err(|_| NetError::NoCurl)?) };
        let path = pipe.as_ref().map(|(reader, _)| {
            let fd = reader.as_raw_fd();
            // Both ends are closed in every other program TMOP starts. In this child, and only after the
            // fork, the reading end is kept, under the number it has.
            // SAFETY: fcntl is async-signal-safe, and the pipe is open until after the spawn.
            unsafe {
                command.pre_exec(move || if libc::fcntl(fd, libc::F_SETFD, 0) == -1 { Err(std::io::Error::last_os_error()) } else { Ok(()) });
            }
            format!("/dev/fd/{fd}")
        });
        let config = config(r, loopback, path.as_deref(), net.connect, net.total);

        let mut run = Running { child: command.spawn().map_err(|_| NetError::NoCurl)?, ended: false };
        // Only the child reads from here on, so a write fails once it is gone.
        let body = pipe.map(|(reader, writer)| {
            drop(reader);
            (writer, r.body.clone())
        });
        let (Some(mut input), Some(mut output), Some(messages)) = (run.child.stdin.take(), run.child.stdout.take(), run.child.stderr.take()) else {
            return Err(NetError::NoCurl);
        };

        // Each thread ends with its pipe, so at the latest when the child is killed.
        thread::spawn(move || {
            let sent = input.write_all(config.as_bytes());
            drop(input);
            if let (Ok(()), Some((mut writer, body))) = (sent, body) {
                let _ = writer.write_all(&body);
            }
        });
        let (parts, received) = sync_channel::<Vec<u8>>(4);
        thread::spawn(move || {
            let mut buffer = vec![0; CHUNK];
            while let Ok(n @ 1..) = output.read(&mut buffer) {
                if parts.send(buffer[..n].to_vec()).is_err() {
                    break;
                }
            }
        });
        let (said, messages_read) = channel();
        thread::spawn(move || {
            let mut text = Vec::new();
            let _ = messages.take(MAX_STDERR).read_to_end(&mut text);
            let _ = said.send(String::from_utf8_lossy(&text).into_owned());
        });

        let mut got = Vec::new();
        while let Some(part) = watch.next(&received)? {
            take(&mut got, &part, net.max_bytes)?;
        }
        let exit = run.wait(watch)?;
        if !exit.success() {
            return Err(error(exit.code()));
        }
        let said = watch.next(&messages_read)?.unwrap_or_default();
        match status(&said) {
            Some(status @ 100..) => Ok(Incoming { status, body: got }),
            Some(_) => Err(NetError::NotHttp),
            // An older curl, or something else with that name.
            None => Err(NetError::NoCurl),
        }
    }
}
