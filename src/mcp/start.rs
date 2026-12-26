//! `TMOP --mcp`: the server on standard input and output, with TMOP's tools ([`crate::tools`]).
//!
//! Rule 114, the start option:
//!
//! - It opens no window, writes no settings, takes no part in the hand-off to a running TMOP and
//!   sends nothing over a network. Only the protocol goes to standard output; every other word
//!   goes to standard error.
//! - `--privacy=numbers|names|paths` (or `--privacy names`) is the level of the tools, `names`
//!   without it. An unknown, missing or repeated level is an error with exit code 2, and so is
//!   `--mcp` together with any other argument, or `--privacy` without `--mcp` ([`parse_args`]).
//! - At `names` and `paths` the user name and the computer name must be readable, as for the
//!   snapshot (rule 80): else it says so and ends with exit code 1 before it answers anything.
//! - The process ends when the input ends. Requests already read get [`ServeOptions::eof_grace`];
//!   then they are cancelled, and [`EXTRA`] later the process ends even if a tool ignores that
//!   ([`run`]). The same holds after an answer could not be written because the client closed the
//!   output. A client that closes only the output and asks nothing more is not noticed: the server
//!   then waits for the input to end.
//! - It starts no program, except on macOS at `names` and `paths` once `scutil --get ComputerName`,
//!   to know the computer's name it replaces. It writes no file. On Linux without a usable home folder
//!   TMOP's folder is one in the temp folder, and looking it up creates it, empty.

use super::{serve, ServeOptions, ToolRegistry, PC_TEXT_INSTRUCTIONS};
use crate::snapshot::{Identity, Privacy, Unreadable, REFUSED};
use crate::tools::{live::Live, Data, Tools};
use std::io::{self, BufRead, BufReader, IsTerminal, Read, Write};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::time::Duration;

/// How long after the grace time a tool that ignores its cancellation may still run.
pub const EXTRA: Duration = Duration::from_secs(2);

/// The exit code for arguments that do not fit.
pub const BAD_ARGUMENTS: i32 = 2;

/// Reads `--mcp` and `--privacy` from the arguments after the program name: `Ok(None)` without
/// `--mcp`, the level with it, or the message for standard error.
pub fn parse_args(args: &[String]) -> Result<Option<Privacy>, String> {
    let mcp = args.iter().any(|a| a == "--mcp");
    let mut level = None;
    let mut other = None;
    let mut it = args.iter().peekable();
    while let Some(a) = it.next() {
        let word = if let Some(v) = a.strip_prefix("--privacy=") {
            v.to_string()
        } else if a == "--privacy" {
            it.next_if(|n| !n.starts_with("--")).cloned().unwrap_or_default()
        } else {
            if a != "--mcp" {
                other = other.or(Some(a));
            }
            continue;
        };
        if !mcp {
            return Err("tmop: --privacy belongs to --mcp (for --dump --json use --json-level)\n".into());
        }
        let chosen = Privacy::from_word(&word).ok_or_else(|| {
            if word.trim().is_empty() {
                "tmop: --privacy needs a level: numbers, names or paths\n".to_string()
            } else {
                format!("tmop: unknown --privacy '{word}': use numbers, names or paths\n")
            }
        })?;
        if level.replace(chosen).is_some() {
            return Err("tmop: --privacy is given more than once: choose one of numbers, names or paths\n".into());
        }
    }
    match other {
        Some(o) if mcp => Err(format!("tmop: --mcp runs without a window and takes only --privacy=<level>: it cannot be combined with '{o}'\n")),
        _ => Ok(mcp.then(|| level.unwrap_or_default())),
    }
}

/// The server's `instructions` at `level` (rule 109).
pub fn instructions(level: Privacy) -> String {
    let what = match level {
        Privacy::Numbers => "measurements, times and counts only; every name and path is withheld",
        Privacy::Names => "names of programs, services, devices and drives are shown, paths are withheld",
        Privacy::Paths => "names and paths are shown",
    };
    let replaced = if level == Privacy::Numbers { "" } else { " The user name, the profile folder and the computer name are replaced by placeholders such as <user>." };
    format!(
        "{PC_TEXT_INSTRUCTIONS} Privacy level in force: {} ({what}).{replaced} It was chosen when the server was started, and no tool argument or message can change it. \
         \"not readable\" means that there is no reading, never 0 and never \"no problem\"; \"withheld\" means that the privacy level leaves the value out. \
         Times in results are in UTC; times in arguments need their zone.",
        level.word()
    )
}

