//! `get_cleanup_candidates`: what the app last worked out in Disk Space, Candidates, from the file it
//! wrote then ([`crate::pro::candidates::saved`]). Pure: what the file gave is passed in. No disk is
//! scanned and no candidate is looked at here.
//!
//! - **Rule 116, a list from the past, and never a permission.** The result has the time the scan
//!   finished, in UTC, with its age, and says that files can have changed since. It repeats that
//!   these are candidates and that only the person can delete them, in TMOP itself. Each item keeps
//!   the level TMOP gave it; one the delete check warns about says so. "No scan" and "not readable"
//!   (with the reason) are told apart, and neither is an empty list. The totals of a category count
//!   all its items, whatever the list leaves out.
//! - **Rule 117, whose name it is.** At `numbers` there are only totals, times and what was not
//!   read. At `names` an item that belongs to a program (a folder left in the app data folders, a
//!   setup file) shows its own name, never the folder it is in; of every other item, and of one
//!   that is a personal file ([`Level::YourDecision`]), only the file extension. The reason is
//!   TMOP's own fixed text. At `paths` the path and the reason in full.

use super::findings::shape;
use super::{count, cut_note, fit, limit, ToolError, LIST_BYTES};
use crate::pro::candidates::saved::{Category, LastScan, Row, Saved, State, Why};
use crate::pro::candidates::{file_kind, FileKind, GroupKind, Level};
use crate::snapshot::{output, Figure, Gate, Privacy, Text};
use serde_json::{Map, Value};

pub const DEFAULT_LIMIT: usize = 50;
/// The rows the file keeps of each category and level, so the largest of any choice are there.
pub const MAX_LIMIT: usize = crate::pro::candidates::saved::ROWS_PER_LEVEL;

/// The arguments of `get_cleanup_candidates`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ask {
    pub levels: Vec<Level>,
    pub limit: usize,
}

impl Ask {
    pub fn from_args(args: &Map<String, Value>) -> Result<Ask, ToolError> {
        const WRONG: &str = "safety must be a list of safe_to_remove, check_first or your_decision";
        let levels = match args.get("safety") {
            None => Level::ALL.to_vec(),
            Some(v) => {
                let asked = v.as_array().filter(|a| !a.is_empty()).ok_or_else(|| ToolError::new(WRONG))?;
                if asked.iter().any(|w| !Level::ALL.iter().any(|l| w.as_str() == Some(l.id()))) {
                    return Err(ToolError::new(WRONG));
                }
                Level::ALL.into_iter().filter(|l| asked.iter().any(|w| w.as_str() == Some(l.id()))).collect()
            }
        };
        Ok(Ask { levels, limit: limit(args, DEFAULT_LIMIT, MAX_LIMIT) })
    }
}

output! {
    /// The result of `get_cleanup_candidates`.
    pub struct Cleanup {
        pub privacy: Privacy,
        pub read_at_utc: Text,
        /// "a scan", "no scan" or "not readable".
        pub state: Text,
        pub explanation: Text,
        /// What a candidate is and who can delete it.
        pub rule: Text,
        /// The scan the candidates are from.
        pub scan: Option<ScanLine>,
        /// All candidates of the scan, whatever was asked for.
        pub categories: Figure<Vec<CategoryLine>>,
        /// The safety levels the list is about.
        pub safety_asked: Vec<Text>,
        /// How many entries of the asked levels there are, and how many of them are in the list.
        pub total: Figure<u64>,
        pub shown: u64,
        pub cut: bool,
        pub note: Option<Text>,
        /// The largest first.
        pub candidates: Figure<Vec<Line>>,
    }

    pub struct ScanLine {
        pub finished_utc: Text,
        /// Not readable when the scan is dated after this PC's clock.
        pub age_minutes: Figure<u64>,
        /// "a whole drive" or "one folder and what is in it".
        pub covers: Text,
        pub folder: Figure<Text>,
        /// Folders the scan could not read: what is in them is not among the candidates.
        pub folders_not_read: u64,
    }

    pub struct CategoryLine {
        pub category: Text,
        pub title: Text,
        /// "worked out", "not compared", "not readable" or "not available on this system".
        pub state: Text,
        /// Why it was not worked out.
        pub reason: Option<Figure<Text>>,
        /// What was not looked at.
        pub left_out: Option<Figure<Text>>,
        /// Items the delete check protects: they are no candidates and not in the totals.
        pub protected: Figure<u64>,
        pub totals: Figure<Vec<TotalLine>>,
    }

    pub struct TotalLine {
        pub safety: Text,
        pub count: u64,
        pub bytes: u64,
    }

    /// One candidate.
    pub struct Line {
        pub category: Text,
        /// "safe_to_remove", "check_first" or "your_decision".
        pub safety: Text,
        /// Why it is a candidate, in TMOP's fixed words.
        pub reason: Text,
        /// The delete check has a concern about it.
        pub delete_check_warns: bool,
        pub size_bytes: u64,
        pub last_changed_utc: Figure<Text>,
        pub unchanged_days: Figure<u64>,
        pub is_folder: bool,
        pub name: Figure<Text>,
        /// The ending of a file's name; `null` for a folder and for a file without one.
        pub extension: Option<Figure<Text>>,
        pub path: Figure<Text>,
        /// The reason as TMOP shows it, with the names in it.
        pub reason_in_full: Figure<Text>,
    }
}

