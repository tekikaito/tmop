//! Tests of the clean-up candidate rules (TESTING.md rules 73-78). Every inventory, path and
//! name here is made up.

use super::*;
use crate::pro::diskdelete::norm_path;
use crate::pro::diskspace::{system_to_filetime, FileRec, Names, Node, ScanMethod};
use std::time::Duration;

const DAY: u64 = 86_400;

/// A fixed "now": no wall clock in these tests.
fn now() -> SystemTime {
    SystemTime::UNIX_EPOCH + Duration::from_secs(1_800_000_000)
}

fn ago(days: u64) -> SystemTime {
    now() - Duration::from_secs(days * DAY)
}

fn app(name: &str, publisher: &str, version: &str) -> AppRef {
    AppRef { name: name.into(), publisher: publisher.into(), version: version.into() }
}

const ALL_LEVELS: [Level; 3] = [Level::SafeToRemove, Level::CheckFirst, Level::YourDecision];

fn verdicts() -> Vec<Verdict> {
    vec![Verdict::Allowed, Verdict::Warn(vec!["install folder of Example".into()]), Verdict::Warn(vec![]), Verdict::Blocked("Windows system folder".into())]
}

// ---------------------------------------------------------------- rules 73, 74

/// Rule 74 over every level and every kind of verdict: Blocked is never a candidate, Warn is
/// Check first, Allowed keeps the rule's level.
#[test]
fn a_candidate_is_never_safer_than_the_classifier() {
    for level in ALL_LEVELS {
        for v in verdicts() {
            let got = capped(level, &v);
            match &v {
                Verdict::Blocked(_) => assert_eq!(got, None, "{level:?} {v:?}"),
                Verdict::Warn(_) => assert_eq!(got, Some(Level::CheckFirst), "{level:?} {v:?}"),
                Verdict::Allowed => assert_eq!(got, Some(level), "{level:?}"),
            }
            assert!(got != Some(Level::SafeToRemove) || v == Verdict::Allowed, "only an Allowed item can be safe");
        }
    }
}

#[test]
fn levels_have_their_words_and_nothing_is_preticked() {
    assert_eq!(ALL_LEVELS.map(Level::label), ["Safe to remove", "Check first", "Your decision"]);
    assert!(ALL_LEVELS.iter().all(|l| !l.preticked()), "when in doubt nothing is ticked: every candidate is a conclusion");
    assert_eq!(serde_json::to_string(&Level::SafeToRemove).unwrap(), "\"safe_to_remove\"");
}

#[test]
fn warnings_are_added_to_the_reason() {
    assert_eq!(with_warnings("Old", &Verdict::Allowed), "Old");
    assert_eq!(with_warnings("Old", &Verdict::Warn(vec!["a".into(), "b".into()])), "Old. The delete check warns: a; b");
    assert_eq!(with_warnings("Old", &Verdict::Warn(vec![])), "Old");
}

/// The group builder applies rule 74 to every item and keeps a plain reason on each.
#[test]
fn groups_take_the_classifier_into_account() {
    let c = |p: &str, size: u64| Candidate { path: PathBuf::from(p), size, is_dir: false, level: Level::CheckFirst, reason: String::new(), node: None, file: None };
    let found = vec![
        (Level::SafeToRemove, "Installer".to_string(), c("a", 10)),
        (Level::SafeToRemove, "Installer".to_string(), c("warned", 30)),
        (Level::YourDecision, "Video".to_string(), c("blocked", 99)),
        (Level::YourDecision, "Video".to_string(), c("photo", 20)),
    ];
    let classify = |p: &Path, _: ItemMeta| match p.to_str() {
        Some("warned") => Verdict::Warn(vec!["running program X".into()]),
        Some("blocked") => Verdict::Blocked("protected".into()),
        _ => Verdict::Allowed,
    };
    let g = Group::ready(GroupKind::OldInstallers, found, &classify);
    let got: Vec<(&str, Level)> = g.items.iter().map(|c| (c.path.to_str().unwrap(), c.level)).collect();
    assert_eq!(got, vec![("warned", Level::CheckFirst), ("photo", Level::YourDecision), ("a", Level::SafeToRemove)], "biggest first; Warn lowers Safe to Check first");
    assert_eq!((g.blocked, g.bytes), (1, 60));
    assert!(g.items[0].reason.contains("running program X"));
    assert!(g.items.iter().all(|c| !c.reason.is_empty()), "every candidate has a reason");
    let mut g = g;
    g.forget(&[Path::new("photo")].into_iter().collect());
    assert_eq!((g.items.len(), g.bytes), (2, 40));
}

