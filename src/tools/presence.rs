//! Whether the listed clean-up candidates are still there (rule 116). [`check`] decides and is pure: it
//! is given the answers and the time. [`Looks`] asks the disk, at most for [`LIMIT`].

use crate::mcp::Cancel;
use crate::pro::candidates::saved::Row;
use std::io::{self, ErrorKind};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

/// The most time all looks of one call take together.
pub const LIMIT: Duration = Duration::from_secs(3);
/// The most threads that look at the same time: one that asks a dead drive can hang for long.
const MAX_THREADS: usize = 8;

/// What a look at one path gave.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Look {
    There,
    Gone,
    /// The system said neither.
    CannotTell,
}

/// What [`check`] asks.
pub trait Disk {
    fn look(&mut self, path: &Path) -> Look;
    /// The time since the first question could be asked.
    fn elapsed(&self) -> Duration;
}

/// Why rows were not checked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unchecked {
    /// The scanned folder is not there, so nothing about what is in it is known.
    Root,
    /// There was no answer about the scanned folder, or no look could be made.
    NoAnswer,
    /// [`LIMIT`] was over.
    Time,
    /// The system gave no clear answer for some.
    Unclear,
}

/// The rows for the list, and what is known about them.
#[derive(Clone, Debug, PartialEq)]
pub struct Checked<'a> {
    /// The first rows that are not gone; `true`: it is there.
    pub rows: Vec<(&'a Row, bool)>,
    /// Rows left out because they are gone; `None` when nothing was looked at.
    pub gone: Option<u64>,
    pub unchecked: Option<Unchecked>,
    /// Rows after the last one looked at.
    pub rest: usize,
}

/// A duplicate counts as gone with the copy that was to stay: it may be the last one now.
fn look_at(r: &Row, disk: &mut dyn Disk) -> Look {
    let own = disk.look(Path::new(&r.path));
    match &r.kept {
        Some(kept) if own != Look::Gone => match disk.look(Path::new(kept)) {
            Look::There => own,
            other => other,
        },
        _ => own,
    }
}

/// Goes through `rows` until `limit` are found that are not gone. "Cannot tell" is not "gone": such a
/// row stays, unchecked. `None` when `cancel` was raised.
pub fn check<'a>(rows: &[&'a Row], limit: usize, root: &Path, disk: &mut dyn Disk, cancel: &Cancel) -> Option<Checked<'a>> {
    let going = || (!cancel.is_cancelled()).then_some(());
    let as_saved = |why| Checked { rows: rows.iter().take(limit).map(|r| (*r, false)).collect(), gone: None, unchecked: Some(why), rest: rows.len().saturating_sub(limit) };
    // Of a folder that is not known to be there nothing is known.
    let lost = |root, disk: &dyn Disk| {
        as_saved(match root {
            _ if disk.elapsed() >= LIMIT => Unchecked::Time,
            Look::Gone => Unchecked::Root,
            _ => Unchecked::NoAnswer,
        })
    };
    going()?;
    if rows.is_empty() {
        return Some(Checked { rows: Vec::new(), gone: None, unchecked: None, rest: 0 });
    }
    let first = disk.look(root);
    if first != Look::There {
        return going().map(|()| lost(first, disk));
    }
    let (mut kept, mut gone, mut looked) = (Vec::new(), 0, 0);
    for r in rows {
        if kept.len() == limit {
            break;
        }
        going()?;
        looked += 1;
        match if disk.elapsed() >= LIMIT { Look::CannotTell } else { look_at(r, disk) } {
            Look::There => kept.push((*r, true)),
            Look::CannotTell => kept.push((*r, false)),
            Look::Gone => gone += 1,
        }
    }
    // Unplugged meanwhile, everything in it looks gone: that counts only while the folder is there.
    let last = if gone > 0 { disk.look(root) } else { Look::There };
    if last != Look::There {
        return going().map(|()| lost(last, disk));
    }
    going()?;
    let unchecked = kept.iter().any(|(_, there)| !there).then(|| if disk.elapsed() >= LIMIT { Unchecked::Time } else { Unchecked::Unclear });
    Some(Checked { rows: kept, gone: Some(gone), unchecked, rest: rows.len() - looked })
}