pub const RULE: &str = "These are candidates, not files to delete: TMOP only suggests them. Only the person at the computer can delete them, in TMOP itself (Disk Space, Candidates), where TMOP checks each one again first. No tool of this server can delete anything. safe_to_remove: TMOP knows what it is and that nothing needs it. check_first: probably not needed, but the person has to look first. your_decision: a personal file, which TMOP does not judge.";
pub const NO_SCAN: &str = "There is no scan in TMOP's data folder yet, so nothing is known about what could be cleaned up. The person can make one in TMOP: Disk Space, Scan, then Candidates. This server never scans a disk.";
const SINCE: &str = "This server did not look at the disk: files can have changed, come or gone since. The totals of the categories count all their items; an item can be in more than one category, so do not add them up.";
const AFTER_CLOCK: &str = "It is dated after this PC's clock, so the clock was changed and the age of the scan is not known.";
const NUMBERS: &str = "the privacy level leaves the list out: the totals are in categories";
const CUT: &str = "showing the largest {} of {} entries; ask for fewer safety levels or a larger limit (at most 200)";
const FIRST_TOO_LARGE: &str = "the first of {} entries alone is larger than this server sends in one list, or the file keeps none, so none is shown";

fn not_readable(why: Why) -> &'static str {
    match why {
        Why::Denied => "The file with the candidates of the last scan could not be read: access denied. It is not known whether there are any.",
        Why::System => "The file with the candidates of the last scan could not be read: the system reported an error. It is not known whether there are any.",
        Why::NotAFile => "The file with the candidates of the last scan could not be read: something else has its name. It is not known whether there are any.",
        Why::TooLarge => "The file with the candidates of the last scan could not be read: it is larger than TMOP writes it. It is not known whether there are any.",
        Why::Damaged => "The file with the candidates of the last scan could not be read: it is damaged or not as TMOP writes it. It is not known whether there are any; opening Candidates after a new scan in TMOP writes it again.",
        Why::Newer => "The file with the candidates of the last scan could not be read: a newer version of TMOP wrote it. It is not known whether there are any.",
    }
}

/// Reasons and notes of the candidate groups, `{}` for a number: TMOP's own words without a name
/// in them, so shown at every level. A note is several of them one after the other.
const PARTS: &[&str] = &[
    ". ",
    ", ",
    "{} folder could not be read",
    "{} folders could not be read",
    "Not looked at: ",
    "Not compared: ",
    "Only the biggest {} are listed",
    "files in program folders ({})",
    "cloud or offline files ({})",
    "hidden files ({})",
    "programs and files in program folders ({})",
    "keys, wallets, password databases and mail stores ({})",
    "files that could not be read ({})",
    "files changed since the scan ({})",
    "protected files ({})",
    "files with extra data streams ({})",
    "other names of the same file ({})",
    "folders that could not be read ({})",
    "files under {} MB",
    "The app data folders are not inside the scanned folder",
    "Downloads and the Desktop are not inside the scanned folder",
    "Not available on this system yet",
];

/// `s` written again from [`PARTS`]; `None` when anything else is in it.
fn own_words(s: &str) -> Option<Text> {
    let (shape, numbers) = shape(s)?;
    let (mut rest, mut numbers, mut out) = (shape.as_str(), numbers.as_slice(), Vec::new());
    while !rest.is_empty() {
        let part = PARTS.iter().find(|p| rest.starts_with(**p))?;
        let (own, later) = numbers.split_at_checked(part.matches("{}").count())?;
        out.push(Text::filled(part, own));
        (rest, numbers) = (&rest[part.len()..], later);
    }
    Some(Text::joined(&out, ""))
}

