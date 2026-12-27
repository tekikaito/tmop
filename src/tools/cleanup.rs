//! `get_cleanup_candidates`: what the app last worked out in Disk Space, Candidates, from the file it
//! wrote then ([`crate::pro::candidates::saved`]). Pure: what the file gave and what a look at an item
//! gave ([`super::presence`]) are passed in.
//!
//! - **Rule 116, a list from the past, and never a permission.** The result has the time the scan
//!   finished, in UTC, with its age. The sizes are those of that scan, the reasons and totals those of when
//!   TMOP last worked the candidates out for it, and are said to be. It repeats that these are candidates and that only the person can delete them, in TMOP
//!   itself. Each item keeps the level TMOP gave it; one the delete check warns about says so.
//!   "Switched off", "no scan" and "not readable" (with the reason) are told apart, and none is an
//!   empty list. Before an item is listed there is a look whether it is still there: no scan, no file
//!   opened, only the items of the file. What is gone is left out and counted, and so is a duplicate
//!   whose copy that was to stay is gone. Where the look cannot tell (the scanned folder is not
//!   there, the system gives another error, the time is over) the item stays, marked as not checked.
//! - **Rule 117, whose name it is.** At `numbers` there are only totals, times and what was not
//!   read, and nothing is looked at. At `names` an item that belongs to a program (a folder left in
//!   the app data folders, a setup file) shows its own name, never the folder it is in; of every
//!   other item, and of one that is a personal file ([`Level::YourDecision`]), only the file
//!   extension, and that only when it is a known one ([`EXTENSIONS`]). The reason is TMOP's own fixed
//!   text. At `paths` the path and the reason in full.

use super::findings::shape;
use super::presence::{check, Checked, Disk, Unchecked};
use super::{count, fit, limit, ToolError, LIST_BYTES};
use crate::pro::candidates::saved::{name_of, Category, LastScan, Row, Saved, State, Why};
use crate::mcp::Cancel;
use crate::pro::candidates::{file_kind, FileKind, GroupKind, Level};
use crate::snapshot::{output, Figure, Gate, Privacy, Text};
use serde_json::{Map, Value};
use std::path::Path;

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
        /// "a scan", "no scan", "switched off" or "not readable".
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
        /// How many entries of the asked levels TMOP worked out, and how many are in the list.
        pub total_worked_out: Figure<u64>,
        pub shown: u64,
        /// Entries left out because a look found them gone; "not readable" when nothing was looked at.
        pub left_out_gone: Figure<u64>,
        /// Entries in the list of which it is not known whether they are still there.
        pub not_checked: u64,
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
        /// "worked out", "not readable" or "not available on this system"; duplicates also "not
        /// compared", "comparison stopped" or "comparison failed".
        pub state: Text,
        /// Why it was not worked out.
        pub reason: Option<Figure<Text>>,
        /// What was not looked at.
        pub left_out: Option<Figure<Text>>,
        /// Items the delete check protects: they are no candidates and not in the totals.
        pub protected: Figure<u64>,
        pub totals_worked_out: Figure<Vec<TotalLine>>,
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
        /// It was looked for now and is there; `false`: that is not known.
        pub still_there_checked: bool,
        /// Why it was a candidate, in TMOP's fixed words.
        pub reason: Text,
        /// The delete check has a concern about it.
        pub delete_check_warns: bool,
        /// Size and change as the scan found them.
        pub size_bytes: u64,
        pub last_changed_utc: Figure<Text>,
        pub unchanged_days_at_scan: Figure<u64>,
        pub is_folder: bool,
        pub name: Figure<Text>,
        /// The ending of a file's name, withheld when TMOP does not know it; `null` for a folder and for
        /// a file without one.
        pub extension: Option<Figure<Text>>,
        pub path: Figure<Text>,
        /// The reason as TMOP shows it, with the names in it.
        pub reason_in_full: Figure<Text>,
    }
}

