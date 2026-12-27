//! The request through the program `curl`, on Linux and macOS.
//!
//! The command line is always `curl -q -K /dev/fd/N`. The address, the headers and with them the key go
//! as a config file through a pipe of their own, number N, that only this child gets; the body goes to
//! standard input. Not the other way round: when a curl before 8.8 cannot open the file for a body it
//! only warns, and sends the key with an empty body. When it cannot open its config, every version since
//! 7.63 has no address and stops (`parseconfig` in `src/tool_parsecfg.c`, "no URL specified").
//! Nor both in one: a config line cannot hold a NUL, and curl 7.81 ends at a line of 100 KB
//! (`MAX_CONFIG_LINE_LENGTH`; 10 MB since 8.2.0). Nothing is written to a file.
//!
//! The oldest curl that works is 7.63.0, the first with `%{stderr}` in `--write-out`: the status
//! goes there, after the headers, so standard output is the body and nothing else.

use super::super::provider::{NetError, Outgoing};
use std::time::Duration;

/// What comes before each value on standard error. The headers are before all of them, since they are the
/// server's text and could hold any of these. (curl writes each header at once and these at its end:
/// `tool_header_cb` in `src/tool_cb_hdr.c`, the same in 7.63.0, 7.81.0 and 8.7.1.)
const UPLOADED: &str = "tmop-uploaded=";
/// What a proxy said to the wish for a tunnel (`000`: there was none).
const TUNNEL: &str = "tmop-tunnel=";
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

/// The config file for a request.
pub(super) fn config(r: &Outgoing, loopback: bool, connect: Duration, total: Duration, max: usize) -> String {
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
    set("connect-timeout", &seconds(connect).to_string());
    // The caller's clock is the one that counts. This one ends curl should TMOP not be there any more.
    set("max-time", &(seconds(total) + 5).to_string());
    // Only what the server announces, in older versions; the bytes are counted here as well.
    set("max-filesize", &max.to_string());
    set("dump-header", "/dev/fd/2");
    set("write-out", &format!("%{{stderr}}\n{UPLOADED}%{{size_upload}}\n{TUNNEL}%{{http_connect}}\n{STATUS}%{{http_code}}"));
    // The last line, as curl reads standard input to its end here, before the rest of its config.
    if !r.body.is_empty() {
        set("data-binary", "@-");
    } else if r.method == "POST" {
        set("data-binary", "");
    }
    lines.push(String::new());
    lines.join("\n")
}

/// What curl wrote about the response.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Said {
    pub status: u16,
    pub uploaded: Option<u64>,
    pub tunnel: Option<u16>,
    headers: String,
}

impl Said {
    /// All values of a header in the response, without those of a proxy or of a `100 Continue` before it.
    /// `None`: there is no response in what curl wrote.
    pub fn header(&self, name: &str) -> Option<Vec<String>> {
        // Before the first status line there can only be a warning of curl's own.
        let mut lines = self.headers.lines().skip_while(|l| !l.starts_with("HTTP/")).peekable();
        let mut values = None;
        // Another response starts only right after the empty line that ends one. A header may be named
        // `HTTP/x`, and what comes after a body in chunks are trailers, which curl writes here as well.
        while lines.peek().is_some_and(|l| l.starts_with("HTTP/")) {
            let head = lines.by_ref().skip(1).take_while(|l| !l.is_empty());
            values = Some(head.filter_map(|l| l.split_once(':')).filter(|(n, _)| n.trim_end().eq_ignore_ascii_case(name)).map(|(_, v)| v.trim().to_string()).collect());
        }
        values
    }
}

/// Reads standard error. `None`: there is no status.
pub(super) fn said(stderr: &str) -> Option<Said> {
    let (before, status) = stderr.rsplit_once(STATUS)?;
    let status = Some(status.trim_end()).filter(|s| s.len() == 3 && s.bytes().all(|b| b.is_ascii_digit()))?.parse().ok()?;
    let (before, tunnel) = before.rsplit_once(TUNNEL).unwrap_or((before, ""));
    let (before, uploaded) = before.rsplit_once(UPLOADED).unwrap_or((before, ""));
    Some(Said { status, uploaded: uploaded.trim_end().parse().ok(), tunnel: tunnel.trim_end().parse().ok(), headers: before.to_string() })
}

