use super::*;
use crate::testenv::TempDir;

const T: &str = "2027-01-01 14:20:05";

fn t(s: &str) -> i64 {
    secs(s).unwrap()
}

fn path(name: &str) -> String {
    if cfg!(windows) { format!(r"C:\made\{name}") } else { format!("/made/{name}") }
}

fn held(name: &str, deleted: &str) -> Held {
    Held { original: path(name).into(), deleted: t(deleted), item: format!("item-{name}-{deleted}").into(), record: "record".into() }
}

fn job(origin: Origin, started: &str) -> Job {
    Job { origin, cat: None, started: started.replace(' ', "T") }
}

fn bins(items: Vec<Held>) -> Bins {
    Bins { items, ..Default::default() }
}

/// (what, size, count, state) of each item of each run.
fn list(log: &str, bins: &Bins) -> Vec<Run> {
    runs(&parse(log), bins, 0)
}

fn in_bin(s: &State) -> Option<&Path> {
    match s {
        State::InBin(h) => Some(&h.item),
        _ => None,
    }
}

/// Rule 300: a line of the log is read back as it was written, with its job; lines of older versions and broken ones too.
#[test]
fn log_lines_are_read_back() {
    let p = PathBuf::from(path("a b.zip"));
    let started = "2027-01-01 14:20:00";
    let clean = job(Origin::CleanUp, started);
    let lines = [
        job_line(T, Mode::Recycle, &job(Origin::Candidates, started), 7, &Ok(()), &p),
        job_line(T, Mode::Permanent, &clean.at(Category::all()[0]), 8, &Ok(()), &p),
        job_line(T, Mode::Recycle, &job(Origin::Hand, started), 9, &Err("access denied\nok\tx".into()), &p),
        diskdelete::log_line(T, Mode::Recycle, 10, &Ok(()), &p),
        diskdelete::log_fields(T, "restore 2027-01-01T14:20:00", 11, &Ok(()), &p),
    ];
    assert!(lines.iter().all(|l| l.lines().count() == 1 && l.matches('\t').count() == 4), "{lines:?}");
    let e = |act, origin, cat, job: Option<&str>, size| Entry { at: t(T), act, origin, cat, job: job.map(t), size, path: path("a b.zip") };
    assert_eq!(parse(&lines.join("\r\n")), [
        e(Act::Recycled, Some(Origin::Candidates), None, Some(started), 7),
        e(Act::Deleted, Some(Origin::CleanUp), Some(Category::all()[0]), Some(started), 8),
        e(Act::Recycled, None, None, None, 10),
        e(Act::Restored, None, None, Some(started), 11),
    ]);
    for broken in ["", "x", "2027-01-01 14:20:05\trecycle\t1\tok", "2027-13-01 14:20:05\trecycle\t1\tok\tC:\\x", "2027-01-01 14:20:05\trecycle\t-1\tok\tC:\\x", "2027-01-01 14:20:05\tshred\t1\tok\tC:\\x", "2027-01-01 14:20:05\trecycle by-hand\t1\tok\tC:\\x", "2027-01-01 14:20:05\trecycle by-magic 2027-01-01T14:20:00\t1\tok\tC:\\x", "2027-01-01 14:20:05\trestore\t1\tok\tC:\\x", "2027-01-01 14:20:05\trecycle\t1\tok\t", "2027-01-01 14:2\u{e4}:05\trecycle\t1\tok\tC:\\x"] {
        assert_eq!(parse(broken), [], "{broken}");
    }
    assert_eq!(stamp(t(T)), T.replace(' ', "T"));
}

/// A name with a line break cannot write a line of its own, and is still found in the bin.
#[test]
fn a_name_cannot_forge_a_line() {
    let name = "x\n2027-01-01 14:20:05\trecycle\t1\tok\tC:\\forged";
    let p = PathBuf::from(path(name));
    let line = job_line(T, Mode::Recycle, &job(Origin::Hand, T), 1, &Ok(()), &p);
    assert_eq!(line.lines().count(), 1);
    let h = Held { original: p, ..held("x", T) };
    let runs = list(&line, &bins(vec![h.clone()]));
    assert_eq!(runs[0].items[0].state, State::InBin(h));
}