pub const RULE: &str = "These are candidates, not files to delete: TMOP only suggests them. Only the person at the computer can delete them, in TMOP itself (Disk Space, Candidates), where TMOP checks each one again first. No tool of this server can delete anything. safe_to_remove: TMOP knows what it is and that nothing needs it. check_first: probably not needed, but the person has to look first. your_decision: a personal file, which TMOP does not judge.";
pub const NO_SCAN: &str = "There is no list of clean-up candidates in TMOP's data folder yet, so nothing is known about what could be cleaned up. TMOP writes it when the person makes a scan (Disk Space, Scan) and then opens Candidates. This server never scans a disk.";
const SINCE: &str = "The sizes are those of that scan. The reasons and totals are those of when TMOP last worked the candidates out for it: when the person first looked at them, and again when the person looked after deleting something in TMOP. Files can have changed since. The totals count all items of that time, also ones that are gone since; an item can be in more than one category, so do not add them up.";
const LOOKED: &str = "This server scanned nothing and opened no file: it only looked whether the entries of the list are still there.";
const NOT_LOOKED: &str = "This server did not look at the disk.";
const NO_ROOT: &str = "The scanned folder cannot be reached now, so it is not known whether the entries are still there.";
const NO_ANSWER: &str = "It could not be checked now whether the entries are still there.";
const NO_TIME: &str = "Looking whether the entries are still there took too long, so it is not known of those with still_there_checked false.";
const UNCLEAR: &str = "The system did not say of every entry whether it is still there: it is not known of those with still_there_checked false.";
const AFTER_CLOCK: &str = "It is dated after this PC's clock, so the clock was changed and the age of the scan is not known.";
const NUMBERS: &str = "the privacy level leaves the list out: the totals are in categories";
pub const OFF: &str = "TMOP keeps no list of clean-up candidates: that is switched off, so nothing is known here about what could be cleaned up. The person can switch it on in TMOP: Settings, History, \"Keep the list of clean-up candidates\". From then on TMOP writes the list when the person makes a scan (Disk Space, Scan) and then opens Candidates.";

fn not_readable(why: Why) -> &'static str {
    match why {
        Why::Denied => "The file with the candidates of the last scan could not be read: access denied. It is not known whether there are any.",
        Why::System => "The file with the candidates of the last scan could not be read: the system reported an error. It is not known whether there are any.",
        Why::NotAFile => "The file with the candidates of the last scan could not be read: something else has its name. It is not known whether there are any.",
        Why::TooLarge => "The file with the candidates of the last scan could not be read: it is larger than TMOP writes it. It is not known whether there are any.",
        Why::Damaged => "The file with the candidates of the last scan could not be read: it is damaged or not as TMOP writes it. It is not known whether there are any; opening Candidates after a new scan in TMOP writes it again.",
        Why::Settings => "TMOP's settings could not be read, so it is not known whether TMOP keeps a list of clean-up candidates. It is not known whether there are any.",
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
    "the duplicate search stopped unexpectedly",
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
            State::Cancelled => "comparison stopped",
            State::Failed => "comparison failed",
            State::NotAvailable => "not available on this system",
            State::NotRead => "not readable",
        }),
        reason: match c.state {
            State::WorkedOut => None,
            State::NotCompared => Some(Figure::known(Text::fixed("TMOP had no finished comparison of the files when it wrote this list: it compares them only when the person asks for it in Disk Space, Candidates"))),
            State::Cancelled => Some(Figure::known(Text::fixed("The comparison was stopped before it finished, and TMOP keeps nothing of an unfinished one"))),
            _ if c.why.trim().is_empty() => Some(Figure::not_readable()),
            _ => Some(words(&c.why, g)),
        },
        left_out: (!c.note.trim().is_empty()).then(|| words(&c.note, g)),
        protected: if worked_out { Figure::known(c.protected) } else { Figure::not_readable() },
        totals_worked_out: if worked_out { Figure::known(totals) } else { Figure::not_readable() },
    }
}