/// The error for an exit code of curl (<https://curl.se/docs/manpage.html#EXIT>), `None` for a signal.
pub(super) fn error(code: Option<i32>) -> NetError {
    match code {
        Some(28) => NetError::TimedOut,
        Some(63) => NetError::TooLarge,
        // An unsupported protocol, which HTTP/0.9 is, and a reply that makes no sense.
        Some(1 | 8) => NetError::NotHttp,
        // It could not start, does not know an option or could not read a file; the shell found no curl.
        Some(2 | 4 | 26 | 27 | 48 | 126 | 127) => NetError::NoCurl,
        // The address, the name, the connection, TLS.
        Some(3 | 5 | 6 | 7 | 35 | 45 | 51 | 53 | 54 | 58 | 59 | 60 | 64 | 66 | 77 | 80 | 82 | 83 | 90 | 91 | 97) => NetError::NoConnection,
        _ => NetError::Interrupted,
    }
}

#[cfg(unix)]
pub(super) use run::send;
#[cfg(all(unix, test))]
pub(super) use run::{command, find, folder, pipe, pipe_by_name};

#[cfg(unix)]
mod run {
    use super::super::{framing, take, NetTransport, Watch};
    use super::*;
    use crate::assistant::provider::{retry_after, Incoming};
    use std::ffi::{OsStr, OsString};
    use std::fs::File;
    use std::io::{self, Read, Write};
    use std::os::fd::AsRawFd;
    use std::os::unix::fs::PermissionsExt;
    use std::os::unix::process::CommandExt;
    use std::path::PathBuf;
    use std::process::{Child, Command, ExitStatus};
    use std::sync::mpsc::{channel, sync_channel};
    use std::thread;

    /// Read size for the body.
    const CHUNK: usize = 16 * 1024;
    /// Standard error holds the headers, three values and at most a few warnings. One header can have 100 KB.
    const MAX_STDERR: u64 = 1024 * 1024;
    /// Variables with which curl or its TLS library writes the secrets or the traffic of a connection to
    /// a file. All others stay, on purpose: a company network can need its proxy (`https_proxy`,
    /// `NO_PROXY`) and its own certificates (`CURL_CA_BUNDLE`, `SSL_CERT_FILE`, `SSL_CERT_DIR`).
    const LEFT_OUT: [&str; 2] = ["SSLKEYLOGFILE", "QLOGDIR"];