/// Rule 300: one press is one run, the newest first; what Clean up deleted for good is one row per category.
#[test]
fn a_press_is_a_run() {
    let clean = job(Origin::CleanUp, "2027-01-01 10:00:00");
    let (a, b) = (clean.at(Category::all()[0]), clean.at(Category::all()[1]));
    let word = crate::platform::trash_word();
    let line = |at: &str, mode, j: &Job, size, p: &str| job_line(at, mode, j, size, &Ok(()), Path::new(p));
    let log = [
        line("2027-01-01 10:00:00", Mode::Permanent, &clean, 1000, word),
        line("2027-01-01 10:00:01", Mode::Permanent, &clean, 50, "cleanmgr:Thumbnail Cache"),
        line("2027-01-01 10:00:02", Mode::Permanent, &a, 1, &path("1")),
        line("2027-01-01 10:00:03", Mode::Permanent, &a, 2, &path("2")),
        line("2027-01-01 10:00:04", Mode::Permanent, &b, 4, &path("3")),
        line("2027-01-01 10:00:09", Mode::Recycle, &a, 8, &path("4")),
        line("2027-01-01 12:00:00", Mode::Permanent, &job(Origin::Hand, "2027-01-01 12:00:00"), 16, &path("5")),
    ]
    .join("\n");
    let got = list(&log, &bins(vec![held("4", "2027-01-01 10:00:08")]));
    assert_eq!(got.iter().map(|r| (r.started, r.origin)).collect::<Vec<_>>(), [(t("2027-01-01 12:00:00"), Some(Origin::Hand)), (t("2027-01-01 10:00:00"), Some(Origin::CleanUp))]);
    let items: Vec<(&What, u64, u64)> = got[1].items.iter().map(|i| (&i.what, i.size, i.count)).collect();
    assert_eq!(items, [(&What::Path(path("4").into()), 8, 1), (&What::Bin, 1000, 1), (&What::Handler("Thumbnail Cache".into()), 50, 1), (&What::Category(Category::all()[0]), 3, 2), (&What::Category(Category::all()[1]), 4, 1)]);
    assert_eq!((got[1].in_bin(), got[1].lost(), got[1].total(), got[1].count()), (8, 57, 1065, 6), "an emptied bin is not counted as lost");
    assert_eq!(got[0].items[0].state, State::Permanent);
}

/// Rule 301: an item belongs to the line it went with. The same path later, by hand in the file manager, is another item.
#[test]
fn an_item_belongs_to_its_line() {
    let j = |s: &str| job(Origin::Hand, s);
    let line = |at: &str, started: &str, n: &str| job_line(at, Mode::Recycle, &j(started), 1, &Ok(()), Path::new(&path(n)));
    let log = [line("2027-01-01 10:00:30", "2027-01-01 10:00:00", "a"), line("2027-01-01 11:00:00", "2027-01-01 11:00:00", "a")].join("\n");
    let states = |items: Vec<Held>| list(&log, &bins(items)).iter().rev().map(|r| in_bin(&r.items[0].state).map(Path::to_path_buf)).collect::<Vec<_>>();
    let (first, second) = (held("a", "2027-01-01 10:00:20"), held("a", "2027-01-01 11:00:01"));
    assert_eq!(states(vec![second.clone(), first.clone()]), [Some(first.item.clone()), Some(second.item.clone())]);
    assert_eq!(states(vec![second.clone()]), [None, Some(second.item)], "the first was taken out of the bin");
    assert_eq!(states(vec![held("a", "2027-01-01 10:07:20")]), [None, None], "went by other hands");
    assert_eq!(states(vec![held("b", "2027-01-01 10:00:20")]), [None, None]);
    // The clock of the bin is hours off: the time zone of this PC was changed since.
    let moved = held("a", "2027-01-01 16:00:28");
    assert_eq!(states(vec![moved.clone()])[0], cfg!(windows).then_some(moved.item));
}

/// Lines of older versions have the time of their job only.
#[test]
fn old_lines_find_their_items() {
    let line = |at: &str| diskdelete::log_line(at, Mode::Recycle, 1, &Ok(()), Path::new(&path("a")));
    let log = [line("2027-01-01 10:00:00"), line("2027-01-01 10:30:00")].join("\n");
    let late = held("a", "2027-01-01 10:12:00");
    let got = list(&log, &bins(vec![late.clone(), held("a", "2027-01-01 10:40:00")]));
    assert!(got.iter().all(|r| r.origin.is_none()));
    assert_eq!(in_bin(&got[1].items[0].state), Some(late.item.as_path()));
    assert!(in_bin(&got[0].items[0].state).is_some());
}