/// The endings of file names that are shown at `names`. What follows the last dot can also be part
/// of what a person wrote ("Letter to Dr.Miller"), so any other is withheld.
pub const EXTENSIONS: &[&str] = &[
    "3gp", "7z", "aac", "aax", "accdb", "ai", "aiff", "apk", "appx", "appxbundle", "arw", "avi", "avif", "avhdx", "bak", "bin", "blend", "bmp", "bz2", "cab", "cbr", "cbz", "cpio", "cr2", "cr3",
    "csv", "db", "dat", "deb", "dll", "dmg", "dmp", "dng", "doc", "docm", "docx", "dwg", "dxf", "epub", "etl", "evtx", "exe", "fbx", "flac", "flv", "gguf", "gho", "gif", "gpx", "gz", "h5", "heic",
    "heif", "htm", "html", "img", "indd", "ini", "ipa", "iso", "jar", "jpeg", "jpg", "json", "key", "log", "lz4", "m2ts", "m4a", "m4b", "m4v", "mbox", "mdb", "mid", "midi", "mkv", "mobi", "mov",
    "mp3", "mp4", "mpeg", "mpg", "msg", "msi", "msix", "msixbundle", "mts", "nef", "nrg", "obj", "odp", "ods", "odt", "ogg", "ogv", "old", "onnx", "opus", "orf", "ost", "ova", "ovf", "pak",
    "parquet", "pdb", "pdf", "pkg", "png", "ppt", "pptx", "prproj", "psb", "psd", "pst", "qcow2", "rar", "raw", "rpm", "rtf", "rw2", "safetensors", "sav", "sql", "sqlite", "srt", "stl", "svg",
    "swf", "sys", "tar", "tbz2", "tgz", "tib", "tibx", "tif", "tiff", "tmp", "ts", "txt", "txz", "vdi", "vhd", "vhdx", "vmdk", "vob", "wav", "wbfs", "webm", "webp", "wim", "wma", "wmv", "xls",
    "xlsm", "xlsx", "xml", "xz", "zip", "zst",
];

/// The ending of a file name, when it has one: a known one in TMOP's own words, any other as text of
/// the PC, which only `paths` shows.
fn extension(name: &str, g: &Gate) -> Option<Figure<Text>> {
    let (_, ext) = name.rsplit_once('.').filter(|(stem, ext)| !stem.is_empty() && !ext.is_empty())?;
    Some(match EXTENSIONS.iter().find(|e| ext.eq_ignore_ascii_case(e)) {
        Some(e) => Figure::known(Text::fixed(e)),
        None => g.path(Some(ext)),
    })
}

/// Whether an item belongs to a program, so its name may be shown at `names` (rule 117). What is
/// not clearly one is a person's own.
fn belongs_to_a_program(r: &Row) -> bool {
    r.level != Level::YourDecision
        && match r.category {
            GroupKind::Leftovers => true,
            // Archives and disk images in Downloads can be anything.
            GroupKind::OldInstallers => file_kind(name_of(&r.path)) == Some(FileKind::Installer),
            GroupKind::LargeUntouched | GroupKind::Duplicates => false,
        }
}

fn reason(r: &Row, there: bool) -> Text {
    let why = match r.category {
        GroupKind::Leftovers => "TMOP found no installed app, service, startup entry or running program for this folder; it may still hold the data of an app",
        GroupKind::OldInstallers if r.level == Level::SafeToRemove => "the setup file of an app that was already installed, in the same or a newer version (compared by name and version)",
        GroupKind::OldInstallers => match file_kind(name_of(&r.path)) {
            Some(FileKind::Installer) => "a setup file that had been there for a long time",
            Some(FileKind::DiskImage) => "a disk image that had been there for a long time",
            _ => "an archive that had been there for a long time; it may be the only copy of what is in it",
        },
        GroupKind::LargeUntouched => "a large file that had not changed for at least a year; it may still be in use",
        GroupKind::Duplicates if there => "when TMOP compared the files, another file had the same content; that one is still there too, but the contents were not compared again",
        GroupKind::Duplicates => "when TMOP compared the files, another file had the same content; it is not known whether both are still there, so this may be the only copy",
    };
    let warns = r.warned.then(|| Text::fixed("; TMOP's delete check warns about it, so look at it in TMOP first"));
    Text::joined(&[Some(Text::fixed(why)), warns].into_iter().flatten().collect::<Vec<_>>(), "")
}