/// Runs the server on standard input and output and gives the exit code.
pub fn main(level: Privacy) -> i32 {
    if crate::cli::no_stdio() {
        crate::cli::attach_console();
        eprintln!("tmop: --mcp needs a standard input and output: it is started by an MCP client, not by hand");
        return BAD_ARGUMENTS;
    }
    let id = match identity(level, Identity::current) {
        Ok(id) => id,
        Err(e) => {
            let _ = io::stderr().write_all(e.as_bytes());
            return REFUSED;
        }
    };
    if io::stdin().is_terminal() {
        eprintln!("tmop: waiting for an MCP client on standard input; press Ctrl+C to end");
    }
    let (tools, options) = server(Live, level, id);
    match run(BufReader::new(io::stdin()), io::stdout(), &tools, &options, EXTRA, || std::process::exit(0)) {
        Ok(()) => 0,
        // The client closed its end: a normal end.
        Err(e) if e.kind() == io::ErrorKind::BrokenPipe => 0,
        Err(e) => {
            eprintln!("tmop: cannot write to standard output: {e}");
            1
        }
    }
}

/// The tools and the server's options, both at `level`: what the instructions say is what the tools do
/// (rule 109).
fn server<D: Data>(data: D, level: Privacy, id: Identity) -> (Tools<D>, ServeOptions) {
    (Tools::new(data, level, id), ServeOptions { instructions: instructions(level), ..ServeOptions::new("tmop", env!("CARGO_PKG_VERSION")) })
}

/// What to replace in names at `level`, or the message why there is no server (rule 80).
fn identity(level: Privacy, current: impl FnOnce() -> Result<Identity, Unreadable>) -> Result<Identity, String> {
    if level == Privacy::Numbers {
        return Ok(Identity::default());
    }
    current().map_err(|e| {
        let what = match (e.user, e.computer) {
            (true, true) => "the user name and the computer name",
            (true, false) => "the user name",
            _ => "the computer name",
        };
        format!("tmop: cannot start the MCP server with names: {what} of this PC could not be read, so TMOP cannot replace it. Use --privacy=numbers, which shows no names.\n")
    })
}

/// [`serve`], and `end` when it has not returned [`ServeOptions::eof_grace`] and `extra` after the
/// input ended or the output failed: then a tool ignores its cancellation, or the reader waits for
/// input that nobody can answer. `end` ends the process, so it does not return there.
pub fn run<R, W, T>(reader: R, writer: W, registry: &T, options: &ServeOptions, extra: Duration, end: impl FnOnce() + Send + 'static) -> io::Result<()>
where
    R: BufRead + Send,
    W: Write + Send,
    T: ToolRegistry + ?Sized,
{
    let (tx, rx) = mpsc::channel::<()>();
    let (done_tx, done_rx) = mpsc::channel::<()>();
    let limit = options.eof_grace.saturating_add(extra);
    // Not scoped and not joined: it must be able to end the process while `serve` still runs.
    std::thread::Builder::new().name("tmop-mcp-end".into()).spawn(move || {
        if rx.recv().is_ok() && done_rx.recv_timeout(limit) == Err(RecvTimeoutError::Timeout) {
            end();
        }
    })?;
    let result = serve(Watched { inner: reader, ended: tx.clone() }, Watched { inner: writer, ended: tx }, registry, options);
    drop(done_tx);
    result
}

/// Tells the end thread when the input ended or the output failed. Telling it twice is harmless.
struct Watched<T> {
    inner: T,
    ended: Sender<()>,
}

impl<T> Watched<T> {
    fn end(&self) {
        let _ = self.ended.send(());
    }
}

impl<R: Read> Read for Watched<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.inner.read(buf)
    }
}

impl<R: BufRead> BufRead for Watched<R> {
    fn fill_buf(&mut self) -> io::Result<&[u8]> {
        let over = match self.inner.fill_buf() {
            Ok(b) => b.is_empty(),
            Err(e) => e.kind() != io::ErrorKind::Interrupted,
        };
        if over {
            self.end();
            return Ok(&[]);
        }
        self.inner.fill_buf()
    }
    fn consume(&mut self, n: usize) {
        self.inner.consume(n);
    }
}