/// What the system's answer means: only "not found" is gone. On Windows that is `ERROR_FILE_NOT_FOUND` and
/// `ERROR_PATH_NOT_FOUND`: for Rust a network path or drive that is not there is "not found" too.
fn meaning(answer: io::Result<()>) -> Look {
    let gone = |e: &io::Error| if cfg!(windows) { matches!(e.raw_os_error(), Some(2 | 3)) } else { e.kind() == ErrorKind::NotFound };
    match answer {
        Ok(()) => Look::There,
        Err(e) if gone(&e) => Look::Gone,
        Err(_) => Look::CannotTell,
    }
}

/// Asks for the metadata of `path` and for nothing else: a link is not followed, no file is read. On
/// Windows the name is taken as it is written (`a.` is not `a`).
fn metadata(path: &Path) -> io::Result<()> {
    let path = if cfg!(windows) { crate::pro::diskdelete::verbatim(path) } else { path.to_path_buf() };
    std::fs::symlink_metadata(path).map(|_| ())
}

/// Counts a thread until it ends.
struct Running(&'static AtomicUsize);

impl Drop for Running {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

/// Looks at paths in one folder, on a thread of its own, because a look at a dead drive can hang.
pub struct Looks {
    root: PathBuf,
    cancel: Cancel,
    began: Instant,
    limit: Duration,
    /// `None`: there is no thread, or it did not answer in time.
    thread: Option<(Sender<PathBuf>, Receiver<Look>)>,
}

impl Looks {
    pub fn new(root: &Path, cancel: &Cancel) -> Looks {
        static RUNNING: AtomicUsize = AtomicUsize::new(0);
        Looks::with(root, cancel, LIMIT, &RUNNING, metadata)
    }

    fn with(root: &Path, cancel: &Cancel, limit: Duration, running: &'static AtomicUsize, ask: impl Fn(&Path) -> io::Result<()> + Send + 'static) -> Looks {
        let counted = Running(running);
        let room = running.fetch_add(1, Ordering::AcqRel) < MAX_THREADS;
        let (to, paths) = channel::<PathBuf>();
        let (answer, from) = channel();
        let work = move || {
            let _counted = counted;
            paths.iter().take_while(|p| answer.send(meaning(ask(p))).is_ok()).for_each(drop);
        };
        let started = room && std::thread::Builder::new().name("tmop-looks".into()).spawn(work).is_ok();
        Looks { root: root.to_path_buf(), cancel: cancel.clone(), began: Instant::now(), limit, thread: started.then_some((to, from)) }
    }

    fn ask(&self, path: &Path) -> Option<Look> {
        let (to, from) = self.thread.as_ref()?;
        to.send(path.to_path_buf()).ok()?;
        loop {
            let left = self.limit.checked_sub(self.began.elapsed()).filter(|_| !self.cancel.is_cancelled())?;
            match from.recv_timeout(left.min(Duration::from_millis(20))) {
                Ok(look) => return Some(look),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return None,
            }
        }
    }
}

impl Disk for Looks {
    fn look(&mut self, path: &Path) -> Look {
        // Nothing outside the scanned folder is looked at, and a name that is no Unicode is not in the
        // file as it is on the disk.
        if !path.starts_with(&self.root) || path.components().any(|c| c == Component::ParentDir) || path.to_string_lossy().contains('\u{FFFD}') {
            return Look::CannotTell;
        }
        self.ask(path).unwrap_or_else(|| {
            // A late answer would be taken for that of the next path.
            self.thread = None;
            Look::CannotTell
        })
    }

    fn elapsed(&self) -> Duration {
        self.began.elapsed()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pro::candidates::saved::tests::{cand, group, scan};
    use crate::pro::candidates::saved::Saved;
    use crate::pro::candidates::{GroupKind, Level};
    use crate::testenv::TempDir;

    /// Made-up answers; every look takes `each`.
    struct Fake<'a> {
        answer: &'a dyn Fn(&str) -> Look,
        asked: Vec<String>,
        each: Duration,
        cancel_at: Option<(usize, Cancel)>,
    }

    impl Disk for Fake<'_> {
        fn look(&mut self, path: &Path) -> Look {
            self.asked.push(path.to_str().unwrap().into());
            if let Some((n, c)) = &self.cancel_at {
                if self.asked.len() == *n {
                    c.cancel();
                }
            }
            (self.answer)(path.to_str().unwrap())
        }
        fn elapsed(&self) -> Duration {
            self.each * self.asked.len() as u32
        }
    }

    fn fake(answer: &dyn Fn(&str) -> Look) -> Fake<'_> {
        Fake { answer, asked: vec![], each: Duration::ZERO, cancel_at: None }
    }

    /// a to e, the largest first; `dup` is a duplicate with `kept/dup` as the copy that stays.
    fn rows() -> Saved {
        let large = group(GroupKind::LargeUntouched, ["a", "b", "c", "d", "e"].iter().zip([9, 8, 7, 6, 5]).map(|(p, n)| cand(p, n, Level::CheckFirst)).collect());
        Saved::new(&scan(1), &[large, group(GroupKind::Duplicates, vec![cand("dup", 1, Level::CheckFirst)])], None)
    }

    /// The rows with whether they were checked, how many are gone, why some were not checked, the rest.
    type Seen = (Vec<(String, bool)>, Option<u64>, Option<Unchecked>, usize);

    fn run(limit: usize, disk: &mut Fake) -> Option<Seen> {
        let s = rows();
        let cancel = disk.cancel_at.as_ref().map(|(_, c)| c.clone()).unwrap_or_default();
        let c = check(&s.rows.iter().collect::<Vec<_>>(), limit, Path::new("root"), disk, &cancel)?;
        Some((c.rows.iter().map(|(r, there)| (r.path.clone(), *there)).collect(), c.gone, c.unchecked, c.rest))
    }

    fn all(names: &[&str], there: bool) -> Vec<(String, bool)> {
        names.iter().map(|n| (n.to_string(), there)).collect()
    }

    fn unless(gone: &'static [&'static str]) -> impl Fn(&str) -> Look {
        move |p| if gone.contains(&p) { Look::Gone } else { Look::There }
    }

    #[test]
    fn what_is_gone_is_left_out_and_the_list_is_filled_with_what_is_there() {
        let answer = unless(&["a", "c"]);
        let mut disk = fake(&answer);
        assert_eq!(run(2, &mut disk), Some((all(&["b", "d"], true), Some(2), None, 2)));
        assert_eq!(disk.asked, ["root", "a", "b", "c", "d", "root"], "no more than it needs");
        assert_eq!(run(9, &mut fake(&answer)), Some((all(&["b", "d", "e", "dup"], true), Some(2), None, 0)));
        assert_eq!(run(6, &mut fake(&unless(&[]))).unwrap().3, 0);
        // Nothing listed: nothing is looked at.
        let mut disk = fake(&answer);
        let none = check(&[], 5, Path::new("root"), &mut disk, &Cancel::new()).unwrap();
        assert_eq!((none.rows.len(), none.gone, none.unchecked, disk.asked.len()), (0, None, None, 0));
    }

    #[test]
    fn a_duplicate_needs_the_copy_that_stays() {
        for gone in [&["dup"][..], &["kept/dup"], &["kept\\dup"]] {
            let answer = |p: &str| if gone.contains(&p) { Look::Gone } else { Look::There };
            if gone[0].contains('\\') != cfg!(windows) && gone[0] != "dup" {
                continue;
            }
            assert_eq!(run(9, &mut fake(&answer)), Some((all(&["a", "b", "c", "d", "e"], true), Some(1), None, 0)), "{gone:?}");
        }
        // Not known of either: it stays, unchecked.
        for odd in ["dup", "kept"] {
            let answer = |p: &str| if p.starts_with(odd) { Look::CannotTell } else { Look::There };
            let (rows, gone, why, _) = run(9, &mut fake(&answer)).unwrap();
            assert_eq!((rows.last(), gone, why), (Some(&("dup".to_string(), false)), Some(0), Some(Unchecked::Unclear)), "{odd}");
        }
    }

    #[test]
    fn cannot_tell_is_not_gone() {
        let answer = |p: &str| if p == "b" { Look::CannotTell } else { Look::There };
        let (rows, gone, why, _) = run(3, &mut fake(&answer)).unwrap();
        assert_eq!((rows, gone, why), (vec![("a".into(), true), ("b".into(), false), ("c".into(), true)], Some(0), Some(Unchecked::Unclear)));
    }

    #[test]
    fn a_root_that_is_not_there_says_nothing_about_the_rows() {
        for (root, why) in [(Look::Gone, Unchecked::Root), (Look::CannotTell, Unchecked::NoAnswer)] {
            let answer = |p: &str| if p == "root" { root } else { Look::Gone };
            let mut disk = fake(&answer);
            assert_eq!(run(4, &mut disk), Some((all(&["a", "b", "c", "d"], false), None, Some(why), 2)));
            assert_eq!(disk.asked, ["root"]);
            // Lost after the first look at it.
            let looks = std::cell::Cell::new(0);
            let answer = |p: &str| {
                looks.set(looks.get() + usize::from(p == "root"));
                match p {
                    "root" if looks.get() == 1 => Look::There,
                    "root" => root,
                    "a" => Look::There,
                    _ => Look::Gone,
                }
            };
            assert_eq!(run(4, &mut fake(&answer)), Some((all(&["a", "b", "c", "d"], false), None, Some(why), 2)));
            assert_eq!(looks.get(), 2);
        }
    }

    #[test]
    fn when_the_time_is_over_the_rest_is_shown_unchecked() {
        // The root, a and b take all of it.
        let mut disk = Fake { each: LIMIT / 3, ..fake(&|_| Look::There) };
        assert_eq!(run(4, &mut disk), Some((vec![("a".into(), true), ("b".into(), true), ("c".into(), false), ("d".into(), false)], Some(0), Some(Unchecked::Time), 2)));
        assert_eq!(disk.asked, ["root", "a", "b"]);
        // Then the last look at the root has no answer either, so what looked gone is not known to be.
        let looks = std::cell::Cell::new(0);
        let answer = |p: &str| {
            looks.set(looks.get() + 1);
            if looks.get() > 3 { Look::CannotTell } else if p == "root" { Look::There } else { Look::Gone }
        };
        let mut disk = Fake { each: LIMIT / 3, ..fake(&answer) };
        assert_eq!(run(4, &mut disk), Some((all(&["a", "b", "c", "d"], false), None, Some(Unchecked::Time), 2)));
        assert_eq!(disk.asked, ["root", "a", "b", "root"]);
        let mut disk = Fake { each: LIMIT, ..fake(&|_| Look::CannotTell) };
        assert_eq!(run(1, &mut disk).unwrap().2, Some(Unchecked::Time), "the root did not answer in time");
    }

    #[test]
    fn a_cancel_ends_it() {
        for (n, answer) in [(1, Look::There), (1, Look::Gone), (2, Look::There), (3, Look::Gone), (8, Look::Gone)] {
            let answer = move |p: &str| if p == "root" && n > 1 { Look::There } else { answer };
            let mut disk = Fake { cancel_at: Some((n, Cancel::new())), ..fake(&answer) };
            assert_eq!(run(9, &mut disk), None, "at look {n}");
            assert_eq!(disk.asked.len(), n);
        }
    }

    #[test]
    fn only_not_found_is_gone() {
        assert_eq!(meaning(Ok(())), Look::There);
        let missing = std::fs::symlink_metadata(TempDir::new("meaning").join("x")).map(|_| ());
        assert_eq!(meaning(missing), Look::Gone);
        for kind in [ErrorKind::PermissionDenied, ErrorKind::TimedOut, ErrorKind::InvalidInput, ErrorKind::NotADirectory, ErrorKind::Other] {
            assert_eq!(meaning(Err(kind.into())), Look::CannotTell, "{kind:?}");
        }
        if cfg!(windows) {
            // Not found, path not found; then no such drive, network path or share, and a drive not ready.
            for (code, want) in [(2, Look::Gone), (3, Look::Gone), (15, Look::CannotTell), (53, Look::CannotTell), (67, Look::CannotTell), (21, Look::CannotTell)] {
                assert_eq!(meaning(Err(io::Error::from_raw_os_error(code))), want, "{code}");
            }
        }
    }

    /// The real look, on files of its own.
    #[test]
    fn a_look_at_the_disk() {
        let dir = TempDir::new("looks");
        std::fs::write(dir.join("file"), "x").unwrap();
        std::fs::create_dir(dir.join("folder")).unwrap();
        let mut disk = Looks::new(dir.path(), &Cancel::new());
        for (path, want) in [(dir.to_path_buf(), Look::There), (dir.join("file"), Look::There), (dir.join("folder"), Look::There), (dir.join("none"), Look::Gone), (dir.join("none").join("x"), Look::Gone), (dir.join("a\u{FFFD}"), Look::CannotTell), (dir.join("folder").join("..").join("file"), Look::CannotTell), (dir.join("..").join("x"), Look::CannotTell), (dir.path().parent().unwrap().to_path_buf(), Look::CannotTell), ("file".into(), Look::CannotTell)] {
            assert_eq!(disk.look(&path), want, "{path:?}");
        }
        if cfg!(windows) {
            assert_eq!(disk.look(&dir.join("file.")), Look::Gone, "another name than `file`");
        }
        #[cfg(unix)]
        {
            // The link itself, not what it points to; and a pipe would make an open wait.
            std::os::unix::fs::symlink(dir.join("none"), dir.join("link")).unwrap();
            let pipe = std::ffi::CString::new(dir.join("pipe").to_str().unwrap()).unwrap();
            assert_eq!(unsafe { libc::mkfifo(pipe.as_ptr(), 0o600) }, 0);
            assert_eq!((disk.look(&dir.join("link")), disk.look(&dir.join("pipe"))), (Look::There, Look::There));
        }
    }

    /// Whatever the system would say of such a path, it is not asked.
    #[test]
    fn a_path_that_climbs_out_is_not_looked_at() {
        static RUNNING: AtomicUsize = AtomicUsize::new(0);
        let mut disk = Looks::with(Path::new("r"), &Cancel::new(), LIMIT, &RUNNING, |_| Ok(()));
        assert_eq!(disk.look(&Path::new("r").join("..").join("x")), Look::CannotTell);
        assert_eq!(disk.look(&Path::new("r").join("x")), Look::There);
    }

    /// A drive that does not answer: the call goes on, and calls after it start no thread without end.
    #[test]
    fn a_look_that_hangs_is_left_alone() {
        static RUNNING: AtomicUsize = AtomicUsize::new(0);
        let (free, held) = channel::<()>();
        let held = std::sync::Arc::new(std::sync::Mutex::new(held));
        let hangs = |limit, cancel: &Cancel| {
            let held = held.clone();
            Looks::with(Path::new("r"), cancel, limit, &RUNNING, move |_| {
                let _ = held.lock().unwrap().recv();
                Ok(())
            })
        };
        let mut threads = Vec::new();
        for _ in 0..MAX_THREADS {
            let mut disk = hangs(Duration::from_millis(30), &Cancel::new());
            assert_eq!(disk.look(Path::new("r")), Look::CannotTell);
            assert!(disk.thread.is_none() && disk.elapsed() < Duration::from_secs(30));
            assert_eq!(disk.look(Path::new("r/x")), Look::CannotTell);
            threads.push(disk);
        }
        assert_eq!(RUNNING.load(Ordering::Acquire), MAX_THREADS);
        assert!(hangs(Duration::from_secs(3600), &Cancel::new()).thread.is_none(), "one more would hang too");
        assert_eq!(RUNNING.load(Ordering::Acquire), MAX_THREADS);
        // All answer at last, and there is room again.
        drop(free);
        let began = Instant::now();
        while RUNNING.load(Ordering::Acquire) > 0 {
            assert!(began.elapsed() < Duration::from_secs(60), "a thread did not end");
            std::thread::sleep(Duration::from_millis(2));
        }
        // A cancel ends the wait long before the limit.
        let (_free, held) = channel::<()>();
        let cancel = Cancel::new();
        cancel.cancel();
        let held = std::sync::Mutex::new(held);
        let mut disk = Looks::with(Path::new("r"), &cancel, Duration::from_secs(3600), &RUNNING, move |_| {
            let _ = held.lock().unwrap().recv();
            Ok(())
        });
        assert_eq!(disk.look(Path::new("r")), Look::CannotTell);
    }
}