#[test]
fn personal_files_are_your_decision() {
    let sys = SystemPaths { known: vec![(r"c:\users\me\documents".into(), "Documents"), (r"c:\users\me\downloads".into(), "Downloads")], onedrive: vec![r"c:\users\me\onedrive".into()], ..Default::default() };
    let p = |name: &str, norm: &str| is_personal(name, norm, &sys, '\\');
    assert!(p("holiday.MP4", r"d:\x\holiday.mp4"), "by extension, any case");
    assert!(p("scan.pdf", r"d:\scan.pdf"));
    assert!(p("data.bin", r"c:\users\me\documents\data.bin"), "anything in Documents");
    assert!(p("data.bin", r"c:\users\me\onedrive\data.bin"));
    assert!(!p("setup.exe", r"c:\users\me\downloads\setup.exe"), "Downloads is not a personal folder");
    assert!(!p("disk.vhdx", r"d:\vm\disk.vhdx"));
    assert!(!p("data.bin", r"c:\users\me\documentsx\data.bin"), "whole folder names only");
}

#[test]
fn user_area_leaves_out_program_and_system_folders() {
    let sys = SystemPaths {
        system_root: r"c:\windows".into(),
        program_files: vec![r"c:\program files".into()],
        program_data: r"c:\programdata".into(),
        appdata: vec![r"c:\users\me\appdata".into()],
        ..Default::default()
    };
    let w = |n: &str| in_user_area(n, &sys, '\\', true);
    assert!(w(r"c:\users\me\videos\a.mkv") && w(r"d:\backup\a.iso"));
    for n in [r"c:\windows\x.dll", r"c:\program files\app\a.pak", r"c:\programdata\x\a.bin", r"c:\users\me\appdata\local\x.bin", r"c:\$windows.~bt\x", r"c:\windows.old\x"] {
        assert!(!w(n), "{n}");
    }
    let u = |n: &str| in_user_area(n, &SystemPaths::default(), '/', false);
    assert!(u("/home/me/Videos/a.mkv") && u("/media/disk/a.iso") && u("/tmp/x"));
    for n in ["/usr/lib/x", "/var/lib/x", "/opt/app/x", "/home/me/.cache/x", "/home/me/.local/share/x", "/Users/me/Library/x", "/System/x"] {
        assert!(!u(n), "{n}");
    }
    assert!(!w("") || w(""), "an empty path never panics");
}

#[test]
fn ages_and_access_clock() {
    assert_eq!(days_since(Some(ago(3)), now()), Some(3));
    assert_eq!(days_since(None, now()), None);
    assert_eq!(days_since(Some(now() + Duration::from_secs(DAY)), now()), None, "the future is no age");
    assert_eq!([1, 45, 59, 60, 400, 729, 730, 1100].map(age_text), ["1 day", "45 days", "59 days", "2 months", "13 months", "24 months", "2 years", "3 years"]);
    assert_eq!(access_clock_from(Some(0x8000_0003)), AccessClock::Off, "system managed, off");
    assert_eq!(access_clock_from(Some(0x8000_0001)), AccessClock::Off);
    assert_eq!(access_clock_from(Some(0x8000_0002)), AccessClock::Kept);
    assert_eq!(access_clock_from(Some(0)), AccessClock::Kept);
    assert_eq!(access_clock_from(None), AccessClock::Unknown);
}