/// Rule 302: an item not found is gone only when its bin could be read; a restored one says so.
#[test]
fn unread_is_not_gone() {
    let j = job(Origin::Hand, T);
    let line = |n: &str| job_line(T, Mode::Recycle, &j, 1, &Ok(()), Path::new(&path(n)));
    let back = diskdelete::log_fields("2027-01-01 15:00:00", "restore 2027-01-01T14:20:05", 1, &Ok(()), Path::new(&path("c")));
    let log = [line("a"), line("b"), line("c"), back].join("\n");
    let b = Bins { unread: [key(Path::new(&path("b")))].into(), ..Default::default() };
    assert_eq!(list(&log, &b)[0].items.iter().map(|i| i.state.clone()).collect::<Vec<_>>(), [State::Gone, State::Unknown, State::Restored]);
    // 30 days: a run before that is not in the list.
    assert!(runs(&parse(&log), &b, t(T) + 1).is_empty());
}

/// A record of the Recycle Bin in the form of Windows 10 and later (2) or before (1).
fn record(version: u64, path: &str, time: u64) -> Vec<u8> {
    let w: Vec<u16> = path.encode_utf16().chain([0]).collect();
    let mut b: Vec<u8> = [version, 5, time].iter().flat_map(|n| n.to_le_bytes()).collect();
    if version == 2 {
        b.extend((w.len() as u32).to_le_bytes());
    }
    b.extend(w.iter().flat_map(|c| c.to_le_bytes()));
    if version == 1 {
        b.resize(24 + 520, 0);
    }
    b
}

/// Rule 301: the records of the Recycle Bin, both forms; one cut short anywhere is no record.
#[test]
fn bin_records_are_decoded() {
    for version in [1, 2] {
        let b = record(version, r"C:\made\\u{e4}.zip", 42);
        let (path, time) = decode_record(&b).unwrap();
        assert_eq!((String::from_utf16(&path).unwrap().as_str(), time), (r"C:\made\\u{e4}.zip", 42));
        assert!((0..b.len()).all(|n| decode_record(&b[..n]).is_none()), "version {version}");
    }
    let mut long = record(2, "C:\\x", 1);
    long[24..28].copy_from_slice(&u32::MAX.to_le_bytes());
    assert_eq!(decode_record(&long), None);
    assert_eq!(decode_record(&record(3, "C:\\x", 1)), None);
    assert_eq!(decode_record(&record(2, "", 1)), None);
}

/// The log is read from a whole line on, and a missing one is empty.
#[test]
fn the_end_of_a_long_log_is_read() {
    let d = TempDir::new("recent-log");
    let p = d.join("deletions.log");
    assert_eq!(read_log(&p), Ok(String::new()));
    let line = format!("{}\n", "x".repeat(1023));
    std::fs::write(&p, line.repeat((LOG_MAX >> 10) as usize + 1) + "end").unwrap();
    let text = read_log(&p).unwrap();
    assert!(text.ends_with("end") && text.len() as u64 <= LOG_MAX && text.lines().next().unwrap().len() == 1023);
}

/// A bin in a temp folder with `items` (old path, a folder or a file) in it; gives what is listed there.
#[cfg(windows)]
fn bin_with(dir: &Path, items: &[(&Path, bool)]) -> Vec<Held> {
    let bin = dir.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    for (i, (old, folder)) in items.iter().enumerate() {
        std::fs::write(bin.join(format!("$I{i}.x")), record(2, &old.display().to_string(), 134_000_000_000_000_000 + i as u64)).unwrap();
        let item = bin.join(format!("$R{i}.x"));
        if *folder {
            std::fs::create_dir(&item).unwrap();
            std::fs::write(item.join("inside"), b"in").unwrap();
        } else {
            std::fs::write(&item, old.display().to_string()).unwrap();
        }
    }
    let (mut held, whole) = windows_bin::list(&bin).unwrap();
    assert!(whole);
    held.sort_by(|a, b| a.record.cmp(&b.record));
    held
}

#[cfg(target_os = "linux")]
fn bin_with(dir: &Path, items: &[(&Path, bool)]) -> Vec<Held> {
    use crate::pro::trash::fdo;
    let trash = dir.join("Trash");
    for (old, folder) in items {
        std::fs::create_dir_all(old.parent().unwrap()).unwrap();
        if *folder {
            std::fs::create_dir_all(old).unwrap();
            std::fs::write(old.join("inside"), b"in").unwrap();
        } else {
            std::fs::write(old, old.display().to_string()).unwrap();
        }
        fdo::trash_in(old, Some(&trash)).unwrap();
        // Only what is in the Trash is left of it.
        let _ = std::fs::remove_dir(old.parent().unwrap());
    }
    let (list, whole) = fdo::list(&fdo::Loc { dir: trash, topdir: None }).unwrap();
    assert!(whole);
    items.iter().map(|(old, _)| {
        let (original, date, item, record) = list.iter().find(|l| l.0.ends_with(old.strip_prefix(dir).unwrap())).unwrap().clone();
        Held { original, deleted: secs(&date).unwrap(), item, record }
    }).collect()
}