impl<W: Write> Write for Watched<W> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let r = self.inner.write(buf);
        if r.as_ref().is_err_and(|e| e.kind() != io::ErrorKind::Interrupted) {
            self.end();
        }
        r
    }
    fn flush(&mut self) -> io::Result<()> {
        let r = self.inner.flush();
        if r.as_ref().is_err_and(|e| e.kind() != io::ErrorKind::Interrupted) {
            self.end();
        }
        r
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(a: &[&str]) -> Result<Option<Privacy>, String> {
        parse_args(&a.iter().map(|s| s.to_string()).collect::<Vec<_>>())
    }

    #[test]
    fn the_level_is_named_or_names() {
        assert_eq!(p(&[]), Ok(None));
        assert_eq!(p(&["--page=docker"]), Ok(None));
        assert_eq!(p(&["--mcp"]), Ok(Some(Privacy::Names)));
        for level in Privacy::ALL {
            assert_eq!(p(&["--mcp", &format!("--privacy={}", level.word())]), Ok(Some(level)));
            assert_eq!(p(&["--privacy", level.word(), "--mcp"]), Ok(Some(level)));
        }
    }

    #[test]
    fn anything_that_does_not_fit_is_an_error() {
        for (args, want) in [
            (&["--mcp", "--privacy=everything"][..], "unknown --privacy 'everything'"),
            (&["--mcp", "--privacy="], "needs a level"),
            (&["--mcp", "--privacy"], "needs a level"),
            (&["--privacy", "--mcp"], "needs a level"),
            (&["--mcp", "--privacy=names", "--privacy=paths"], "more than once"),
            (&["--privacy=names"], "belongs to --mcp"),
            (&["--mcp", "--page=docker"], "cannot be combined with '--page=docker'"),
            (&["--popout", "--mcp"], "cannot be combined with '--popout'"),
            (&["--mcp", "--dump", "--json"], "cannot be combined with '--dump'"),
            (&["--mcp", "somefile"], "cannot be combined with 'somefile'"),
        ] {
            let e = p(args).unwrap_err();
            assert!(e.starts_with("tmop: ") && e.contains(want) && e.ends_with('\n'), "{args:?}: {e}");
        }
    }

    #[test]
    fn names_need_an_identity() {
        let not = || Err(Unreadable { user: true, computer: false });
        assert_eq!(identity(Privacy::Numbers, not), Ok(Identity::default()));
        for level in [Privacy::Names, Privacy::Paths] {
            let e = identity(level, not).unwrap_err();
            assert!(e.contains("the user name of this PC could not be read") && e.contains("--privacy=numbers"), "{e}");
        }
    }

    #[test]
    fn the_instructions_say_the_level_and_that_it_is_fixed() {
        for level in Privacy::ALL {
            let i = instructions(level);
            assert!(i.starts_with(PC_TEXT_INSTRUCTIONS) && i.contains("no tool argument or message can change it"));
            assert_eq!(i.contains("<user>"), level != Privacy::Numbers);
        }
        assert!(instructions(Privacy::Numbers).contains("numbers (measurements, times and counts only; every name and path is withheld)."));
        assert!(instructions(Privacy::Names).contains("names (names of programs, services, devices and drives are shown, paths are withheld)."));
        assert!(instructions(Privacy::Paths).contains("paths (names and paths are shown)."));
    }

    /// The level the instructions name is the one the tools answer at.
    #[test]
    fn the_tools_run_at_the_level_the_instructions_name() {
        use crate::mcp::{Cancel, ToolRegistry};
        for level in Privacy::ALL {
            let (tools, options) = server(crate::tools::tests::seeded(), level, crate::tools::tests::id());
            assert!(options.instructions.contains(&format!("Privacy level in force: {} (", level.word())));
            let out = tools.call("get_history", &Default::default(), &Cancel::new()).unwrap();
            assert_eq!(out["privacy"], level.word());
            let text = serde_json::Value::Object(out).to_string();
            assert_eq!(text.contains("pc_text"), level != Privacy::Numbers);
            assert_eq!(text.contains(crate::tools::tests::FOLDER), level == Privacy::Paths);
            assert_eq!(options.eof_grace + EXTRA, Duration::from_secs(12));
        }
    }
}