#[test]
fn inside_is_whole_components() {
    assert!(inside(r"c:\a\b", r"c:\a", '\\') && inside(r"c:\a", r"c:\a", '\\') && inside(r"c:\a", r"c:\", '\\'));
    assert!(!inside(r"c:\ab", r"c:\a", '\\') && !inside(r"c:\a", "", '\\') && !inside("", r"c:\a", '\\'));
    assert!(inside("/home/me/x", "/home/me", '/') && !inside("/home/mex", "/home/me", '/'));
}

// ---------------------------------------------------------------- rule 75: leftovers

fn bases() -> Vec<String> {
    let sys = SystemPaths { program_files: vec![r"c:\program files".into(), r"c:\program files (x86)".into()], program_data: r"c:\programdata".into(), local_appdata: r"c:\users\me\appdata\local".into(), ..Default::default() };
    leftover_bases(&sys, '\\')
}

#[test]
fn leftover_bases_are_the_app_data_and_program_folders() {
    assert_eq!(
        bases(),
        vec![r"c:\program files", r"c:\program files (x86)", r"c:\programdata", r"c:\users\me\appdata\local", r"c:\users\me\appdata\local\programs", r"c:\users\me\appdata\roaming", r"c:\users\me\appdata\locallow"]
    );
    assert!(leftover_bases(&SystemPaths::default(), '\\').is_empty(), "nothing known, nothing looked at (off Windows too)");
}

/// The leftover rule against made-up inventories, one reason at a time.
#[test]
fn leftovers_against_made_up_inventories() {
    let apps = vec![app("Example Photo Studio", "Example Labs GmbH", "3.1"), app("Zeta Player", "Zeta Media", "1.0")];
    let used = vec![
        UsedPath { path: r"c:\program files\vendorx\tool".into(), what: "installed app Tool".into(), dir: true },
        UsedPath { path: r"c:\programdata\agent\agent.exe".into(), what: "service or driver Agent".into(), dir: false },
        UsedPath { path: r"c:\users\me\appdata\roaming\tray\tray.exe".into(), what: "startup entry Tray".into(), dir: false },
        UsedPath { path: r"c:\users\me\appdata\local\programs\runner\run.exe".into(), what: "running program run.exe".into(), dir: false },
        UsedPath { path: r"c:\users\me\appdata\local\deep".into(), what: "installed app Deep".into(), dir: true },
    ];
    let bases = bases();
    let call = |name: &str, base: &str, newest_days: Option<u64>, size: u64, unreadable: bool| {
        let norm = format!("{base}\\{}", name.to_lowercase());
        let f = FolderFacts { name, norm: &norm, size, newest: newest_days.map(ago), unreadable };
        leftover_call(&f, &bases, &apps, &used, '\\', now())
    };
    let pf = r"c:\program files";
    let roaming = r"c:\users\me\appdata\roaming";
    let big = 50 << 20;
    // A leftover: nothing points there, no app name, old, big enough.
    let ok = call("Gone Tool", roaming, Some(400), big, false).expect("a leftover");
    assert!(ok.contains("13 months") && ok.contains("can't be sure"), "{ok}");
    assert!(call("Gone Tool", pf, Some(LEFTOVER_IDLE_DAYS), big, false).is_ok(), "exactly the threshold");
    // Each reason that keeps a folder off the list.
    let why = |r: Result<String, String>| r.expect_err("not a leftover");
    assert!(why(call("Microsoft", roaming, Some(999), big, false)).contains("shared"));
    assert!(why(call("NVIDIA Corporation", pf, Some(999), big, false)).contains("shared"));
    assert!(why(call("{1234-ABCD}", pf, Some(999), big, false)).contains("shared"));
    assert!(why(call("ab", pf, Some(999), big, false)).contains("generic"));
    assert!(why(call("Programs", r"c:\users\me\appdata\local", Some(999), big, false)).contains("shared"));
    assert!(why(call("Gone Tool", pf, Some(999), big, true)).contains("could not be read"));
    assert!(why(call("VendorX", pf, Some(999), big, false)).contains("installed app Tool"), "an install folder inside it");
    assert!(why(call("Agent", r"c:\programdata", Some(999), big, false)).contains("service"));
    assert!(why(call("Tray", roaming, Some(999), big, false)).contains("startup entry"));
    assert!(why(call("Runner", r"c:\users\me\appdata\local\programs", Some(999), big, false)).contains("running program"));
    assert!(why(call("Example Labs", roaming, Some(999), big, false)).contains("Example Photo Studio"), "the publisher's folder");
    assert!(why(call("ZetaPlayer", roaming, Some(999), big, false)).contains("Zeta Player"));
    assert!(why(call("Gone Tool", pf, None, big, false)).contains("no file"));
    assert!(why(call("Gone Tool", pf, Some(LEFTOVER_IDLE_DAYS - 1), big, false)).contains("recently"));
    assert!(why(call("Gone Tool", pf, Some(999), LEFTOVER_MIN - 1, false)).contains("small"));
    // A folder inside an installed app's folder (an app installed into a sub-folder of a base).
    let f = FolderFacts { name: "Cache2", norm: r"c:\users\me\appdata\local\deep\cache2", size: big, newest: Some(ago(999)), unreadable: false };
    assert!(why(leftover_call(&f, &bases, &apps, &used, '\\', now())).contains("installed app Deep"));
    // No apps known at all: the paths and the age still decide.
    assert!(leftover_call(&FolderFacts { name: "Gone Tool", norm: r"c:\program files\gone tool", size: big, newest: Some(ago(999)), unreadable: false }, &bases, &[], &[], '\\', now()).is_ok());
}

#[test]
fn shared_names() {
    for n in ["Microsoft", "microsoft office", "WindowsPowerShell", "Common Files", "regid.1991-06.com.example", ".config", "Package Cache", "Intel", "$x", " Temp "] {
        assert!(shared_name(n), "{n}");
    }
    for n in ["Gone Tool", "Example", "Zeta"] {
        assert!(!shared_name(n), "{n}");
    }
}

// ---------------------------------------------------------------- rule 76: installers

#[test]
fn file_kinds() {
    assert_eq!(file_kind("tool.MSI"), Some(FileKind::Installer));
    assert_eq!(file_kind("Tool-Setup.exe"), Some(FileKind::Installer));
    assert_eq!(file_kind("tool-2.4.1.exe"), Some(FileKind::Installer));
    assert_eq!(file_kind("game.exe"), None, "an .exe not named like a setup may be a portable program");
    assert_eq!(file_kind("pkg.deb"), Some(FileKind::Installer));
    assert_eq!(file_kind("photos.zip"), Some(FileKind::Archive));
    assert_eq!(file_kind("src.tar.gz"), Some(FileKind::Archive));
    assert_eq!(file_kind("os.iso"), Some(FileKind::DiskImage));
    assert_eq!(file_kind("notes.txt"), None);
    assert_eq!(file_kind(""), None);
}

#[test]
fn installers_against_a_made_up_inventory() {
    let apps = vec![app("Example Photo Studio", "Example Labs", "3.2.0"), app("Zeta Player", "Zeta Media", "1.0")];
    let a = Some(apps.as_slice());
    let call = |name: &str, days: u64| installer_call(name, Some(ago(days)), now(), a);
    // Same or newer version installed: safe after a week.
    let (l, r) = call("Example-Photo-Studio-Setup-3.2.0.exe", 8).unwrap();
    assert_eq!(l, Level::SafeToRemove);
    assert!(r.contains("the same version (3.2.0) is installed"), "{r}");
    let (l, r) = call("example photo studio 3.1.msi", 30).unwrap();
    assert!(l == Level::SafeToRemove && r.contains("a newer version (3.2.0)"), "{r}");
    assert_eq!(call("Example-Photo-Studio-Setup-3.2.0.exe", INSTALLER_MATCHED_DAYS - 1), None, "too fresh");
    // A newer installer than what is installed: only old ones, and never safe.
    assert_eq!(call("example-photo-studio-4.0.exe", 30), None);
    let (l, r) = call("example-photo-studio-4.0.exe", 100).unwrap();
    assert!(l == Level::CheckFirst && r.contains("newer (4.0) than the installed"), "{r}");
    // Matched app, no version in the file name: old ones only, Check first.
    let (l, r) = call("zeta-player-setup.exe", 100).unwrap();
    assert!(l == Level::CheckFirst && r.contains("can't tell"), "{r}");
    assert_eq!(call("zeta-player-setup.exe", 30), None);
    // No match: age alone.
    assert_eq!(call("other-tool-1.0.msi", INSTALLER_OLD_DAYS - 1), None);
    let (l, r) = call("other-tool-1.0.msi", INSTALLER_OLD_DAYS).unwrap();
    assert!(l == Level::CheckFirst && r.starts_with("Setup file not changed for 3 months"), "{r}");
    let (l, r) = call("photos.zip", 200).unwrap();
    assert!(l == Level::CheckFirst && r.contains("Archive"));
    assert!(call("os.iso", 365).unwrap().1.starts_with("Disk image"));
    // Not an installer, no date, no app list.
    assert_eq!(call("notes.txt", 999), None);
    assert_eq!(installer_call("old.msi", None, now(), a), None, "an unknown date is never old");
    let (l, _) = installer_call("Example-Photo-Studio-Setup-3.2.0.exe", Some(ago(100)), now(), None).unwrap();
    assert_eq!(l, Level::CheckFirst, "without the apps list nothing is safe");
}

// ---------------------------------------------------------------- rule 77: large untouched

#[test]
fn large_untouched_files() {
    let big = LARGE_MIN;
    let call = |size, m: Option<u64>, a: Option<u64>, clock, personal| untouched_call(size, m.map(ago), a.map(ago), clock, personal, now());
    let (l, r) = call(big, Some(400), Some(400), AccessClock::Kept, false).unwrap();
    assert!(l == Level::CheckFirst && r == "Not changed for 13 months; not opened for 13 months either", "{r}");
    assert_eq!(call(big, Some(400), Some(10), AccessClock::Kept, false), None, "opened recently");
    assert_eq!(call(big, Some(400), Some(10), AccessClock::Off, false), None, "a recent access counts even when updates are off");
    let (_, r) = call(big, Some(400), Some(400), AccessClock::Off, false).unwrap();
    assert!(r.contains("does not record when files are opened"), "a stale last access is not taken as 'not used': {r}");
    let (_, r) = call(big, Some(400), None, AccessClock::Unknown, false).unwrap();
    assert!(r.contains("not known"), "no reading is not 'never used': {r}");
    let (_, r) = call(big, Some(400), Some(500), AccessClock::Unknown, false).unwrap();
    assert!(r.contains("may be out of date"), "{r}");
    assert_eq!(call(big, Some(LARGE_IDLE_DAYS - 1), None, AccessClock::Kept, false), None);
    assert_eq!(call(big - 1, Some(999), None, AccessClock::Kept, false), None);
    assert_eq!(call(big, None, None, AccessClock::Kept, false), None, "an unknown date is never old");
    assert_eq!(untouched_call(big, Some(ago(999)), Some(now() + Duration::from_secs(DAY)), AccessClock::Kept, false, now()), None, "an access in the future: not untouched");
    assert_eq!(call(big, Some(999), None, AccessClock::Kept, true).unwrap().0, Level::YourDecision);
}

// ---------------------------------------------------------------- all groups on a made-up tree

/// The scan root of the made-up trees, absolute on this OS.
fn root() -> PathBuf {
    PathBuf::from(if cfg!(windows) { r"X:\scan" } else { "/scan" })
}

/// Tree from (name, parent) folders in order and (dir, name, size, modified days ago, accessed days ago) files.
fn tree(dirs: &[(&str, u32)], files: &[(u32, &str, u64, u64, Option<u64>)]) -> Tree {
    let mut nodes: Vec<Node> = dirs.iter().map(|(n, p)| Node { name: n.to_string(), parent: *p, ..Default::default() }).collect();
    for i in 1..nodes.len() {
        let p = nodes[i].parent as usize;
        nodes[p].children.push(i as u32);
    }
    let mut names = Names::default();
    let mut recs = Vec::new();
    for (dir, name, size, m, a) in files {
        let (off, len) = names.push(name);
        let atime = a.map(|d| crate::pro::diskspace::access_day(system_to_filetime(ago(d)))).unwrap_or(0);
        recs.push(FileRec { size: *size, mtime: system_to_filetime(ago(*m)), dir: *dir, name_off: off, name_len: len, atime, flags: 0 });
        let mut i = *dir;
        while i != NO_PARENT {
            nodes[i as usize].size += size;
            nodes[i as usize].files += 1;
            i = nodes[i as usize].parent;
        }
    }
    Tree { root: root(), nodes, files: recs, names, extensions: vec![], method: ScanMethod::Walker }
}

#[test]
fn groups_from_a_made_up_tree() {
    // 0 scan, 1 Program Files, 2 Program Files\Gone Tool, 3 Program Files\Example Studio,
    // 4 Users, 5 me, 6 Downloads, 7 Videos, 8 Program Files\Blocked Vendor, 9 data
    let dirs = [("scan", NO_PARENT), ("Program Files", 0), ("Gone Tool", 1), ("Example Studio", 1), ("Users", 0), ("me", 4), ("Downloads", 5), ("Videos", 5), ("Blocked Vendor", 1), ("data", 0)];
    let mb = 1u64 << 20;
    let files = [
        (2, "gone.dll", 20 * mb, 400, None),
        (3, "studio.exe", 30 * mb, 400, None),
        (8, "b.dll", 20 * mb, 400, None),
        (6, "Example-Studio-Setup-2.0.exe", 50 * mb, 20, None),
        (6, "old-archive.zip", 5 * mb, 200, None),
        (6, "fresh.zip", 5 * mb, 2, None),
        (7, "film.mkv", 300 * mb, 500, Some(500)),
        (9, "disk-backup.img", 400 * mb, 500, Some(500)),
        (9, "watched.img", 400 * mb, 500, Some(3)),
        (1, "huge-app.pak", 900 * mb, 900, None),
    ];
    let t = tree(&dirs, &files);
    let at = |rel: &[&str]| norm_path(&rel.iter().fold(root(), |p, c| p.join(c)));
    let sys = SystemPaths {
        program_files: vec![at(&["Program Files"])],
        known: vec![(at(&["Users", "me", "Downloads"]), "Downloads"), (at(&["Users", "me", "Videos"]), "Videos")],
        ..Default::default()
    };
    let inp = Inputs { sys, apps: Ok(vec![app("Example Studio", "Example", "2.1")]), used: vec![], access: AccessClock::Kept, windows: true, now: now() };
    let blocked = at(&["Program Files", "Blocked Vendor"]);
    let classify = |p: &Path, _: ItemMeta| if norm_path(p) == blocked { Verdict::Blocked("protected".into()) } else { Verdict::Allowed };
    let groups = from_tree(&t, &inp, &classify);
    let names = |g: &Group| g.items.iter().map(|c| c.path.file_name().unwrap().to_string_lossy().into_owned()).collect::<Vec<_>>();
    let g = |k: GroupKind| groups.iter().find(|g| g.kind == k).unwrap();
    // Leftovers need the Windows inventory (the paths here are this OS's, the rule is the same).
    let left = g(GroupKind::Leftovers);
    assert_eq!(left.state, GroupState::Ready);
    assert_eq!(names(left), vec!["Gone Tool"], "Example Studio matches an installed app");
    assert_eq!(left.blocked, 1, "a blocked folder is never listed");
    assert!(left.items.iter().all(|c| c.level == Level::CheckFirst && c.is_dir && c.node.is_some()));
    let inst = g(GroupKind::OldInstallers);
    assert_eq!(names(inst), vec!["Example-Studio-Setup-2.0.exe", "old-archive.zip"]);
    assert_eq!(inst.items[0].level, Level::SafeToRemove);
    assert_eq!(inst.items[1].level, Level::CheckFirst);
    let large = g(GroupKind::LargeUntouched);
    assert_eq!(names(large), vec!["disk-backup.img", "film.mkv"], "program files and recently opened files are left out");
    assert_eq!(large.items[1].level, Level::YourDecision, "a video is personal");
    // Off Windows the leftovers say so; the installers lose the version match.
    let unix = Inputs { windows: false, ..inp.clone() };
    let groups = from_tree(&t, &unix, &classify);
    assert_eq!(groups[0].state, GroupState::NotAvailable(NOT_AVAILABLE.into()));
    assert!(groups[0].items.is_empty());
    assert_eq!(names(&groups[1]), vec!["old-archive.zip"]);
    // Apps not readable: said, never "nothing found".
    let noapps = Inputs { apps: Err("access denied".into()), ..inp.clone() };
    assert!(matches!(&from_tree(&t, &noapps, &classify)[0].state, GroupState::NotRead(w) if w.contains("access denied")));
    // Folders outside the scan: said as well.
    let elsewhere = Inputs { sys: SystemPaths::default(), ..inp };
    let groups = from_tree(&t, &elsewhere, &classify);
    assert!(matches!(groups[0].state, GroupState::NotRead(_)) && matches!(groups[1].state, GroupState::NotRead(_)));
    // Empty tree: no panic.
    let _ = from_tree(&Tree::default(), &unix, &classify);
}

#[test]
fn inputs_from_the_delete_rules() {
    let mut rules = Rules::default();
    rules.inv.app_dirs.push(("a".into(), "App".into()));
    rules.inv.service_images.push(("s".into(), "Svc".into()));
    rules.inv.startup_targets.push(("t".into(), "Run".into()));
    rules.inv.process_exes.push(("p".into(), 7, "p.exe".into()));
    let inp = Inputs::new(&rules, Ok(vec![]), AccessClock::Unknown, false, now());
    let got: Vec<(&str, bool)> = inp.used.iter().map(|u| (u.what.as_str(), u.dir)).collect();
    assert_eq!(got, vec![("installed app App", true), ("service or driver Svc", false), ("startup entry Run", false), ("running program p.exe", false)]);
}

// ---------------------------------------------------------------- rule 78: duplicates

mod dupes_tests {
    use super::super::dupes::*;
    use super::*;
    use std::sync::atomic::AtomicBool;

    fn f(path: &Path, days: Option<u64>) -> DupFile {
        DupFile { path: path.to_path_buf(), size: 10, modified: days.map(ago) }
    }

    #[test]
    fn the_kept_copy_and_why() {
        let r = root();
        let sys = SystemPaths { known: vec![(norm_path(&r.join("dl")), "Downloads")], ..Default::default() };
        let k = |v: &[DupFile]| keeper(v, &sys, SEP);
        // Outside Downloads beats older.
        let v = [f(&r.join("dl").join("a.bin"), Some(900)), f(&r.join("docs").join("a.bin"), Some(10))];
        assert_eq!(k(&v), Some((1, "it is outside Downloads and temp folders".into())));
        // Same place: the oldest; a date beats none.
        let v = [f(&r.join("x").join("a.bin"), Some(10)), f(&r.join("y").join("a.bin"), Some(20)), f(&r.join("z").join("a.bin"), None)];
        assert_eq!(k(&v), Some((1, "it is the oldest copy".into())));
        // Same date: the shortest path, then the alphabet.
        let v = [f(&r.join("x").join("y").join("a.bin"), Some(5)), f(&r.join("b.bin"), Some(5))];
        assert_eq!(k(&v), Some((1, "it has the shortest path".into())));
        let v = [f(&r.join("b.bin"), Some(5)), f(&r.join("a.bin"), Some(5))];
        assert_eq!(k(&v), Some((1, "it comes first in alphabetical order".into())));
        assert_eq!(k(&[f(&r.join("a"), None)]), Some((0, "the only copy".into())));
        assert_eq!(k(&[]), None);
    }

    fn set(paths: &[&str], keep: usize) -> DupSet {
        DupSet { size: 10, files: paths.iter().map(|p| f(Path::new(p), None)).collect(), keep, keep_why: "test".into() }
    }

    fn target(p: &str) -> Target {
        Target { path: PathBuf::from(p), size: 10, is_dir: false, node: None, file: None }
    }

    #[test]
    fn one_copy_always_stays() {
        let sets = [set(&["a1", "a2", "a3"], 0), set(&["b1", "b2"], 1)];
        // Every copy of set a selected (a1 through another group): a1 stays.
        let mut t = vec![target("a1"), target("a2"), target("a3"), target("b1")];
        assert_eq!(protect_kept(&mut t, &sets), 1);
        assert_eq!(t.iter().map(|t| t.path.to_str().unwrap()).collect::<Vec<_>>(), vec!["a2", "a3", "b1"]);
        // A kept copy alone (from another group) is not touched: another copy stays anyway.
        let mut t = vec![target("b2")];
        assert_eq!(protect_kept(&mut t, &sets), 0);
        let mut t = vec![];
        assert_eq!(protect_kept(&mut t, &[]), 0);
    }

    #[test]
    fn the_group_lists_every_copy_but_the_kept_one() {
        let sets = [set(&["k.bin", "c.bin", "p.jpg"], 0)];
        let g = group(&sets, &SystemPaths::default(), &|_, _| Verdict::Allowed);
        let got: Vec<(&str, Level)> = g.items.iter().map(|c| (c.path.to_str().unwrap(), c.level)).collect();
        assert_eq!(got, vec![("c.bin", Level::CheckFirst), ("p.jpg", Level::YourDecision)]);
        assert!(g.items.iter().all(|c| c.reason.starts_with("Same content as k.bin (kept: test)")));
        let g = group(&sets, &SystemPaths::default(), &|p, _| if p == Path::new("c.bin") { Verdict::Blocked("x".into()) } else { Verdict::Warn(vec!["w".into()]) });
        assert_eq!((g.items.len(), g.blocked, g.items[0].level), (1, 1, Level::CheckFirst));
    }

    #[test]
    fn same_size_groups_from_a_tree() {
        let mb = 1u64 << 20;
        let dirs = [("scan", NO_PARENT), ("a", 0)];
        let files = [(0, "x.bin", 2 * mb, 1, None), (1, "y.bin", 2 * mb, 1, None), (1, "z.bin", 3 * mb, 1, None), (1, "tiny1", 10, 1, None), (0, "tiny2", 10, 1, None)];
        let mut t = tree(&dirs, &files);
        let g = same_size(&t, &SystemPaths::default(), cfg!(windows));
        assert_eq!(g.len(), 1, "only sizes with two files of at least 1 MiB");
        assert_eq!(g[0].len(), 2);
        t.files[0].flags = crate::pro::diskspace::F_REPARSE;
        assert!(same_size(&t, &SystemPaths::default(), cfg!(windows)).is_empty(), "a cloud placeholder is never compared");
    }

    fn scratch(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("tmop-dupes-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn file(dir: &Path, name: &str, bytes: &[u8]) -> DupFile {
        std::fs::write(dir.join(name), bytes).unwrap();
        DupFile { path: dir.join(name), size: bytes.len() as u64, modified: None }
    }

    /// Content compared in a temporary folder: equal files are found, a file differing only after
    /// the first 64 KiB is not, a second hard link to a file is no duplicate, a blocked or missing
    /// file is skipped, a cancel keeps nothing.
    #[test]
    fn finds_duplicates_by_content() {
        let d = scratch("find");
        let mut data = vec![7u8; 200_000];
        let a = file(&d, "a.bin", &data);
        let b = file(&d, "b.bin", &data);
        data[150_000] = 8;
        let c = file(&d, "c.bin", &data); // same size and head, different later
        let blocked = file(&d, "blocked.bin", &vec![7u8; 200_000]);
        let gone = DupFile { path: d.join("missing.bin"), size: 200_000, modified: None };
        std::fs::hard_link(d.join("a.bin"), d.join("a-link.bin")).unwrap();
        let link = DupFile { path: d.join("a-link.bin"), size: 200_000, modified: None };
        let groups = vec![vec![a.clone(), b.clone(), c, blocked.clone(), gone, link]];
        let allowed = |p: &Path, _: u64| p != blocked.path;
        let mut seen = Vec::new();
        let sets = find(groups.clone(), &SystemPaths::default(), &allowed, &AtomicBool::new(false), &mut |p| seen.push(p.clone())).expect("not cancelled");
        assert_eq!(sets.len(), 1, "{sets:?}");
        let mut got: Vec<PathBuf> = sets[0].files.iter().map(|f| f.path.clone()).collect();
        got.sort();
        assert_eq!(got, vec![a.path.clone(), b.path.clone()], "c differs after the head; the link is the same file as a");
        let last = seen.last().unwrap();
        assert_eq!((last.files_done, last.files_total, last.sets), (6, 6, 1));
        assert_eq!(last.skipped, 3, "blocked, missing and the hard link");
        assert!(last.bytes_read > 0);
        // A cancel before the start keeps nothing.
        assert!(find(groups, &SystemPaths::default(), &allowed, &AtomicBool::new(true), &mut |_| {}).is_none());
        // Nothing to compare.
        assert_eq!(find(vec![], &SystemPaths::default(), &allowed, &AtomicBool::new(false), &mut |_| {}), Some(vec![]));
        let _ = std::fs::remove_dir_all(&d);
    }

    /// A file that changed size since the scan is not compared.
    #[test]
    fn a_changed_file_is_skipped() {
        let d = scratch("changed");
        let a = file(&d, "a.bin", &[1u8; 5000]);
        let mut b = file(&d, "b.bin", &[1u8; 5000]);
        b.size = 4000;
        let sets = find(vec![vec![a, b]], &SystemPaths::default(), &|_, _| true, &AtomicBool::new(false), &mut |_| {}).unwrap();
        assert!(sets.is_empty());
        let _ = std::fs::remove_dir_all(&d);
    }
}