    /// The first `curl` in the folders of PATH that are written from the root. An empty or relative entry
    /// means the current folder, where anybody could have put one. The same on macOS, so a curl of
    /// Homebrew counts when its folder comes first; an app opened from the Finder has only the system's.
    pub(in super::super) fn find(path: &OsStr) -> Option<PathBuf> {
        std::env::split_paths(path).filter(|dir| dir.is_absolute()).map(|dir| dir.join("curl")).find(|file| std::fs::metadata(file).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0))
    }

    /// The program with its environment, without its arguments.
    pub(in super::super) fn command(net: &NetTransport) -> Option<Command> {
        #[cfg(test)]
        let program = net.program.clone();
        #[cfg(not(test))]
        let program: Option<Vec<OsString>> = None;
        let program = match program {
            Some(p) => p,
            None => vec![find(&std::env::var_os("PATH")?)?.into_os_string()],
        };
        let (first, rest) = program.split_first()?;
        let mut command = Command::new(first);
        command.args(rest);
        #[cfg(test)]
        command.envs(net.environment.iter().map(|(name, value)| (name, value)));
        #[cfg(not(test))]
        let _ = net;
        for name in LEFT_OUT {
            command.env_remove(name);
        }
        Some(command)
    }

    /// A pipe that no other program can get, not even one that TMOP starts at this very moment: both ends
    /// are closed in every new program from the time they exist. Linux makes such a pipe in one step
    /// (`pipe2`, which `std` uses there).
    #[cfg(target_os = "linux")]
    pub(in super::super) fn pipe() -> io::Result<(File, File)> {
        let (reader, writer) = io::pipe()?;
        Ok((std::os::fd::OwnedFd::from(reader).into(), std::os::fd::OwnedFd::from(writer).into()))
    }

    /// macOS has no such call, and `std` makes a pipe and marks it in two steps there.
    #[cfg(not(target_os = "linux"))]
    pub(in super::super) fn pipe() -> io::Result<(File, File)> {
        pipe_by_name()
    }

    /// A new folder for a pipe that only this user can enter, removed with the pipe in it.
    #[cfg(any(not(target_os = "linux"), test))]
    pub(in super::super) struct Folder(pub(in super::super) PathBuf);

    #[cfg(any(not(target_os = "linux"), test))]
    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(self.0.join("pipe"));
            let _ = std::fs::remove_dir(&self.0);
        }
    }

    #[cfg(any(not(target_os = "linux"), test))]
    pub(in super::super) fn folder() -> io::Result<Folder> {
        use std::os::unix::ffi::OsStringExt;
        let mut name = std::ffi::CString::new(std::env::temp_dir().join("tmop-pipe-XXXXXX").into_os_string().into_vec())?.into_bytes_with_nul();
        // SAFETY: `name` ends with a NUL and is changed in place. The folder is made with mode 0700.
        if unsafe { libc::mkdtemp(name.as_mut_ptr().cast()) }.is_null() {
            return Err(io::Error::last_os_error());
        }
        name.pop();
        Ok(Folder(OsString::from_vec(name).into()))
    }

    /// The same as a named pipe. `open` can set the mark in the same step (`O_CLOEXEC`), and `std` opens every
    /// file so. The name is in a folder only this user can enter, and is gone before anything is written.
    /// What goes through a named pipe is not written to the disk. What this does not stop: another program
    /// of the same user that finds the name in the moment it exists and opens it too.
    #[cfg(any(not(target_os = "linux"), test))]
    pub(in super::super) fn pipe_by_name() -> io::Result<(File, File)> {
        use std::ffi::CString;
        use std::os::unix::ffi::OsStrExt;
        use std::os::unix::fs::{FileTypeExt, MetadataExt, OpenOptionsExt};

        let folder = folder()?;
        let path = folder.0.join("pipe");
        let c_path = CString::new(path.as_os_str().as_bytes())?;
        // SAFETY: `c_path` ends with a NUL.
        if unsafe { libc::mkfifo(c_path.as_ptr(), 0o600) } == -1 {
            return Err(io::Error::last_os_error());
        }
        // The reading end first, then there is one to write to. Neither open waits for the other end.
        let reader = File::options().read(true).custom_flags(libc::O_NONBLOCK).open(&path)?;
        let writer = File::options().write(true).custom_flags(libc::O_NONBLOCK).open(&path)?;
        // Where others may rename in the folder for temporary files, the name could lead elsewhere by now.
        let (r, w) = (reader.metadata()?, writer.metadata()?);
        // SAFETY: a plain system call.
        let own = r.uid() == unsafe { libc::geteuid() };
        if !own || !r.file_type().is_fifo() || (r.dev(), r.ino()) != (w.dev(), w.ino()) {
            return Err(io::Error::other("not the pipe that was made"));
        }
        // From here on a read and a write wait. The flag belongs to the open file, so it holds in the child too.
        for end in [&reader, &writer] {
            // SAFETY: plain system calls on an open descriptor.
            let flags = unsafe { libc::fcntl(end.as_raw_fd(), libc::F_GETFL) };
            if flags == -1 || unsafe { libc::fcntl(end.as_raw_fd(), libc::F_SETFL, flags & !libc::O_NONBLOCK) } == -1 {
                return Err(io::Error::last_os_error());
            }
        }
        Ok((reader, writer))
    }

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

    /// A thread that ends with its pipe, so at the latest when the child is killed.
    fn start(work: impl FnOnce() + Send + 'static) -> Result<(), NetError> {
        thread::Builder::new().name("assistant-curl".into()).spawn(work).map(drop).map_err(|_| NetError::NoCurl)
    }

    pub(in super::super) fn send(net: &NetTransport, r: &Outgoing, loopback: bool, watch: &Watch) -> Result<Incoming, NetError> {
        let mut command = command(net).ok_or(NetError::NoCurl)?;
        // Four pipes: the config with the key, the body, the answer, the status. None is left to `Stdio::piped`,
        // which on macOS has the gap that `pipe` closes.
        let pipe = || pipe().map_err(|_| NetError::NoCurl);
        let ((config_end, mut writer), (input_end, mut input), (mut output, output_end), (messages, messages_end)) = (pipe()?, pipe()?, pipe()?, pipe()?);
        let fd = config_end.as_raw_fd();
        command.args(["-q", "-K"]).arg(OsString::from(format!("/dev/fd/{fd}")));
        command.stdin(input_end).stdout(output_end).stderr(messages_end).process_group(0);
        // SAFETY: a plain system call.
        let numbers = unsafe { libc::sysconf(libc::_SC_OPEN_MAX) }.clamp(256, 10_240) as libc::c_int;
        // In this child, and only after the fork, the reading end is kept, under the number it has. Nothing else
        // is: on macOS it could be the pipe of another program that starts now, which would wait for curl's end.
        // SAFETY: fcntl is async-signal-safe, and the pipe is open until after the spawn.
        unsafe {
            command.pre_exec(move || {
                for other in (3..numbers).filter(|n| *n != fd) {
                    libc::fcntl(other, libc::F_SETFD, libc::FD_CLOEXEC);
                }
                if libc::fcntl(fd, libc::F_SETFD, 0) == -1 {
                    return Err(io::Error::last_os_error());
                }
                Ok(())
            });
        }
        let config = config(r, loopback, net.connect, net.total, net.max_bytes);

        // In a thread, since a start can take as long as another program runs: `std` waits there for the end of a
        // pipe of its own, and on macOS that one can get into a program started at the same moment. When
        // nobody waits any more, the child finds its config empty and is killed as soon as the start is over.
        let (tell, started) = channel();
        #[cfg(test)]
        let held = net.held.clone();
        start(move || {
            #[cfg(test)]
            drop(held.lock());
            let run = command.spawn().map(|child| Running { child, ended: false });
            // Only the child has its ends from here on (`command` holds three of them): so a write fails and
            // a read ends once it is gone.
            drop(config_end);
            drop(command);
            let _ = tell.send(run);
        })?;
        let mut run = watch.next(&started)?.and_then(Result::ok).ok_or(NetError::NoCurl)?;

        let body = r.body.clone();
        start(move || {
            let sent = writer.write_all(config.as_bytes());
            drop(writer);
            if sent.is_ok() {
                let _ = input.write_all(&body);
            }
        })?;
        let (parts, received) = sync_channel::<Vec<u8>>(4);
        start(move || {
            let mut buffer = vec![0; CHUNK];
            while let Ok(n @ 1..) = output.read(&mut buffer) {
                if parts.send(buffer[..n].to_vec()).is_err() {
                    break;
                }
            }
        })?;
        let (tell, told) = channel();
        start(move || {
            let mut text = Vec::new();
            let _ = messages.take(MAX_STDERR).read_to_end(&mut text);
            let _ = tell.send(String::from_utf8_lossy(&text).into_owned());
        })?;

        let mut got = Vec::new();
        while let Some(part) = watch.next(&received)? {
            take(&mut got, &part, net.max_bytes)?;
        }
        let exit = run.wait(watch)?;
        let said = said(&watch.next(&told)?.unwrap_or_default());
        if !exit.success() {
            // The same code for a connection that breaks off and for a proxy that refuses the tunnel.
            let refused = exit.code() == Some(56) && said.and_then(|s| s.tunnel).is_some_and(|t| t >= 300);
            return Err(if refused { NetError::NoConnection } else { error(exit.code()) });
        }
        // Without a status it is an older curl, or something else with that name.
        let said = said.ok_or(NetError::NoCurl)?;
        // HTTP/0.9, which curl before 7.66 takes for an answer: any bytes at all, without a status.
        if said.status < 100 {
            return Err(NetError::NotHttp);
        }
        let header = |name| said.header(name).ok_or(NetError::NoCurl);
        framing(&header("Transfer-Encoding")?, &header("Content-Length")?)?;
        // A server may refuse a request before it has read all of it. Any other answer to a part of the
        // body is an answer to a question nobody asked.
        if said.status < 400 && said.uploaded != Some(r.body.len() as u64) {
            // With nothing sent curl did not get the body; else the server did not wait for all of it.
            return Err(if said.uploaded.is_some_and(|n| n > 0) { NetError::Interrupted } else { NetError::NoCurl });
        }
        Ok(Incoming { retry_after: header("Retry-After")?.first().and_then(|v| retry_after(v)), ..Incoming::new(said.status, got) })
    }
}