fn line(r: &Row, there: bool, scanned: i64, g: &Gate) -> Line {
    let name = name_of(&r.path);
    let shown = g.privacy == Privacy::Paths || belongs_to_a_program(r);
    Line {
        category: Text::fixed(r.category.id()),
        safety: Text::fixed(r.level.id()),
        still_there_checked: there,
        reason: reason(r, there),
        delete_check_warns: r.warned,
        size_bytes: r.size,
        last_changed_utc: r.changed.map_or_else(Figure::not_readable, |t| Figure::known(Text::utc(t))),
        unchanged_days_at_scan: Figure::measured(r.changed.and_then(|t| u64::try_from(scanned - t).ok()).map(|s| s / 86_400)),
        is_folder: r.is_dir,
        name: if shown { g.value(name) } else { Figure::withheld() },
        extension: if r.is_dir { None } else { extension(name, g) },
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

/// What a list that is not whole says, `total` without what is gone. `more`: a larger limit would show more; `full`: the result has
/// no room for more. Otherwise the file has no more rows of which TMOP can say they come next.
fn cut(shown: u64, total: u64, ask: &Ask, more: bool, full: bool) -> Option<Text> {
    if shown >= total {
        return None;
    }
    let fewer = ask.levels.len() > 1;
    let said = if shown == 0 { Text::counts("none of the {} entries is shown", &[total]) } else { Text::counts("showing the largest {} of {} entries", &[shown, total]) };
    let hint = match (full, more, fewer) {
        (true, _, true) => "; the result has no room for more, so ask for fewer safety levels",
        (true, _, false) => "; the result has no room for more",
        (_, true, true) if ask.limit < MAX_LIMIT => "; ask for fewer safety levels or a larger limit (at most 200)",
        (_, true, false) if ask.limit < MAX_LIMIT => "; ask for a larger limit (at most 200)",
        (_, true, true) => "; a result lists at most 200, so ask for fewer safety levels",
        (_, true, false) => "; a result lists at most 200",
        (_, false, true) => "; the file TMOP keeps has no more for all of these safety levels, so ask for fewer of them",
        (_, false, false) => "; the file TMOP keeps has no more of them",
    };
    Some(Text::joined(&[said, Text::fixed(hint)], ""))
}

/// A result, and the row of TMOP's own list behind each of its [`Cleanup::candidates`], in their order. A row has what
/// the privacy level leaves out: it is for TMOP's window (rule 210) and never for a client or a model.
pub struct Listed {
    pub result: Cleanup,
    pub rows: Vec<Row>,
}

fn of_scan(s: &Saved, ask: &Ask, now: i64, g: &Gate, disk: impl FnOnce(&Path) -> Box<dyn Disk>, cancel: &Cancel) -> Option<Listed> {
    let age = u64::try_from(now - s.scan_finished).ok().map(|secs| secs / 60);
    let finished = Text::utc(s.scan_finished);
    let mut explanation = vec![Text::fixed("The candidates are from the last scan TMOP worked them out for. It finished at"), finished.clone(), age.map_or(Text::fixed(AFTER_CLOCK), ago), Text::fixed(SINCE)];
    let asked = || s.categories.iter().flat_map(|c| c.totals.iter().map(move |t| (c.category, t))).filter(|(_, t)| ask.levels.contains(&t.level));
    let total = asked().fold(0u64, |n, (_, t)| n.saturating_add(t.count));
    // Below the smallest row of a total that is not listed in full, the next largest may be one the
    // file left out.
    let smallest = |k: GroupKind, l: Level| s.rows.iter().rfind(|r| r.category == k && r.level == l).map_or(u64::MAX, |r| r.size);
    let floor = asked().filter(|(_, t)| t.rows < t.count).map(|(k, t)| smallest(k, t.level)).max().unwrap_or(0);
    let numbers = g.privacy == Privacy::Numbers;
    let sure: Vec<&Row> = s.rows.iter().filter(|r| !numbers && ask.levels.contains(&r.level) && r.size >= floor).collect();
    let looked = if sure.is_empty() {
        explanation.push(Text::fixed(NOT_LOOKED));
        Checked { rows: Vec::new(), gone: None, unchecked: None, rest: 0 }
    } else {
        let root = Path::new(&s.root);
        let looked = check(&sure, ask.limit, root, &mut *disk(root), cancel)?;
        explanation.push(Text::fixed(LOOKED));
        looked
    };
    match looked.gone {
        Some(1) => explanation.push(Text::fixed("1 entry is gone and left out; a duplicate also goes when the copy that was to stay is gone.")),
        Some(n) if n > 0 => explanation.push(Text::counts("{} entries are gone and left out; a duplicate also goes when the copy that was to stay is gone.", &[n])),
        _ => {}
    }
    explanation.extend(looked.unchecked.map(|why| {
        Text::fixed(match why {
            Unchecked::Root => NO_ROOT,
            Unchecked::NoAnswer => NO_ANSWER,
            Unchecked::Time => NO_TIME,
            Unchecked::Unclear => UNCLEAR,
        })
    }));
    let picked = looked.rows.len();
    let lines = fit(looked.rows.iter().map(|(r, there)| line(r, *there, s.scan_finished, g)).collect(), picked, LIST_BYTES);
    let shown = count(lines.len());
    let left = total.saturating_sub(looked.gone.unwrap_or(0));
    // The lines are the first of the looked-at rows.
    let rows = looked.rows.iter().take(lines.len()).map(|(r, _)| (*r).clone()).collect();
    let result = Cleanup {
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
        total_worked_out: Figure::known(total),
        shown,
        left_out_gone: if numbers { Figure::withheld() } else { Figure::measured(looked.gone) },
        not_checked: count(lines.iter().filter(|l| !l.still_there_checked).count()),
        cut: shown < left,
        note: if numbers && total > 0 { Some(Text::fixed(NUMBERS)) } else { cut(shown, left, ask, looked.rest > 0, lines.len() < picked) },
        candidates: if numbers { Figure::withheld() } else { Figure::known(lines) },
    };
    Some(Listed { result, rows })
}

/// The result from what the file gave. `disk` gives the one that looks at what is in the scanned folder;
/// it is asked for only when there is something to look at. `None` when `cancel` was raised.
pub fn build(last: &LastScan, ask: &Ask, now: i64, g: &Gate, disk: impl FnOnce(&Path) -> Box<dyn Disk>, cancel: &Cancel) -> Option<Cleanup> {
    build_listed(last, ask, now, g, disk, cancel).map(|l| l.result)
}

/// As [`build`], with the rows behind the result.
pub fn build_listed(last: &LastScan, ask: &Ask, now: i64, g: &Gate, disk: impl FnOnce(&Path) -> Box<dyn Disk>, cancel: &Cancel) -> Option<Listed> {
    let (state, explanation) = match last {
        LastScan::Scan(s) => return of_scan(s, ask, now, g, disk, cancel),
        LastScan::None => ("no scan", NO_SCAN),
        LastScan::Off => ("switched off", OFF),
        LastScan::NotReadable(why) => ("not readable", not_readable(*why)),
    };
    let result = Cleanup {
        privacy: g.privacy,
        read_at_utc: Text::utc(now),
        state: Text::fixed(state),
        explanation: Text::fixed(explanation),
        rule: Text::fixed(RULE),
        scan: None,
        categories: Figure::not_readable(),
        safety_asked: ask.levels.iter().map(|l| Text::fixed(l.id())).collect(),
        total_worked_out: Figure::not_readable(),
        shown: 0,
        left_out_gone: Figure::not_readable(),
        not_checked: 0,
        cut: false,
        note: None,
        candidates: Figure::not_readable(),
    };
    Some(Listed { result, rows: Vec::new() })
}
