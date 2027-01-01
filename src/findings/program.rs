//! Programs of the system that a source asks (`journalctl`): started without a window and without
//! input, read line by line, and ended when they take too long or say too much. What was read until
//! then is kept, so a long log is read in part and not lost.

use std::io::{BufRead, BufReader, Read};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{channel, sync_channel, RecvTimeoutError};
use std::time::{Duration, Instant};

/// The most read of what a program prints, in bytes.
const MAX_OUTPUT: u64 = 128 * 1024 * 1024;
/// The most read of its messages, in bytes.
const MAX_MESSAGES: u64 = 64 * 1024;
/// How long it may still run, and its messages may still come, after its last line.
const GRACE: Duration = Duration::from_secs(2);

/// What a program printed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Printed {
    /// Its whole lines, in order, without the line ends. Bytes that are no UTF-8 are replaced.
    pub lines: Vec<String>,
    /// There was more than the limits allow; the rest was not read.
    pub more: bool,
    /// It was ended because it took too long.
    pub timed_out: bool,
    /// Its exit code; `None` when it was ended, by TMOP or a signal.
    pub code: Option<i32>,
    /// What it said on its standard error.
    pub messages: String,
}

/// Ends the program when it is dropped before its end.
struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Runs `command` with the texts of the C locale and reads at most `max` lines within `limit`; a line
/// that `wanted` refuses is left out and not counted. An error when it could not be started.
pub fn run(command: &mut Command, max: usize, limit: Duration, wanted: fn(&str) -> bool) -> std::io::Result<Printed> {
    run_within(command, max, limit, wanted, MAX_OUTPUT)
}