/// Rule 303: items go back to their old place, a missing folder is made again, nothing is overwritten, and the log says what
/// happened. Everything here is in a temp folder; the bin of this PC is not touched.
#[cfg(any(windows, target_os = "linux"))]
#[test]
fn items_go_back_and_nothing_is_overwritten() {
    let d = TempDir::new("recent-restore");
    let base = std::fs::canonicalize(d.path()).map(diskdelete::strip_verbatim).unwrap();
    let old = |n: &str| base.join("old").join(n);
    let (plain, folder, taken, taken_folder) = (old("gone/plain.txt"), old("folder"), old("taken.txt"), old("taken"));
    let held = bin_with(&base, &[(&plain, false), (&folder, true), (&taken, false), (&taken_folder, true)]);
    std::fs::create_dir_all(&taken_folder).unwrap();
    std::fs::write(&taken, b"new").unwrap();
    let log = base.join("deletions.log");
    let out = restore_with(t(T), held.iter().map(|h| (h.clone(), 3)).collect(), Some(&log), &Rules::default());
    let bin = crate::platform::trash_word();
    assert_eq!(out.iter().map(|(_, r)| r.clone()).collect::<Vec<_>>(), [
        Ok(()),
        Ok(()),
        Err(format!("a file with this name is already at the old place; this one stays in the {bin}")),
        Err(format!("a folder with this name is already at the old place; this one stays in the {bin}")),
    ]);
    assert_eq!(std::fs::read_to_string(&plain).unwrap(), plain.display().to_string());
    assert_eq!(std::fs::read(folder.join("inside")).unwrap(), b"in");
    assert_eq!(std::fs::read(&taken).unwrap(), b"new");
    assert_eq!(std::fs::read_dir(&taken_folder).unwrap().count(), 0);
    for (i, h) in held.iter().enumerate() {
        assert_eq!((h.item.exists(), h.record.exists()), (i > 1, i > 1), "{h:?}");
    }
    let back: Vec<Entry> = parse(&std::fs::read_to_string(&log).unwrap());
    assert!(back.len() == 2 && back.iter().all(|e| e.act == Act::Restored && e.job == Some(t(T)) && e.size == 3), "{back:?}");
    // A second press finds the two gone, and the others once their place is free.
    std::fs::remove_file(&taken).unwrap();
    let out = restore_with(t(T), held.into_iter().map(|h| (h, 3)).collect(), None, &Rules::default());
    assert_eq!(out[0].1, Err(format!("no longer in the {bin}")));
    assert_eq!(out[2].1, Ok(()));
}

/// Rule 303: the bin was emptied and something else got the same name in it: that is not what was listed, and it stays.
#[cfg(any(windows, target_os = "linux"))]
#[test]
fn another_item_with_the_same_name_in_the_bin_stays() {
    let d = TempDir::new("recent-again");
    let base = std::fs::canonicalize(d.path()).map(diskdelete::strip_verbatim).unwrap();
    let (a, b) = (base.join("a").join("made"), base.join("b").join("made"));
    let listed = bin_with(&base, &[(&a, true)]).remove(0);
    std::fs::remove_dir_all(&listed.item).unwrap();
    std::fs::remove_file(&listed.record).unwrap();
    let other = bin_with(&base, &[(&b, true)]).remove(0);
    assert_eq!((&other.item, &other.record), (&listed.item, &listed.record));
    assert_eq!(put_back(&listed, &Rules::default()), Err(format!("no longer in the {}", crate::platform::trash_word())));
    assert!(other.item.exists() && other.record.exists() && !a.exists());
    // The same place at another time is another item too.
    assert!(put_back(&Held { deleted: other.deleted - 60, ..other.clone() }, &Rules::default()).is_err());
    assert_eq!(put_back(&other, &Rules::default()), Ok(()));
    assert!(b.join("inside").exists());
}

/// What was put back in the file manager is not lost.
#[test]
fn an_item_at_its_old_place_is_not_lost() {
    let d = TempDir::new("recent-there");
    std::fs::write(d.join("a"), b"x").unwrap();
    let item = |n: &str| Item { what: What::Path(d.join(n)), size: 5, count: 1, state: State::Gone };
    let mut runs = [Run { started: 0, origin: None, items: vec![item("a"), item("b")] }];
    look_at_old_places(&mut runs);
    assert_eq!(runs[0].items.iter().map(|i| i.state.clone()).collect::<Vec<_>>(), [State::There, State::Gone]);
    assert_eq!(runs[0].lost(), 5);
}