/// A reason or note at the level in force.
fn words(s: &str, g: &Gate) -> Figure<Text> {
    // What the system said about a list is in the last two: its kind is said at every level.
    if let Some(t) = own_words(s) {
        Figure::known(t)
    } else if g.privacy != Privacy::Numbers {
        g.sentence(s)
    } else if s.starts_with("The installed apps could not be read") {
        Figure::known(Text::fixed("The installed apps could not be read"))
    } else if s.starts_with("Could not read: ") {
        Figure::known(Text::fixed("Services, drivers, startup entries or running programs could not be read, and without them TMOP cannot tell what is left over"))
    } else {
        Figure::withheld()
    }
}

fn category(c: &Category, g: &Gate) -> CategoryLine {
    let worked_out = c.state == State::WorkedOut;
    let totals = c.totals.iter().map(|t| TotalLine { safety: Text::fixed(t.level.id()), count: t.count, bytes: t.bytes }).collect();
    CategoryLine {
        category: Text::fixed(c.category.id()),
        title: Text::fixed(c.category.title()),
        state: Text::fixed(match c.state {
            State::WorkedOut => "worked out",
            State::NotCompared => "not compared",
            State::NotAvailable => "not available on this system",
            State::NotRead => "not readable",
        }),
        reason: match c.state {
            State::WorkedOut => None,
            State::NotCompared => Some(Figure::known(Text::fixed("The person has not compared the files of this scan: TMOP does that only when asked, in Disk Space, Candidates"))),
            _ if c.why.trim().is_empty() => Some(Figure::not_readable()),
            _ => Some(words(&c.why, g)),
        },
        left_out: (!c.note.trim().is_empty()).then(|| words(&c.note, g)),
        protected: if worked_out { Figure::known(c.protected) } else { Figure::not_readable() },
        totals: if worked_out { Figure::known(totals) } else { Figure::not_readable() },
    }
}

/// The last part of a path, whichever way the slashes go.
fn last_part(path: &str) -> &str {
    path.trim_end_matches(['\\', '/']).rsplit(['\\', '/']).next().unwrap_or_default()
}

/// The ending of a file name: 1 to 8 letters and digits after its last dot.
fn extension(name: &str) -> Option<&str> {
    name.rsplit_once('.').filter(|(stem, e)| !stem.is_empty() && (1..=8).contains(&e.len()) && e.bytes().all(|b| b.is_ascii_alphanumeric())).map(|(_, e)| e)
}

/// Whether an item belongs to a program, so its name may be shown at `names` (rule 117). What is
/// not clearly one is a person's own.
fn belongs_to_a_program(r: &Row) -> bool {
    r.level != Level::YourDecision
        && match r.category {
            GroupKind::Leftovers => true,
            // Archives and disk images in Downloads can be anything.
            GroupKind::OldInstallers => file_kind(last_part(&r.path)) == Some(FileKind::Installer),
            GroupKind::LargeUntouched | GroupKind::Duplicates => false,
        }
}

fn reason(r: &Row) -> Text {
    let why = match r.category {
        GroupKind::Leftovers => "TMOP found no installed app, service, startup entry or running program for this folder; it may still hold the data of an app",
        GroupKind::OldInstallers if r.level == Level::SafeToRemove => "the setup file of an app that is installed already, in the same or a newer version (compared by name and version)",
        GroupKind::OldInstallers => match file_kind(last_part(&r.path)) {
            Some(FileKind::Installer) => "a setup file that has been there for a long time",
            Some(FileKind::DiskImage) => "a disk image that has been there for a long time",
            _ => "an archive that has been there for a long time; it may be the only copy of what is in it",
        },
        GroupKind::LargeUntouched => "a large file not changed for at least a year; it may still be in use",
        GroupKind::Duplicates => "another file with the same content was found and stays",
    };
    let warns = r.warned.then(|| Text::fixed("; TMOP's delete check warns about it, so look at it in TMOP first"));
    Text::joined(&[Some(Text::fixed(why)), warns].into_iter().flatten().collect::<Vec<_>>(), "")
}