fn run_within(command: &mut Command, max: usize, limit: Duration, wanted: fn(&str) -> bool, max_bytes: u64) -> std::io::Result<Printed> {
    let end = Instant::now() + limit;
    let mut child = Running(command.env("LC_ALL", "C").stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()?);
    let (Some(out), Some(mut err)) = (child.0.stdout.take(), child.0.stderr.take()) else {
        return Err(std::io::Error::other("no pipe"));
    };
    let (send, lines) = sync_channel::<Option<String>>(256);
    let thread = || std::thread::Builder::new().name("tmop-finding-program".into());
    // Both end with their pipe, or when nobody takes what they read.
    thread().spawn(move || {
        let mut out = BufReader::new(out.take(max_bytes));
        loop {
            let mut line = Vec::new();
            match out.read_until(b'\n', &mut line) {
                Ok(0) => {
                    // At the limit it is not known whether more would have come.
                    if out.get_ref().limit() == 0 {
                        let _ = send.send(None);
                    }
                    break;
                }
                Err(_) => break,
                Ok(_) => {}
            }
            // A last line without an end is cut when the limit was reached; else it is whole.
            let cut = line.last() != Some(&b'\n') && out.get_ref().limit() == 0;
            let text = String::from_utf8_lossy(&line).trim_end_matches(['\n', '\r']).to_string();
            if send.send((!cut).then_some(text)).is_err() || cut {
                break;
            }
        }
    })?;
    let (tell, messages) = channel();
    thread().spawn(move || {
        let mut text = Vec::new();
        let _ = err.by_ref().take(MAX_MESSAGES).read_to_end(&mut text);
        let _ = tell.send(String::from_utf8_lossy(&text).into_owned());
        // The rest is taken and dropped: a closed pipe would end the program.
        let _ = std::io::copy(&mut err, &mut std::io::sink());
    })?;

    let mut printed = Printed::default();
    loop {
        match lines.recv_timeout(end.saturating_duration_since(Instant::now())) {
            Ok(Some(line)) if !wanted(&line) => {}
            Ok(Some(line)) if printed.lines.len() < max => printed.lines.push(line),
            Ok(_) => {
                printed.more = true;
                break;
            }
            Err(RecvTimeoutError::Timeout) => {
                printed.timed_out = true;
                break;
            }
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    drop(lines);
    if !printed.more && !printed.timed_out {
        let last = Instant::now() + GRACE;
        while Instant::now() < last {
            if let Some(status) = child.0.try_wait()? {
                printed.code = status.code();
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    // Ended now at the latest, so its messages end too.
    drop(child);
    printed.messages = messages.recv_timeout(GRACE).unwrap_or_default();
    Ok(printed)
}

#[cfg(unix)]
#[cfg(test)]
mod tests {
    use super::*;

    const LONG: Duration = Duration::from_secs(60);

    fn sh(script: &str) -> Command {
        let mut c = Command::new("/bin/sh");
        c.args(["-c", script]);
        c
    }

    #[test]
    fn lines_messages_and_the_code_are_read() {
        let p = run(&mut sh("echo one; printf 'two\\r\\n'; echo; printf 'last'; echo said >&2; exit 3"), 10, LONG, |_| true).unwrap();
        assert_eq!(p, Printed { lines: ["one", "two", "", "last"].map(String::from).to_vec(), code: Some(3), messages: "said\n".into(), ..Default::default() });
        let p = run(&mut sh("echo $LC_ALL"), 10, LONG, |_| true).unwrap();
        assert_eq!((p.lines, p.code), (vec!["C".to_string()], Some(0)));
    }

    /// Exactly as many lines as allowed are all of them; one more is said.
    #[test]
    fn the_limit_of_lines_on_both_sides() {
        let p = run(&mut sh("echo 1; echo 2"), 2, LONG, |_| true).unwrap();
        assert_eq!((p.lines.len(), p.more, p.code), (2, false, Some(0)));
        // It would never end by itself.
        let p = run(&mut sh("while :; do echo x; done"), 2, LONG, |_| true).unwrap();
        assert_eq!((p.lines.len(), p.more, p.timed_out, p.code), (2, true, false, None));
    }

    #[test]
    fn a_line_that_is_not_wanted_does_not_count() {
        let p = run(&mut sh("echo -- a; echo 1; echo -- b; echo 2; echo -- c"), 2, LONG, |l| !l.starts_with("--")).unwrap();
        assert_eq!((p.lines, p.more), (vec!["1".to_string(), "2".into()], false));
    }

    #[test]
    fn a_program_with_much_to_say_still_ends_by_itself() {
        let p = run(&mut sh("i=0; while [ $i -lt 3000 ]; do echo 0123456789012345678901234567890123456789012345678901234567890123456789 >&2; i=$((i+1)); done; echo done"), 2, LONG, |_| true).unwrap();
        assert_eq!((p.lines, p.code, p.messages.len() as u64), (vec!["done".to_string()], Some(0), MAX_MESSAGES));
    }

    #[test]
    fn a_line_cut_by_the_limit_of_bytes_is_left_out() {
        let p = run_within(&mut sh("echo 12345; echo 12345"), 10, LONG, |_| true, 9).unwrap();
        assert_eq!((p.lines, p.more), (vec!["12345".to_string()], true));
        let p = run_within(&mut sh("echo 12345; echo 12345"), 10, LONG, |_| true, 6).unwrap();
        assert_eq!((p.lines.len(), p.more), (1, true), "also when the limit is at the end of a line");
        let p = run_within(&mut sh("echo 12345; echo 12345"), 10, LONG, |_| true, 100).unwrap();
        assert_eq!((p.lines.len(), p.more), (2, false));
    }

    #[test]
    fn a_program_that_takes_too_long_is_ended_and_its_lines_kept() {
        let began = Instant::now();
        let p = run(&mut sh("echo early; echo said >&2; exec sleep 50"), 10, Duration::from_secs(3), |_| true).unwrap();
        assert_eq!((p.lines, p.timed_out, p.code), (vec!["early".to_string()], true, None));
        assert_eq!(p.messages, "said\n");
        assert!(began.elapsed() < Duration::from_secs(40));
    }

    #[test]
    fn a_program_that_is_not_there_is_an_error() {
        assert_eq!(run(&mut Command::new("/nonexistent/program"), 1, LONG, |_| true).unwrap_err().kind(), std::io::ErrorKind::NotFound);
    }
}