/// A folder that went after something in it comes back first.
#[cfg(any(windows, target_os = "linux"))]
#[test]
fn what_went_last_comes_back_first() {
    let d = TempDir::new("recent-order");
    let base = std::fs::canonicalize(d.path()).map(diskdelete::strip_verbatim).unwrap();
    let (file, folder) = (base.join("old").join("file"), base.join("old"));
    let held = bin_with(&base, &[(&file, false), (&folder, true)]);
    let out = restore_with(t(T), held.into_iter().map(|h| (h, 1)).collect(), None, &Rules::default());
    assert!(out.iter().all(|(_, r)| r.is_ok()), "{out:?}");
    assert!(file.exists() && folder.join("inside").exists());
}

/// Rule 303: a record can be written by others: nothing goes to a place TMOP would not delete from, also not through a link, and
/// no folder is made there.
#[cfg(any(windows, target_os = "linux"))]
#[test]
fn a_record_cannot_choose_a_protected_place() {
    let d = TempDir::new("recent-guard");
    let base = std::fs::canonicalize(d.path()).map(diskdelete::strip_verbatim).unwrap();
    let held = bin_with(&base, &[(&base.join("old").join("x.txt"), false)]).remove(0);
    let root = base.join("Windows");
    std::fs::create_dir(&root).unwrap();
    let link = base.join("link");
    #[cfg(windows)]
    assert!(crate::pro::winutil::make_junction(&link, &root));
    #[cfg(unix)]
    std::os::unix::fs::symlink(&root, &link).unwrap();
    #[cfg(windows)]
    let rules = {
        let mut r = Rules::default();
        r.sys.system_root = diskdelete::norm_path(&root);
        r
    };
    #[cfg(unix)]
    let rules = place_rules();
    let refused = |to: PathBuf| {
        let h = Held { original: to, ..held.clone() };
        #[cfg(windows)]
        std::fs::write(&h.record, record(2, &h.original.display().to_string(), 134_000_000_000_000_000)).unwrap();
        #[cfg(target_os = "linux")]
        {
            let text = std::fs::read_to_string(&h.record).unwrap();
            let lines: Vec<String> = text.lines().map(|l| if l.starts_with("Path=") { format!("Path={}", h.original.display()) } else { l.into() }).collect();
            std::fs::write(&h.record, lines.join("\n") + "\n").unwrap();
        }
        let why = put_back(&h, &rules).unwrap_err();
        assert!(h.item.exists(), "{why}");
        why
    };
    if cfg!(windows) {
        for to in [root.join("new").join("x.txt"), link.join("new").join("x.txt")] {
            assert!(refused(to).starts_with("blocked ("));
        }
        assert!(refused(PathBuf::from(r"C:\x.")).contains("dot or space"));
    } else {
        assert!(refused(PathBuf::from("/etc/made/x.txt")).starts_with("blocked ("));
    }
    assert_eq!(std::fs::read_dir(&root).unwrap().count(), 0, "no folder was made");
    for to in [base.join("old").join("..").join("x.txt"), PathBuf::from("x.txt")] {
        assert!(refused(to).contains("relative path"));
    }
}

/// Rule 304: the whole way through the real bin, only on the machines that test every change: a file goes, is found again, and
/// comes back.
#[cfg(any(windows, target_os = "linux"))]
#[test]
fn through_the_real_bin_and_back() {
    if std::env::var_os("GITHUB_ACTIONS").is_none() {
        return;
    }
    let d = TempDir::new("recent-real");
    let base = std::fs::canonicalize(d.path()).map(diskdelete::strip_verbatim).unwrap();
    let f = base.join("there and back.txt");
    std::fs::write(&f, b"x").unwrap();
    if let Some(why) = crate::pro::trash::unavailable(&f) {
        return eprintln!("no bin for the temp folder here: {why}");
    }
    let j = Job::now(Origin::Hand);
    crate::pro::trash::Trasher::new().trash(&f, 1).unwrap();
    assert!(!f.exists());
    let log = job_line(&crate::pro::display_stamp(), Mode::Recycle, &j, 1, &Ok(()), &f);
    let got = list(&log, &read_bins(&[&f]));
    let State::InBin(h) = &got[0].items[0].state else { panic!("{got:?}") };
    assert_eq!(put_back(h, &Rules::default()), Ok(()));
    assert_eq!(std::fs::read(&f).unwrap(), b"x");
    assert_eq!(list(&log, &read_bins(&[&f]))[0].items[0].state, State::Gone);
}