fn line(r: &Row, now: i64, g: &Gate) -> Line {
    let name = last_part(&r.path);
    let shown = g.privacy == Privacy::Paths || belongs_to_a_program(r);
    Line {
        category: Text::fixed(r.category.id()),
        safety: Text::fixed(r.level.id()),
        reason: reason(r),
        delete_check_warns: r.warned,
        size_bytes: r.size,
        last_changed_utc: r.changed.map_or_else(Figure::not_readable, |t| Figure::known(Text::utc(t))),
        unchanged_days: Figure::measured(r.changed.and_then(|t| u64::try_from(now - t).ok()).map(|s| s / 86_400)),
        is_folder: r.is_dir,
        name: if shown { g.value(name) } else { Figure::withheld() },
        extension: if r.is_dir { None } else { extension(name).map(|e| g.name(e)) },
        path: g.path(Some(&r.path)),
        reason_in_full: if g.privacy == Privacy::Paths { g.sentence(&r.reason) } else { Figure::withheld() },
    }
}

/// "3 days", for the sentence about the scan.
fn ago(minutes: u64) -> Text {
    let (n, one, many) = match minutes {
        0..120 => (minutes, "{} minute ago.", "{} minutes ago."),
        120..2880 => (minutes / 60, "{} hour ago.", "{} hours ago."),
        _ => (minutes / 1440, "{} day ago.", "{} days ago."),
    };
    Text::counts(if n == 1 { one } else { many }, &[n])
}

fn of_scan(s: &Saved, ask: &Ask, now: i64, g: &Gate) -> Cleanup {
    let age = u64::try_from(now - s.scan_finished).ok().map(|secs| secs / 60);
    let finished = Text::utc(s.scan_finished);
    let explanation = [Text::fixed("The candidates are from the last scan TMOP worked them out for. It finished at"), finished.clone(), age.map_or(Text::fixed(AFTER_CLOCK), ago), Text::fixed(SINCE)];
    let asked = || s.categories.iter().flat_map(|c| &c.totals).filter(|t| ask.levels.contains(&t.level));
    let total = asked().fold(0u64, |n, t| n.saturating_add(t.count));
    // Past the rows the file keeps of a level, the next largest may be one it left out.
    let kept = if asked().any(|t| t.count > count(s.rows_per_level)) { s.rows_per_level } else { ask.limit };
    let most = ask.limit.min(kept);
    let numbers = g.privacy == Privacy::Numbers;
    let picked = s.rows.iter().filter(|r| !numbers && ask.levels.contains(&r.level)).take(most);
    let lines = fit(picked.map(|r| line(r, now, g)).collect(), most, LIST_BYTES);
    let shown = count(lines.len());
    Cleanup {
        privacy: g.privacy,
        read_at_utc: Text::utc(now),
        state: Text::fixed("a scan"),
        explanation: Text::joined(&explanation, " "),
        rule: Text::fixed(RULE),
        scan: Some(ScanLine {
            finished_utc: finished,
            age_minutes: Figure::measured(age),
            covers: Text::fixed(if s.whole_drive { "a whole drive" } else { "one folder and what is in it" }),
            folder: g.path(Some(&s.root)),
            folders_not_read: s.folders_not_read,
        }),
        categories: Figure::known(s.categories.iter().map(|c| category(c, g)).collect()),
        safety_asked: ask.levels.iter().map(|l| Text::fixed(l.id())).collect(),
        total: Figure::known(total),
        shown,
        cut: shown < total,
        note: if numbers && total > 0 { Some(Text::fixed(NUMBERS)) } else { cut_note(shown, total, CUT, FIRST_TOO_LARGE) },
        candidates: if numbers { Figure::withheld() } else { Figure::known(lines) },
    }
}

/// The result from what the file gave.
pub fn build(last: &LastScan, ask: &Ask, now: i64, g: &Gate) -> Cleanup {
    let (state, explanation) = match last {
        LastScan::Scan(s) => return of_scan(s, ask, now, g),
        LastScan::None => ("no scan", NO_SCAN),
        LastScan::NotReadable(why) => ("not readable", not_readable(*why)),
    };
    Cleanup {
        privacy: g.privacy,
        read_at_utc: Text::utc(now),
        state: Text::fixed(state),
        explanation: Text::fixed(explanation),
        rule: Text::fixed(RULE),
        scan: None,
        categories: Figure::not_readable(),
        safety_asked: ask.levels.iter().map(|l| Text::fixed(l.id())).collect(),
        total: Figure::not_readable(),
        shown: 0,
        cut: false,
        note: None,
        candidates: Figure::not_readable(),
    }
}
