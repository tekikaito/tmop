//! Tests of the clean-up candidate rules (TESTING.md rules 73-78). Every inventory, path and
//! name here is made up.

use super::area::*;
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
    AppRef { name: name.into(), publisher: publisher.into(), version: version.into(), arch: names::arch_in(name), home: vec!["home".into()] }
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
    assert!(ALL_LEVELS.iter().all(|l| !is_ticked(*l, None)), "when in doubt nothing is ticked: every candidate is a conclusion");
    assert!(ALL_LEVELS.iter().all(|l| is_ticked(*l, Some(true)) && !is_ticked(*l, Some(false))), "the user's choice decides");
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
    let c = |p: &str, size: u64| Candidate { path: PathBuf::from(p), size, is_dir: false, level: Level::CheckFirst, reason: String::new(), files: 1, newest: None, node: None, file: None, warned: false, kept: None };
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
    let g = Group::ready(GroupKind::OldInstallers, found, &SystemPaths::default(), &classify);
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
    let w = |n: &str| Area::new(&sys, &[], '\\', true).holds(n);
    assert!(w(r"c:\users\me\videos\a.mkv") && w(r"d:\backup\a.iso"));
    for n in [r"c:\windows\x.dll", r"c:\program files\app\a.pak", r"c:\programdata\x\a.bin", r"c:\users\me\appdata\local\x.bin", r"c:\$windows.~bt\x", r"c:\windows.old\x"] {
        assert!(!w(n), "{n}");
    }
    let u = |n: &str| Area::new(&SystemPaths::default(), &[], '/', false).holds(n);
    assert!(u("/home/me/Videos/a.mkv") && u("/media/disk/a.iso") && u("/tmp/x"));
    for n in ["/usr/lib/x", "/var/lib/x", "/opt/app/x", "/home/me/.cache/x", "/home/me/.local/share/x", "/Users/me/Library/x", "/System/x"] {
        assert!(!u(n), "{n}");
    }
    // Installed apps' folders anywhere, dot folders on Windows too, tool and game libraries.
    let used = [UsedPath { path: r"d:\apps\editor".into(), what: "installed app Editor".into(), dir: true }];
    let a = Area::new(&sys, &used, '\\', true);
    assert!(!a.holds(r"d:\apps\editor\big.img") && a.holds(r"d:\apps\editorial\big.iso"));
    for n in [r"c:\users\me\.toolcache\blob", r"d:\steamlibrary\steamapps\common\g\a.pak", r"e:\epic games\g\a.pak", r"d:\src\web\node_modules\x\a.node", r"c:\users\me\miniconda3\pkgs\a.tar"] {
        assert!(!w(n), "{n}");
    }
    assert!(!u("/home/me/Games/SteamLibrary/steamapps/a.pak"));
    let _ = (w(""), u("")); // never panics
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
fn leftover_bases_are_the_app_data_folders() {
    assert_eq!(bases(), vec![r"c:\programdata", r"c:\users\me\appdata\local", r"c:\users\me\appdata\roaming", r"c:\users\me\appdata\locallow"], "no Program Files, no Local\\Programs");
    let sys = SystemPaths { local_appdata: r"c:\users\me\appdata\local".into(), roaming: r"e:\roam".into(), local_low: r"f:\low".into(), other_appdata: vec![r"g:\scratch".into()], ..Default::default() };
    assert_eq!(leftover_bases(&sys, '\\'), vec![r"c:\users\me\appdata\local", r"e:\roam", r"f:\low"], "the system's folders, no siblings, not the environment's own");
    assert!(shared_name("TMOP"), "TMOP's own data");
    assert!(shared_name("Programs"), "Local\\Programs itself is no candidate either");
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
        let f = FolderFacts { name, norm: &norm, size, newest: newest_days.map(ago), created: Some(ago(2000)), unreadable, keep: false };
        leftover_call(&f, &bases, &apps, &used, '\\', now())
    };
    let pf = r"c:\program files";
    let roaming = r"c:\users\me\appdata\roaming";
    let big = 50 << 20;
    // A leftover: nothing points there, no app name, old, big enough.
    let ok = call("Gone Tool", roaming, Some(400), big, false).expect("a leftover");
    assert!(ok.starts_with("TMOP found no installed app, service, startup entry or running program for this folder. It does not check scheduled tasks, Store apps or other users' apps."), "{ok}");
    assert!(ok.ends_with("Nothing in it changed for 13 months"), "{ok}");
    assert_eq!(GroupKind::Leftovers.title(), "Possible leftovers");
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
    let f = FolderFacts { name: "Cache2", norm: r"c:\users\me\appdata\local\deep\cache2", size: big, newest: Some(ago(999)), created: Some(ago(999)), unreadable: false, keep: false };
    assert!(why(leftover_call(&f, &bases, &apps, &used, '\\', now())).contains("installed app Deep"));
    // Keep-worthy contents, and the folder's own creation time.
    let f = FolderFacts { name: "Gone Tool", norm: r"c:\programdata\gone tool", size: big, newest: Some(ago(999)), created: Some(ago(999)), unreadable: false, keep: false };
    let call = |f: &FolderFacts| leftover_call(f, &bases, &apps, &used, '\\', now());
    assert!(call(&f).is_ok());
    assert!(why(call(&FolderFacts { keep: true, ..f.clone() })).contains("keys"));
    assert!(why(call(&FolderFacts { created: Some(ago(10)), ..f.clone() })).contains("recently"), "old files unpacked last week");
    assert!(why(call(&FolderFacts { created: None, ..f.clone() })).contains("creation time"));
    // No apps known at all: the paths and the age still decide.
    assert!(leftover_call(&FolderFacts { name: "Gone Tool", norm: r"c:\program files\gone tool", size: big, newest: Some(ago(999)), created: Some(ago(999)), unreadable: false, keep: false }, &bases, &[], &[], '\\', now()).is_ok());
}

#[test]
fn shared_names() {
    for n in ["Microsoft", "microsoft office", "WindowsPowerShell", "Common Files", "regid.1991-06.com.example", ".config", "Package Cache", "Intel", "$x", " Temp ", "FLEXnet", "SafeNet Sentinel", "Electrum", "GnuPG", "OpenSSH", "KeePassXC", "Mozilla", "Thunderbird", "chocolatey", "scoop", "npm-cache", "pip", "cargo", "rustup", "jupyter", "ms-playwright", "Saved Games", "My Games"] {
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
    assert_eq!(file_kind("tool-2.4.1.exe"), None, "a version alone makes no setup file");
    assert_eq!(file_kind("tool.AppImage"), None, "an AppImage is the program itself");
    assert_eq!(file_kind("game.exe"), None, "an .exe not named like a setup may be a portable program");
    assert_eq!(file_kind("pkg.deb"), Some(FileKind::Installer));
    assert_eq!(file_kind("photos.zip"), Some(FileKind::Archive));
    assert_eq!(file_kind("src.tar.gz"), Some(FileKind::Archive));
    assert_eq!(file_kind("os.iso"), Some(FileKind::DiskImage));
    assert_eq!(file_kind("notes.txt"), None);
    assert_eq!(file_kind(""), None);
}

/// "uninstall" is no "install".
#[test]
fn an_uninstaller_is_no_setup_file() {
    assert_eq!(file_kind("Uninstall.exe"), None);
    assert_eq!(file_kind("tool-uninstaller.exe"), None);
    assert_eq!(file_kind("tool-install.exe"), Some(FileKind::Installer));
}

#[test]
fn installers_against_a_made_up_inventory() {
    let apps = vec![app("Example Photo Studio", "Example Labs", "3.2.4"), app("Zeta Player", "Zeta Media", "1.0")];
    let a = Some(apps.as_slice());
    let there = |_: &Path| true;
    let call = |name: &str, days: u64| installer_call(name, Some(ago(days)), now(), a, &there);
    // The same version, or an older one of the same line, is installed: safe after a week.
    let (l, r) = call("Example-Photo-Studio-Setup-3.2.4.exe", INSTALLER_MATCHED_DAYS).unwrap();
    assert_eq!(l, Level::SafeToRemove);
    assert_eq!(r, "Setup file for Example Photo Studio, version 3.2.4. The same version is installed already (compared by name and version, not by publisher)");
    let (l, r) = call("example photo studio 3.2.1.msi", 30).unwrap();
    assert!(l == Level::SafeToRemove && r.contains("Version 3.2.4 is installed already"), "{r}");
    assert_eq!(call("Example-Photo-Studio-Setup-3.2.4.exe", INSTALLER_MATCHED_DAYS - 1), None, "too fresh");
    // A stale uninstall entry: neither its folder nor its uninstaller is on disk.
    let gone = installer_call("Example-Photo-Studio-Setup-3.2.4.exe", Some(ago(400)), now(), a, &|_| false).unwrap();
    assert!(gone.0 == Level::CheckFirst && gone.1.contains("files were not found"), "{gone:?}");
    let homeless = [AppRef { home: vec![], ..apps[0].clone() }];
    assert_eq!(installer_call("Example-Photo-Studio-Setup-3.2.4.exe", Some(ago(400)), now(), Some(&homeless), &there).unwrap().0, Level::CheckFirst, "no place on record");
    // A newer installer or another line: only old ones, and never safe.
    assert_eq!(call("example-photo-studio-3.2.9.msi", 30), None);
    let (l, r) = call("example-photo-studio-3.2.9.msi", 100).unwrap();
    assert!(l == Level::CheckFirst && r.contains("version 3.2.9, newer than the installed"), "{r}");
    for f in ["example-photo-studio-3.1.msi", "example-photo-studio-2.2.msi"] {
        let (l, r) = call(f, 100).unwrap();
        assert!(l == Level::CheckFirst && r.contains("can't tell whether this setup is still needed"), "{f}: {r}");
    }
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
    assert_eq!(installer_call("old.msi", None, now(), a, &there), None, "an unknown date is never old");
    let (l, _) = installer_call("Example-Photo-Studio-Setup-3.2.4.exe", Some(ago(100)), now(), None, &there).unwrap();
    assert_eq!(l, Level::CheckFirst, "without the apps list nothing is safe");
}

// ---------------------------------------------------------------- rule 77: large untouched

#[test]
fn large_untouched_files() {
    let big = LARGE_MIN;
    let call = |size, m: Option<u64>, a: Option<u64>, clock| untouched_call(size, m.map(ago), a.map(ago), clock, now());
    let (l, r) = call(big, Some(400), Some(400), AccessClock::Kept).unwrap();
    assert!(l == Level::CheckFirst && r == "Not changed for 13 months; not opened for 13 months either", "{r}");
    assert_eq!(call(big, Some(400), Some(10), AccessClock::Kept), None, "opened recently");
    assert_eq!(call(big, Some(400), Some(10), AccessClock::Off), None, "a recent access counts even when updates are off");
    let (_, r) = call(big, Some(400), Some(400), AccessClock::Off).unwrap();
    assert!(r.contains("does not record when files are opened"), "a stale last access is not taken as 'not used': {r}");
    let (_, r) = call(big, Some(400), None, AccessClock::Unknown).unwrap();
    assert!(r.contains("not known"), "no reading is not 'never used': {r}");
    let (_, r) = call(big, Some(400), Some(500), AccessClock::Unknown).unwrap();
    assert!(r.contains("may be out of date"), "{r}");
    assert_eq!(call(big, Some(LARGE_IDLE_DAYS - 1), None, AccessClock::Kept), None);
    assert_eq!(call(big - 1, Some(999), None, AccessClock::Kept), None);
    assert_eq!(call(big, None, None, AccessClock::Kept), None, "an unknown date is never old");
    assert_eq!(untouched_call(big, Some(ago(999)), Some(now() + Duration::from_secs(DAY)), AccessClock::Kept, now()), None, "an access in the future: not untouched");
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

/// A folder as walked: 20 MB in one file changed `days` ago.
fn walked(days: u64) -> live::Walked {
    live::Walked { size: 20 << 20, files: 1, newest: Some(ago(days)), denied: false, keep: false }
}

#[test]
fn groups_from_a_made_up_tree() {
    // 0 scan, 1 ProgramData, 2 ProgramData\Gone Tool, 3 ProgramData\Example Studio,
    // 4 Users, 5 me, 6 Downloads, 7 Videos, 8 ProgramData\Blocked Vendor, 9 data,
    // 10 Program Files, 11 Program Files\Old Program, 12 Desktop, 13 ProgramData\Quiet Mailer, 14 its Profiles
    let dirs = [("scan", NO_PARENT), ("ProgramData", 0), ("Gone Tool", 1), ("Example Studio", 1), ("Users", 0), ("me", 4), ("Downloads", 5), ("Videos", 5), ("Blocked Vendor", 1), ("data", 0), ("Program Files", 0), ("Old Program", 10), ("Desktop", 5), ("Quiet Mailer", 1), ("Profiles", 13)];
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
        (11, "old.dll", 90 * mb, 900, None),
        (12, "Holiday-2019.zip", 40 * mb, 900, None),
        (12, "Example-Studio-Setup-2.0.exe", 45 * mb, 900, None),
        (14, "inbox", 70 * mb, 900, None),
    ];
    let t = tree(&dirs, &files);
    let at = |rel: &[&str]| norm_path(&rel.iter().fold(root(), |p, c| p.join(c)));
    let sys = SystemPaths {
        program_files: vec![at(&["Program Files"])],
        program_data: at(&["ProgramData"]),
        known: vec![(at(&["Users", "me", "Downloads"]), "Downloads"), (at(&["Users", "me", "Videos"]), "Videos"), (at(&["Users", "me", "Desktop"]), "Desktop")],
        ..Default::default()
    };
    let inp = Inputs { sys, apps: Ok(vec![app("Example Studio", "Example", "2.0")]), used: vec![], access: AccessClock::Kept, windows: true, now: now(), hints: vec![], unread: vec![], facts: |_| Some(Some(ago(900))), exists: |_| true, measure: |_| Some(walked(900)) };
    let blocked = at(&["ProgramData", "Blocked Vendor"]);
    let classify = |p: &Path, _: ItemMeta| if norm_path(p) == blocked { Verdict::Blocked("protected".into()) } else { Verdict::Allowed };
    let groups = from_tree(&t, &inp, &classify);
    let names = |g: &Group| g.items.iter().map(|c| c.path.file_name().unwrap().to_string_lossy().into_owned()).collect::<Vec<_>>();
    let g = |k: GroupKind| groups.iter().find(|g| g.kind == k).unwrap();
    // Leftovers need the Windows inventory (the paths here are this OS's, the rule is the same).
    let left = g(GroupKind::Leftovers);
    assert_eq!(left.state, GroupState::Ready);
    assert_eq!(names(left), vec!["Gone Tool"], "Example Studio matches an installed app; Program Files is left alone; a folder holding mail profiles is kept");
    let young = Inputs { facts: |_| Some(Some(ago(5))), ..inp.clone() };
    assert!(from_tree(&t, &young, &classify)[0].items.is_empty(), "folders made last week, whatever their files say");
    assert!(from_tree(&t, &young, &classify)[1].items.is_empty(), "files copied here last week keep their old modification time");
    let links = Inputs { facts: |_| None, ..inp.clone() };
    assert!(from_tree(&t, &links, &classify)[..2].iter().all(|g| g.items.is_empty()), "links and junctions are never offered");
    let undated = Inputs { facts: |_| Some(None), ..inp.clone() };
    assert!(from_tree(&t, &undated, &classify)[..2].iter().all(|g| g.items.iter().all(|c| c.level != Level::SafeToRemove && !c.is_dir)), "an unknown creation time is never safe");
    // The walk of now decides, not the scan: changed, kept or unreadable since.
    for w in [|_: &Path| Some(walked(3)), |_: &Path| Some(live::Walked { keep: true, ..walked(900) }), |_: &Path| Some(live::Walked { denied: true, ..walked(900) }), |_: &Path| None] {
        assert!(from_tree(&t, &Inputs { measure: w, ..inp.clone() }, &classify)[0].items.is_empty());
    }
    // A stale uninstall entry makes nothing safe.
    let stale = Inputs { exists: |_| false, ..inp.clone() };
    assert!(from_tree(&t, &stale, &classify)[1].items.iter().all(|c| c.level != Level::SafeToRemove));
    // A startup shortcut of that name; services that could not be read.
    let hinted = Inputs { hints: vec![AppRef { name: "Gone Tool".into(), ..Default::default() }], ..inp.clone() };
    assert!(from_tree(&t, &hinted, &classify)[0].items.is_empty(), "a startup shortcut's name counts as an app's");
    let unread = Inputs { unread: vec!["services (access denied)".into()], ..inp.clone() };
    assert!(matches!(&from_tree(&t, &unread, &classify)[0].state, GroupState::NotRead(w) if w.contains("services (access denied)")), "an unread list is never an empty one");
    // One file name at any depth keeps the folder (the content test sees the scan's names), and an
    // unreadable folder is said instead of "nothing found".
    let mut saves = tree(&[dirs.as_slice(), &[("deep", 2)]].concat(), &[files.as_slice(), &[(15, "slot1.dat", 1, 900, None)]].concat());
    assert!(from_tree(&saves, &inp, &classify)[0].items.is_empty());
    saves.nodes[15].denied = true;
    assert_eq!(from_tree(&saves, &inp, &classify)[0].note, "1 folder could not be read");
    assert_eq!(left.blocked, 1, "a blocked folder is never listed");
    assert!(left.items.iter().all(|c| c.level == Level::CheckFirst && c.is_dir && c.node.is_some()));
    let inst = g(GroupKind::OldInstallers);
    assert_eq!(names(inst), vec!["Example-Studio-Setup-2.0.exe", "Example-Studio-Setup-2.0.exe", "Holiday-2019.zip", "old-archive.zip"]);
    assert_eq!(inst.items.iter().map(|c| c.level).collect::<Vec<_>>(), vec![Level::SafeToRemove, Level::YourDecision, Level::YourDecision, Level::CheckFirst], "Downloads by the rule, the Desktop is personal in this group too");
    let large = g(GroupKind::LargeUntouched);
    assert_eq!(names(large), vec!["disk-backup.img", "film.mkv"], "program files and recently opened files are left out");
    assert_eq!(large.items[1].level, Level::YourDecision, "a video is personal");
    // Off Windows the leftovers say so; the installers lose the version match.
    let unix = Inputs { windows: false, ..inp.clone() };
    let groups = from_tree(&t, &unix, &classify);
    assert_eq!(groups[0].state, GroupState::NotAvailable(NOT_AVAILABLE.into()));
    assert!(groups[0].items.is_empty());
    assert_eq!(names(&groups[1]), vec!["Example-Studio-Setup-2.0.exe", "Holiday-2019.zip", "old-archive.zip"], "by age alone");
    assert_eq!(groups[1].items[0].level, Level::YourDecision, "never safe without the apps list");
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
    let dir = norm_path(&root().join("app"));
    rules.inv.app_dirs.push((dir, "App".into()));
    rules.inv.app_dirs.push((norm_path(Path::new(if cfg!(windows) { r"X:\" } else { "/" })), "Careless".into()));
    rules.inv.startup_names.push("Tray Shortcut".into());
    rules.inv.unread.push("drivers".into());
    rules.inv.service_images.push(("s".into(), "Svc".into()));
    rules.inv.startup_targets.push(("t".into(), "Run".into()));
    rules.inv.process_exes.push(("p".into(), 7, "p.exe".into()));
    let inp = Inputs::new(&rules, Ok(vec![UninstallEntry { key: "{0-1}".into(), icon: if cfg!(windows) { r"C:\x\a.ico".into() } else { "/x/a.ico".into() }, ..Default::default() }]), AccessClock::Unknown, false, now());
    let got: Vec<(&str, bool)> = inp.used.iter().map(|u| (u.what.as_str(), u.dir)).collect();
    assert_eq!(got, vec![("installed app App", true), ("service or driver Svc", false), ("startup entry Run", false), ("running program p.exe", false), ("uninstall entry {0-1}", false)], "an entry without a name still protects its paths; a drive is no app's folder");
    assert_eq!((inp.hints.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(), inp.unread.clone()), (vec!["Run", "Tray Shortcut"], vec!["drivers".to_string()]));
}

// ---------------------------------------------------------------- rule 78: duplicates

mod dupes_tests {
    use super::super::dupes::*;
    use super::*;
    use std::sync::atomic::AtomicBool;

    fn f(path: &Path, days: Option<u64>) -> DupFile {
        DupFile { path: path.to_path_buf(), size: 10, len: 10, modified: days.map(ago), web_mark: false }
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
        let files = [(0, "x.img", 2 * mb, 1, None), (1, "y.img", 2 * mb, 1, None), (1, "z.img", 3 * mb, 1, None), (1, "tiny1", 10, 1, None), (0, "tiny2", 10, 1, None)];
        let mut t = tree(&dirs, &files);
        let same = |t: &Tree| same_size(t, &SystemPaths::default(), &[], cfg!(windows));
        let (g, out) = same(&t);
        assert_eq!(out, Skips { small: 2, ..Default::default() });
        assert_eq!(g.len(), 1, "only sizes with two files of at least 1 MiB");
        assert_eq!(g[0].len(), 2);
        t.files[0].flags = crate::pro::diskspace::F_REPARSE;
        let (g, out) = same(&t);
        assert!(g.is_empty() && out.cloud == 1, "a cloud placeholder is never compared, and is counted");
        t.files[0].flags = crate::pro::diskspace::F_HIDDEN;
        assert_eq!(same(&t).1.hidden, 1);
        // Programs, keys, wallets and mail are left out by name; so are the files of a key folder.
        let dirs = [("scan", NO_PARENT), ("a", 0), (".x", 0), ("Keys", 0)];
        let files = [(1, "a.dll2", 2 * mb, 1, None), (1, "b.exe", 2 * mb, 1, None), (1, "wallet-old.zip", 2 * mb, 1, None), (1, "me.kdbx", 2 * mb, 1, None), (1, "box.pst", 2 * mb, 1, None), (3, "x.zip", 2 * mb, 1, None)];
        let (g, out) = same(&tree(&dirs, &files));
        assert!(g.is_empty(), "{g:?}");
        assert_eq!(out, Skips { program: 5, sensitive: 1, ..Default::default() }, "b.exe makes its folder a program folder");
        let (g, out) = same(&tree(&dirs, &[&files[..1], &files[2..]].concat()));
        assert!(g.is_empty(), "{g:?}");
        assert_eq!(out, Skips { sensitive: 4, ..Default::default() });
    }

    fn file(dir: &Path, name: &str, bytes: &[u8]) -> DupFile {
        std::fs::write(dir.join(name), bytes).unwrap();
        // The size as the scan has it: allocated blocks off Windows.
        let size = crate::pro::diskspace::allocated(&std::fs::metadata(dir.join(name)).unwrap());
        DupFile { path: dir.join(name), size, len: 0, modified: None, web_mark: false }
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
        let gone = DupFile { path: d.join("missing.bin"), size: a.size, len: 0, modified: None, web_mark: false };
        std::fs::hard_link(d.join("a.bin"), d.join("a-link.bin")).unwrap();
        let link = DupFile { path: d.join("a-link.bin"), size: a.size, len: 0, modified: None, web_mark: false };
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
        assert_eq!(last.skips, Skips { blocked: 1, changed: 1, hard_link: 1, ..Default::default() }, "each with its reason");
        assert!(sets[0].files.iter().all(|f| f.len == 200_000 && f.modified.is_some()), "as they were when compared");
        assert!(last.bytes_read > 0);
        // A cancel before the start keeps nothing.
        assert!(find(groups, &SystemPaths::default(), &allowed, &AtomicBool::new(true), &mut |_| {}).is_none());
        // Nothing to compare.
        assert_eq!(find(vec![], &SystemPaths::default(), &allowed, &AtomicBool::new(false), &mut |_| {}), Some(vec![]));
    }

    /// A file that changed size since the scan is not compared.
    #[test]
    fn a_changed_file_is_skipped() {
        let d = scratch("changed");
        let a = file(&d, "a.bin", &[1u8; 5000]);
        let mut b = file(&d, "b.bin", &[1u8; 5000]);
        b.size += 4096;
        let sets = find(vec![vec![a, b]], &SystemPaths::default(), &|_, _| true, &AtomicBool::new(false), &mut |_| {}).unwrap();
        assert!(sets.is_empty());
    }

    /// A made-up disk: content by path, some files cloud placeholders or with extra data. It
    /// notes what was opened.
    #[derive(Default)]
    struct FakeDisk {
        files: Vec<(&'static str, &'static [u8], bool, Option<Extra>)>,
        opened: std::cell::RefCell<Vec<String>>,
    }

    impl Disk for FakeDisk {
        fn facts(&self, p: &Path) -> std::io::Result<Facts> {
            let f = self.files.iter().find(|f| Path::new(f.0) == p).ok_or(std::io::ErrorKind::NotFound)?;
            // The scan counts 4096-byte blocks here, as off Windows: size and length differ.
            Ok(Facts { is_file: true, scan_size: 4096, len: f.1.len() as u64, modified: Some(ago(1)), placeholder: f.2 })
        }
        fn extra_data(&self, p: &Path) -> Option<Extra> {
            self.files.iter().find(|f| Path::new(f.0) == p).and_then(|f| f.3)
        }
        fn open(&self, p: &Path) -> std::io::Result<Opened> {
            self.opened.borrow_mut().push(p.display().to_string());
            let i = self.files.iter().position(|f| Path::new(f.0) == p).ok_or(std::io::ErrorKind::NotFound)?;
            Ok((Box::new(self.files[i].1), Some((1, i as u64))))
        }
    }

    /// Every input gives the same hash.
    struct Collide;
    impl std::hash::Hasher for Collide {
        fn finish(&self) -> u64 {
            7
        }
        fn write(&mut self, _: &[u8]) {}
    }

    fn run_fake(d: &FakeDisk, collide: bool) -> (Vec<DupSet>, Skips) {
        let g = vec![d.files.iter().map(|x| DupFile { path: x.0.into(), size: 4096, len: 0, modified: None, web_mark: false }).collect()];
        let mut skips = Skips::default();
        let hasher = move || -> Box<dyn std::hash::Hasher> { if collide { Box::new(Collide) } else { Box::new(std::hash::DefaultHasher::new()) } };
        let sets = find_with(g, &SystemPaths::default(), &|_, _| true, &AtomicBool::new(false), &mut |p| skips = p.skips, d, &hasher).unwrap();
        (sets, skips)
    }

    fn paths(s: &DupSet) -> Vec<String> {
        s.files.iter().map(|f| f.path.display().to_string()).collect()
    }

    /// The scan's size is in blocks, the length is not: equal files are still found, on every OS.
    #[test]
    fn sizes_in_blocks_do_not_hide_duplicates() {
        let d = FakeDisk { files: vec![("a", b"same", false, Some(Extra::None)), ("b", b"same", false, Some(Extra::None)), ("c", b"longer", false, Some(Extra::None))], ..Default::default() };
        let (sets, skips) = run_fake(&d, false);
        assert_eq!((sets.len(), paths(&sets[0]), skips), (1, vec!["a".to_string(), "b".into()], Skips::default()));
    }

    /// Two different files whose hashes collide are told apart by the byte comparison.
    #[test]
    fn a_hash_is_never_proof() {
        let d = FakeDisk { files: vec![("a", b"same", false, Some(Extra::None)), ("x", b"diff", false, Some(Extra::None)), ("b", b"same", false, Some(Extra::None))], ..Default::default() };
        let (sets, _) = run_fake(&d, true);
        assert_eq!((sets.len(), paths(&sets[0])), (1, vec!["a".to_string(), "b".into()]));
    }

    /// Cloud placeholders and offline files are never opened, files with other data streams
    /// neither; all are counted.
    #[test]
    fn placeholders_are_never_opened() {
        let d = FakeDisk {
            files: vec![("a", b"same", false, Some(Extra::None)), ("cloud", b"same", true, Some(Extra::None)), ("b", b"same", false, Some(Extra::WebMark)), ("streams", b"same", false, Some(Extra::Other)), ("odd", b"same", false, None)],
            ..Default::default()
        };
        let (sets, skips) = run_fake(&d, false);
        assert!(d.opened.borrow().iter().all(|p| p == "a" || p == "b"), "{:?}", d.opened.borrow());
        assert_eq!(paths(&sets[0]), vec!["a", "b"]);
        assert_eq!(skips, Skips { cloud: 1, extra_data: 1, unreadable: 1, ..Default::default() });
        let g = group(&sets, &SystemPaths::default(), &|_, _| Verdict::Allowed);
        assert!(g.items[0].reason.contains("Only one of the two carries the mark"), "{}", g.items[0].reason);
    }

    /// The Windows attributes that mean "opening may download it", on a real temporary file.
    #[cfg(windows)]
    #[test]
    fn offline_files_count_as_cloud_and_streams_are_seen() {
        use windows::core::HSTRING;
        use windows::Win32::Storage::FileSystem::{SetFileAttributesW, FILE_ATTRIBUTE_OFFLINE};
        let d = scratch("offline");
        let a = file(&d, "a.bin", &[1u8; 5000]);
        let b = file(&d, "b.bin", &[1u8; 5000]);
        // SAFETY: a plain call on a file this test made.
        unsafe { SetFileAttributesW(&HSTRING::from(b.path.as_path()), FILE_ATTRIBUTE_OFFLINE) }.unwrap();
        assert!(RealDisk.facts(&b.path).unwrap().placeholder && !RealDisk.facts(&a.path).unwrap().placeholder);
        assert_eq!(RealDisk.extra_data(&a.path), Some(Extra::None));
        std::fs::write(format!("{}:Zone.Identifier", a.path.display()), b"[ZoneTransfer]").unwrap();
        assert_eq!(RealDisk.extra_data(&a.path), Some(Extra::WebMark));
        std::fs::write(format!("{}:notes", a.path.display()), b"x").unwrap();
        assert_eq!(RealDisk.extra_data(&a.path), Some(Extra::Other));
    }

    /// A folder target holding the kept copy takes the set's items out.
    #[test]
    fn a_folder_with_the_kept_copy_takes_the_items_out() {
        let kept = Path::new("old").join("k").display().to_string();
        let sets = [set(&[&kept, "c1", "c2"], 0)];
        let mut t = vec![Target { is_dir: true, ..target("old") }, target("c1"), target("c2"), target("other")];
        assert_eq!(protect_kept(&mut t, &sets), 2);
        assert_eq!(t.iter().map(|t| t.path.to_str().unwrap()).collect::<Vec<_>>(), vec!["old", "other"]);
        // Every copy in a folder that goes: the folder with the kept copy stays.
        let c = Path::new("older").join("c").display().to_string();
        let mut t = vec![target("old"), target("older")];
        assert_eq!(protect_kept(&mut t, &[set(&[&kept, &c], 0)]), 1);
        assert_eq!(t[0].path, PathBuf::from("older"));
    }

    /// The check right before deleting: kept copy there, both unchanged in length and time.
    #[test]
    fn guards_need_the_kept_copy_and_unchanged_files() {
        let sets = [DupSet { size: 10, files: vec![f(Path::new("k"), Some(5)), f(Path::new("c"), Some(4)), f(Path::new("d"), Some(4))], keep: 0, keep_why: String::new() }];
        let g = guards_for(&[target("c"), target("unrelated")], &sets);
        assert_eq!((g.len(), g[0].item.path.to_str(), g[0].kept.path.to_str()), (1, Some("c"), Some("k")));
        let g2 = guards_for(&[target("c"), target("k")], &sets);
        assert!(g2.len() == 2 && g2.iter().all(|g| g.kept.path == Path::new("d")), "the kept copy goes too: checked against one that stays");
        let stat = |k: Option<(u64, u64)>, c: Option<(u64, u64)>| check_guard(&g[0], &move |p: &Path| if p == Path::new("k") { k } else { c }.map(|(len, days)| (len, Some(ago(days)))));
        assert_eq!(stat(Some((10, 5)), Some((10, 4))), Ok(()));
        assert!(stat(None, Some((10, 4))).unwrap_err().contains("gone"));
        assert!(stat(Some((11, 5)), Some((10, 4))).unwrap_err().contains("keep changed"));
        assert!(stat(Some((10, 1)), Some((10, 4))).unwrap_err().contains("keep changed"), "same size, new time");
        assert!(stat(Some((10, 5)), Some((9, 4))).unwrap_err().contains("changed"));
        assert!(stat(Some((10, 5)), Some((10, 3))).unwrap_err().contains("changed"));
        assert!(stat(Some((10, 5)), None).is_err());
    }
}

// ---------------------------------------------------------------- review of #350

/// The review's installer examples against [`installer_call`]: at most Check first, with a text
/// that reads as a sentence.
#[test]
fn unsure_installers_are_never_safe() {
    let py = || app("Python 3.12.0 (64-bit)", "", "3.12.150.0");
    let quill = || app("Quillby 2.1", "", "2.1");
    let cases = [
        ("Example-Studio-Setup-2.0.exe", app("Example Studio Pro", "", "3.0")),
        ("python-2.7.18.amd64.msi", py()),
        ("python-3.12.7-amd64-setup.exe", py()),
        ("python-3.11.9-setup.exe", py()),
        ("driver-setup-1.2.exe", app("Example Audio Driver", "", "5.0")),
        ("example-viewer-setup-2.0-x86.exe", app("Example Viewer (x64)", "", "2.0")),
        ("example-viewer-setup-3.2.exe", app("Example Viewer", "", "2024.1")),
        ("quillby-full-setup-2.1.exe", quill()),
        ("quillby-online-setup-2.1.exe", quill()),
        ("quillby-setup-2.0.exe", quill()),
        ("quillby-setup-2.1.exe", app("Quillby Installer", "", "2.1")),
    ];
    for (file, a) in cases {
        let (l, r) = installer_call(file, Some(ago(400)), now(), Some(&[a]), &|_| true).unwrap();
        assert_eq!(l, Level::CheckFirst, "{file}: {r}");
        assert!(!r.contains("(64-bit) 2.7.18"), "{r}");
    }
    // Not named like a setup file: never listed, whatever is installed.
    for file in ["Quarterly Report 2023.10.exe", "quillby-viewer-2.1.exe", "quillby-2.1.exe", "python-3.12.7-amd64.exe", "quillby-full-2.1.exe"] {
        assert_eq!(installer_call(file, Some(ago(400)), now(), Some(&[quill(), py()]), &|_| true), None, "{file}");
    }
    assert_eq!(installer_call("quillby-setup-2.1.exe", Some(ago(400)), now(), Some(&[quill()]), &|_| true).unwrap().0, Level::SafeToRemove, "everything holds");
}

/// Every trace of an entry counts: hidden components, entries without a name, uninstallers and
/// icons with quotes, arguments and icon numbers.
#[test]
fn uninstall_entries_leave_traces() {
    assert_eq!(command_file(r#""C:\ProgramData\Foo Bar\un.exe" /S"#).as_deref(), Some(r"C:\ProgramData\Foo Bar\un.exe"));
    assert_eq!(command_file(r"C:\ProgramData\Foo Bar\un.exe /S").as_deref(), Some(r"C:\ProgramData\Foo Bar\un.exe"));
    assert_eq!(command_file(r"C:\ProgramData\Foo\app.ico,-3").as_deref(), Some(r"C:\ProgramData\Foo\app.ico"));
    assert_eq!(command_file("MsiExec.exe /X{0-1}"), None);
    assert_eq!(command_file(""), None);
    let e = UninstallEntry { key: "{0-1}".into(), uninstall: r"rundll32.exe C:\ProgramData\Quiet One\un.dll,Remove".into(), ..Default::default() };
    assert_eq!(trace_paths(&e), vec![(r"C:\ProgramData\Quiet One\un.dll,Remove".to_string(), false)]);
    let e2 = UninstallEntry { location: r#""D:\Apps\Tool\""#.into(), key: "Tool_is1".into(), scope: "Machine (32-bit)".into(), ..Default::default() };
    assert_eq!(trace_paths(&e2), vec![(r"D:\Apps\Tool".to_string(), true)]);
    let (apps, used) = entries_to_refs(&[e, e2], &SystemPaths::default());
    assert_eq!((apps.len(), apps[0].name.as_str(), apps[0].arch), (1, "Tool_is1", Some(names::Arch::X86)), "the key stands in for a missing name, a GUID does not");
    // Off Windows `D:\Apps\Tool` is one component, which is too broad for an app's folder.
    assert_eq!(used.len(), if cfg!(windows) { 2 } else { 1 });
    // The nameless entry's uninstaller keeps its folder off the list (paths normalised by hand:
    // this runs on every OS).
    let used = [UsedPath { path: used[0].path.to_lowercase().replace('/', "\\"), ..used[0].clone() }];
    let f = FolderFacts { name: "Quiet One", norm: r"c:\programdata\quiet one", size: 50 << 20, newest: Some(ago(999)), created: Some(ago(999)), unreadable: false, keep: false };
    assert!(leftover_call(&f, &bases(), &[], &used, '\\', now()).unwrap_err().contains("uninstall entry"));
    assert!(leftover_call(&f, &bases(), &[], &[], '\\', now()).is_ok());
}

#[test]
fn keep_worthy_contents() {
    for d in ["Profiles", "wallets", ".ssh", "Saves", "Mail", "Licenses"] {
        assert!(keep_worthy_dir(d), "{d}");
    }
    for f in ["db.KDBX", "id_ed25519", "wallet.dat", "mail.pst", "slot1.sav", "server.pem", "app.lic", "letter.docx"] {
        assert!(keep_worthy_file(f), "{f}");
    }
    assert!(!keep_worthy_dir("bin") && !keep_worthy_file("app.dll") && !keep_worthy_file(""));
}

/// A link, a junction or nothing at all gives no facts, so it is never offered (temporary folder).
#[test]
fn links_give_no_facts() {
    let d = scratch("links");
    let real = d.join("real");
    std::fs::create_dir(&real).unwrap();
    std::fs::write(d.join("f"), b"x").unwrap();
    assert!(item_facts(&real).is_some() && item_facts(&d.join("f")).is_some() && item_facts(&d.join("none")).is_none());
    #[cfg(windows)]
    let made = crate::pro::winutil::make_junction(&d.join("link"), &real);
    #[cfg(unix)]
    let made = std::os::unix::fs::symlink(&real, d.join("link")).is_ok();
    assert!(made, "the test needs its link");
    assert_eq!(item_facts(&d.join("link")), None);
}

/// A folder of this test's own, removed when it is dropped.
fn scratch(tag: &str) -> crate::testenv::TempDir {
    crate::testenv::TempDir::new(&format!("cand-{tag}"))
}

/// Deleting a folder drops the candidates in it; the duplicates' text names shared blocks.
#[test]
fn a_deleted_folder_drops_what_was_in_it() {
    let gone: std::collections::HashSet<&Path> = [Path::new("a")].into_iter().collect();
    assert!(gone_covers(&gone, &Path::new("a").join("b")) && gone_covers(&gone, Path::new("a")) && !gone_covers(&gone, Path::new("ab")));
    assert!(GroupKind::Duplicates.detail().contains("share blocks"));
}

/// The function the view runs puts the real delete classifier on every group.
#[test]
fn the_view_asks_the_delete_classifier() {
    let t = tree(&[("scan", NO_PARENT), ("data", 0)], &[(1, "vm.vmdk", LARGE_MIN, 900, None), (1, "free.img", LARGE_MIN + 1, 900, None)]);
    let groups = build_groups(&t, &Rules::default(), Ok(vec![]), AccessClock::Kept, true, now());
    let g = &groups[2];
    assert_eq!(g.items.len() + g.blocked, 2, "{g:?}");
    assert!(g.items.iter().filter(|c| c.path.file_name().unwrap() == "vm.vmdk").all(|c| c.reason.contains("The delete check warns")), "{g:?}");
    assert!(g.blocked > 0 || g.items.iter().any(|c| c.reason.contains("The delete check warns")), "{g:?}");
}

// ---------------------------------------------------------------- second review of #350

/// The folder of anything the inventory uses is a program's, unless it is too broad for one app.
#[test]
fn the_folder_of_everything_in_use_is_protected() {
    let sys = SystemPaths { system_root: r"c:\windows".into(), users_root: r"c:\users".into(), profiles: vec![r"c:\users\me".into()], known: vec![(r"c:\users\me\downloads".into(), "Downloads")], ..Default::default() };
    let used = |path: &str, dir: bool| UsedPath { path: path.into(), what: "x".into(), dir };
    let u = [
        used(r"d:\stuff\editor\unins000.exe", false),
        used(r"d:\svc\agent.exe", false),
        // Careless or shared places: they protect no more than the file itself.
        used(r"c:\", true),
        used(r"c:\users\me", true),
        used(r"c:\users\me\downloads\portable.exe", false),
        used(r"d:\lone.exe", false),
    ];
    let a = Area::new(&sys, &u, '\\', true);
    for n in [r"d:\stuff\editor\data.img", r"d:\stuff\editor\sub\x.img", r"d:\svc\x.img", r"c:\users\me\downloads\portable.exe", r"d:\lone.exe"] {
        assert!(!a.holds(n), "{n}");
    }
    for n in [r"d:\stuff\film.mkv", r"c:\users\me\videos\film.mkv", r"c:\users\me\downloads\film.mkv", r"d:\film.mkv"] {
        assert!(a.holds(n), "{n}");
    }
}

#[test]
fn broad_folders_are_never_one_apps() {
    let sys = SystemPaths {
        system_root: r"c:\windows".into(),
        users_root: r"c:\users".into(),
        program_files: vec![r"c:\program files".into()],
        program_data: r"c:\programdata".into(),
        profiles: vec![r"c:\users\me".into()],
        appdata: vec![r"c:\users\me\appdata".into()],
        local_appdata: r"c:\users\me\appdata\local".into(),
        known: vec![(r"c:\users\me\documents".into(), "Documents")],
        ..Default::default()
    };
    for d in ["", "c:", r"c:\", r"d:\", r"c:\windows", r"c:\users", r"c:\users\me", r"c:\program files", r"c:\program files\", r"c:\programdata", r"c:\users\me\documents", r"c:\users\me\appdata\roaming", r"c:\users\me\appdata\local\programs"] {
        assert!(broad_folder(d, &sys, '\\'), "{d}");
    }
    for d in [r"c:\program files\tool", r"d:\tool", r"c:\users\me\appdata\local\programs\tool", r"c:\users\me\documents\tool"] {
        assert!(!broad_folder(d, &sys, '\\'), "{d}");
    }
    // An app that keeps the environment's folders inside its own is still one app's folder ...
    let env = SystemPaths { other_appdata: vec![r"d:\tool\data\local".into()], temp: r"d:\tool\temp".into(), env_only: vec![r"d:\tool\data\local".into(), r"d:\tool\temp".into()], ..sys.clone() };
    assert!(!broad_folder(r"d:\tool", &env, '\\'));
    // ... the folders themselves are not, nor is one that holds a real folder as well.
    assert!(broad_folder(r"d:\tool\data\local", &env, '\\') && broad_folder(r"d:\tool\temp", &env, '\\') && broad_folder(r"c:\users\me\appdata", &env, '\\'));
    let wide = SystemPaths { temp: r"c:\".into(), env_only: vec![r"c:\".into()], known: vec![(r"c:\data\documents".into(), "Documents")], ..Default::default() };
    assert!(broad_folder(r"c:\data", &wide, '\\'), "a wrong TEMP frees nothing");
    let area = Area::new(&env, &[], '\\', true);
    assert!(!area.holds(r"d:\tool\data\local\x.iso"));
    let unix = SystemPaths { unix: crate::pro::diskdelete::unix::UnixPaths { homes: vec!["/home/me".into()], mounts: vec!["/".into(), "/media/me/disk".into()], ..Default::default() }, ..Default::default() };
    assert!(broad_folder("/media/me/disk", &unix, '/') && !broad_folder("/media/me/disk/tool", &unix, '/'), "one library at the top of a mounted drive hides no drive");
    assert!(["/", "/home", "/home/me", "/opt", "/usr/bin"].iter().all(|d| broad_folder(d, &unix, '/')) && !broad_folder("/opt/tool", &unix, '/'));
}

/// One uninstall entry with a drive or the profile as install folder empties no list.
#[test]
fn a_careless_uninstall_entry_empties_nothing() {
    let drive = if cfg!(windows) { r"X:\" } else { "/" };
    let e = |loc: &str| UninstallEntry { key: "k".into(), name: "Careless".into(), location: loc.into(), ..Default::default() };
    let sys = SystemPaths { profiles: vec![norm_path(&root().join("me"))], ..Default::default() };
    let own = root().join("tool").display().to_string();
    let (apps, used) = entries_to_refs(&[e(drive), e(&root().join("me").display().to_string()), e(&own)], &sys);
    assert_eq!(used.iter().map(|u| u.path.clone()).collect::<Vec<_>>(), vec![norm_path(Path::new(&own))]);
    assert_eq!(apps.iter().map(|a| a.home.len()).collect::<Vec<_>>(), vec![0, 0, 1], "and proves no app");
    let t = tree(&[("scan", NO_PARENT), ("data", 0)], &[(1, "a.img", LARGE_MIN, 900, None)]);
    let groups = build_groups(&t, &Rules::default(), Ok(vec![e(drive)]), AccessClock::Kept, true, now());
    assert_eq!(groups[2].items.len() + groups[2].blocked, 1);
}

/// Tool names count at the top of a drive or the profile; a user's own folder of that name in
/// Documents or on the Desktop is theirs.
#[test]
fn tool_names_only_at_the_top() {
    let sys = SystemPaths { profiles: vec![r"c:\users\me".into()], ..Default::default() };
    let w = |n: &str| Area::new(&sys, &[], '\\', true).holds(n);
    for n in [r"c:\users\me\go\pkg\a.zip", r"d:\games\g\a.dat", r"c:\tools\x\a.dat", r"d:\models\a.gguf", r"d:\src\venv\a.dat"] {
        assert!(!w(n), "{n}");
    }
    for n in [r"c:\users\me\documents\models\a.stl", r"c:\users\me\pictures\android\a.png", r"c:\users\me\desktop\go\a.zip", r"d:\work\cargo\a.xls"] {
        assert!(w(n), "{n}");
    }
    let unix = SystemPaths { unix: crate::pro::diskdelete::unix::UnixPaths { homes: vec!["/home/me".into()], ..Default::default() }, ..Default::default() };
    let u = |n: &str| Area::new(&unix, &[], '/', false).holds(n);
    assert!(!u("/home/me/go/a.zip") && u("/home/me/Documents/go/a.zip"));
}

/// Program files, and everything at or below a folder with a program in it, are left out; a
/// program lying in Downloads or a setup file does not make a program folder.
#[test]
fn program_files_and_folders_are_left_out() {
    for n in ["a.EXE", "b.dll", "c.sys", "d.ocx", "e.drv", "libx.so", "libx.so.6", "g.dylib", "h.node", "i.pak", "j.bin"] {
        assert!(program_file(n), "{n}");
    }
    assert!(!program_file("film.mkv") && !program_file("backup.img") && !program_file("some.song.mp3"));
    // 1 Downloads, 2 Game, 3 Game\data, 4 Setups, 5 build, 6 plain
    let dirs = [("scan", NO_PARENT), ("Downloads", 0), ("Game", 0), ("data", 2), ("Setups", 0), ("build", 0), ("plain", 0)];
    let big = LARGE_MIN;
    let files = [
        (1, "portable.exe", 1, 900, None), (1, "d.img", big, 900, None),
        (2, "game.exe", 1, 900, None), (3, "level.img", big, 900, None),
        (4, "tool-setup.exe", 1, 900, None), (4, "s.img", big, 900, None),
        (5, "CACHEDIR.TAG", 1, 900, None), (5, "b.img", big, 900, None),
        (6, "p.img", big, 900, None), (6, "engine.dll2", 1, 900, None), (6, "big.pak", big, 900, None),
    ];
    let t = tree(&dirs, &files);
    let sys = SystemPaths { known: vec![(norm_path(&root().join("Downloads")), "Downloads")], ..Default::default() };
    assert_eq!(program_folders(&t, &sys), vec![false, false, true, true, false, true, false]);
    let g = build_groups(&t, &Rules { sys, ..Default::default() }, Ok(vec![]), AccessClock::Kept, true, now()).remove(2);
    let mut got: Vec<_> = g.items.iter().map(|c| c.path.file_name().unwrap().to_string_lossy().into_owned()).collect();
    got.sort();
    assert_eq!(got, vec!["d.img", "p.img", "s.img"]);
    assert_eq!(g.note, "Not looked at: programs and files in program folders (3)");
}

/// A program's `bin`, `lib`, `x64` ... folder makes the folder above it a program's too, unless
/// that one is broad.
#[test]
fn the_folder_above_bin_is_the_programs() {
    // 1 Portable, 2 bin, 3 data, 4 Downloads, 5 lib, 6 Tool, 7 Bin, 8 x64, 9 res, 10 Deep, 11 inner, 12 own
    let dirs = [("scan", NO_PARENT), ("Portable", 0), ("bin", 1), ("data", 1), ("Downloads", 0), ("lib", 4), ("Tool", 0), ("Bin", 6), ("x64", 7), ("res", 6), ("Deep", 0), ("inner", 10), ("own", 4)];
    let files = [(2, "app.exe", 1, 900, None), (5, "a.dll", 1, 900, None), (8, "t.exe", 1, 900, None), (11, "i.exe", 1, 900, None)];
    let sys = SystemPaths { known: vec![(norm_path(&root().join("Downloads")), "Downloads")], ..Default::default() };
    let v = program_folders(&tree(&dirs, &files), &sys);
    let marked: Vec<usize> = (0..v.len()).filter(|&i| v[i]).collect();
    assert_eq!(marked, vec![1, 2, 3, 5, 6, 7, 8, 9, 11]);
}

/// Archives and setup files inside a program or tool folder in Downloads belong to it.
#[test]
fn installers_in_program_folders_are_left_out() {
    let dirs = [("scan", NO_PARENT), ("Downloads", 0), ("Tool", 1), ("node_modules", 1), ("plain", 1)];
    let files = [
        (1, "other-setup.exe", 5, 900, None), (1, "photos.zip", 4, 900, None), (1, "portable.exe", 1, 900, None),
        (2, "tool.exe", 1, 900, None), (2, "assets.zip", 9, 900, None), (3, "p.tgz", 9, 900, None), (4, "old.zip", 3, 900, None),
    ];
    let t = tree(&dirs, &files);
    let sys = SystemPaths { known: vec![(norm_path(&root().join("Downloads")), "Downloads")], ..Default::default() };
    let inp = Inputs { facts: |_| Some(Some(ago(900))), ..Inputs::new(&Rules { sys, ..Default::default() }, Ok(vec![]), AccessClock::Kept, true, now()) };
    let g = from_tree(&t, &inp, &|_, _| Verdict::Allowed).remove(1);
    assert_eq!(g.items.iter().map(|c| c.path.file_name().unwrap().to_str().unwrap()).collect::<Vec<_>>(), vec!["other-setup.exe", "photos.zip", "old.zip"]);
    assert_eq!(g.note, "Not looked at: files in program folders (2)");
}

/// An empty install folder, or one with only settings left, is no installed app (temporary folder).
#[test]
fn an_app_needs_a_program_on_disk() {
    let d = scratch("present");
    let dir = d.join("App");
    std::fs::create_dir_all(dir.join("sub")).unwrap();
    let asks = Inputs::new(&Rules::default(), Ok(vec![]), AccessClock::Unknown, true, now()).exists;
    assert!(!app_is_at(&dir) && !app_is_at(&d.join("none")) && !asks(&dir), "an empty folder, also as the view asks");
    std::fs::write(dir.join("sub").join("settings.ini"), b"x").unwrap();
    assert!(!app_is_at(&dir));
    std::fs::write(dir.join("sub").join("app.exe"), b"x").unwrap();
    assert!(app_is_at(&dir) && app_is_at(&dir.join("sub").join("app.exe")));
}

/// The last look's inventory has the programs that run now; when they cannot be listed there are
/// no leftovers.
#[test]
fn running_programs_are_read_again() {
    let exe = root().join("tool").join("t.exe").display().to_string();
    let rules = |procs: Programs| {
        let mut r = Rules::default();
        r.inv.process_exes = procs.into_iter().map(|(pid, n, p)| (norm_path(Path::new(&p.unwrap())), pid, n)).collect();
        r
    };
    let inp = inputs_with(Ok(vec![(7, "t".into(), Some(exe.clone()))]), Ok(vec![]), now(), &rules);
    assert!(inp.used.iter().any(|u| u.path == norm_path(Path::new(&exe))) && inp.leftover_apps().is_ok());
    let inp = inputs_with(Err("denied".into()), Ok(vec![]), now(), &rules);
    assert!(inp.leftover_apps().unwrap_err().contains("running programs (denied)"));
}

#[test]
fn the_large_list_says_when_it_stops() {
    let names: Vec<String> = (0..LARGE_LIMIT + 1).map(|i| format!("{i}.img")).collect();
    let files: Vec<_> = names.iter().map(|n| (1u32, n.as_str(), LARGE_MIN, 900u64, None)).collect();
    let dirs = [("scan", NO_PARENT), ("data", 0)];
    let large = |files: &[(u32, &str, u64, u64, Option<u64>)]| build_groups(&tree(&dirs, files), &Rules::default(), Ok(vec![]), AccessClock::Kept, true, now()).remove(2);
    assert_eq!(large(&files).note, format!("Only the biggest {LARGE_LIMIT} are listed"));
    assert_eq!(large(&files[1..]).note, "", "exactly the limit: nothing is missing");
}

/// Every format the review names keeps a folder off the leftovers, by name alone.
#[test]
fn contents_that_keep_a_folder() {
    for d in ["SaveData", "Saved", "saves", "SaveGames", "env", "venv", ".env", "Licences", "Vault", "Backups"] {
        assert!(keep_worthy_dir(d), "{d}");
    }
    for f in [
        "a.sav", "slot3.dat", "product.lic", "lic_2.dat", "MyLicense.txt", "licence", "activation.dat", "a.sqlite", "a.sqlite3", "a.db", "a.mdb", "a.accdb", "a.dbx", "a.pst", "a.ost", "a.mbox", "wallet.json", "keystore.json", "seed.txt",
        "vault.dat", "a.psafe3", "a.kdbx", "a.ovpn", "a.bak", "a.tib", "a.vhd", "a.vhdx", ".env",
    ] {
        assert!(keep_worthy_file(f), "{f}");
    }
    for f in ["client.dll", "public.css", "slot.dll", "app.log", "conf.ini"] {
        assert!(!keep_worthy_file(f), "{f}");
    }
    let keep = |files: &[&str]| {
        let files: Vec<_> = files.iter().map(|n| (2u32, *n, 1u64, 900u64, None)).collect();
        rollups(&tree(&[("scan", NO_PARENT), ("tool", 0), ("deep", 1)], &files)).keep[1]
    };
    assert!(keep(&["a.dll", "slot1.dat"]) && !keep(&["a.dll"]), "file names below the folder count");
    assert!(keep(&["wg0.key2", "tunnel.conf"]) && keep(&["wg0.conf"]) && !keep(&["tunnel.conf"]), "WireGuard");
    let docs = ["1.jpg", "2.cr2", "3.pdf", "4.mp4", "5.txt", "6.csv"];
    assert!(keep(&docs) && !keep(&docs[..KEEP_DOCS as usize]), "a small count is the app's own");
}

/// The registry reader keeps hidden components, nameless entries and entries it cannot open.
#[test]
fn the_registry_reader_keeps_every_entry() {
    let open = |sub: &str| -> Option<ValueOf> {
        let v: &'static [(&str, &str)] = match sub {
            "Hidden" => &[("SystemComponent", "1"), ("DisplayName", "Quiet One"), ("InstallLocation", r"C:\Quiet"), ("Publisher", "Q"), ("DisplayVersion", "1.2")],
            "{0-1}" => &[("UninstallString", r"C:\Nameless\un.exe"), ("DisplayIcon", r"C:\Nameless\a.ico")],
            _ => return None,
        };
        Some(Box::new(move |n: &str| v.iter().find(|(k, _)| *k == n).map(|(_, x)| x.to_string())))
    };
    let e = entries_from("Machine", vec!["Hidden".into(), "{0-1}".into(), "Locked App".into()], &open);
    assert_eq!(e.iter().map(entry_label).collect::<Vec<_>>(), vec!["Quiet One", "", "Locked App"]);
    assert_eq!((e[0].location.as_str(), e[0].publisher.as_str(), e[0].version.as_str(), e[0].scope.as_str()), (r"C:\Quiet", "Q", "1.2", "Machine"));
    assert_eq!((e[1].uninstall.as_str(), e[1].icon.as_str()), (r"C:\Nameless\un.exe", r"C:\Nameless\a.ico"));
}

// ---------------------------------------------------------------- the last look (rule 74)

mod live_tests {
    use super::super::dupes::DupGuard;
    use super::super::live::*;
    use super::*;
    use crate::pro::trash::Room;
    use std::time::Instant;
    use std::fs::{create_dir, remove_dir_all, write, File};

    fn inputs(base: &Path) -> Inputs {
        Inputs {
            sys: SystemPaths { program_data: norm_path(base), ..Default::default() },
            apps: Ok(vec![]),
            used: vec![],
            access: AccessClock::Unknown,
            windows: true,
            now: now(),
            hints: vec![],
            unread: vec![],
            facts: item_facts,
            exists: |_| true,
            measure: walk,
        }
    }

    fn aged(p: &Path, bytes: usize) {
        write(p, vec![1u8; bytes]).unwrap();
        age(p, 900);
    }

    fn age(p: &Path, days: u64) {
        File::options().write(true).open(p).unwrap().set_modified(ago(days)).unwrap();
    }

    /// The check of `p` as a scan of its folder has it.
    fn seen(p: &Path, kind: GroupKind, level: Level) -> ItemCheck {
        let t = crate::pro::walker::scan_blocking(p.parent().unwrap());
        let name = p.file_name().unwrap().to_string_lossy();
        if let Some(i) = (1..t.nodes.len()).find(|&i| t.nodes[i].parent == 0 && t.nodes[i].name == name) {
            let newest = crate::pro::diskspace::filetime_to_system(rollups(&t).newest[i]);
            return ItemCheck { path: p.into(), is_dir: true, size: t.nodes[i].size, files: t.nodes[i].files, newest, kind, level };
        }
        let f = t.files.iter().find(|f| f.dir == 0 && t.file_name(f) == name).unwrap();
        ItemCheck { path: p.into(), is_dir: false, size: f.size, files: 1, newest: f.modified(), kind, level }
    }

    /// A file of any group goes only as the scan saw it.
    #[test]
    fn a_changed_file_stays() {
        let d = scratch("live-file");
        let inp = inputs(&d);
        let p = d.join("a.img");
        aged(&p, 9000);
        let c = seen(&p, GroupKind::LargeUntouched, Level::CheckFirst);
        assert_eq!(check(&c, &inp), Ok(()));
        age(&p, 899);
        assert_eq!(check(&c, &inp), Err(CHANGED.into()), "same size, new time");
        aged(&p, 90_000);
        assert_eq!(check(&c, &inp), Err(CHANGED.into()), "same time, new size");
        std::fs::remove_file(&p).unwrap();
        assert!(check(&c, &inp).is_err(), "gone");
        create_dir(&p).unwrap();
        assert_eq!(check(&c, &inp), Err(CHANGED.into()), "a folder of that name");
    }

    /// A folder is walked again: a new, changed or removed file at any depth keeps it. A leftover
    /// also passes its whole rule again on the inventory of now.
    #[test]
    fn a_changed_folder_stays() {
        let d = scratch("live-dir");
        let old = |_: &Path| Some(Some(ago(900)));
        let inp = Inputs { facts: old, ..inputs(&d) };
        let p = d.join("Gone Tool");
        std::fs::create_dir_all(p.join("deep")).unwrap();
        aged(&p.join("a.dat"), LEFTOVER_MIN as usize + 4096);
        aged(&p.join("deep").join("b.dat"), 5000);
        let c = seen(&p, GroupKind::Leftovers, Level::CheckFirst);
        assert_eq!((check(&c, &inp), c.files), (Ok(()), 2));
        // The inventory of now: an app came, a service points there, a list is unreadable, or the
        // folder is new.
        let app_came = Inputs { apps: Ok(vec![app("Gone Tool", "", "1")]), ..inp.clone() };
        let service = Inputs { used: vec![UsedPath { path: norm_path(&p.join("a.dat")), what: "service or driver S".into(), dir: false }], ..inp.clone() };
        let unread = Inputs { unread: vec!["services".into()], ..inp.clone() };
        let fresh = Inputs { facts: |_| Some(Some(ago(1))), ..inp.clone() };
        for i in [app_came, service, unread, fresh] {
            assert!(check(&c, &i).is_err());
        }
        // A new empty file, a file touched again, a file gone.
        aged(&p.join("deep").join("c.dat"), 0);
        assert_eq!(check(&c, &inp), Err(CHANGED.into()), "file count");
        std::fs::remove_file(p.join("deep").join("c.dat")).unwrap();
        assert_eq!(check(&c, &inp), Ok(()));
        age(&p.join("deep").join("b.dat"), 100);
        assert_eq!(check(&c, &inp), Err(CHANGED.into()), "newest time");
        aged(&p.join("deep").join("b.dat"), 50_000);
        assert_eq!(check(&c, &inp), Err(CHANGED.into()), "total size");
        remove_dir_all(&p).unwrap();
        aged(&p, 5000);
        assert_eq!(check(&c, &inp), Err(CHANGED.into()), "a file of that name");
    }

    /// A Safe setup file is only safe while its app is there.
    #[test]
    fn a_safe_installer_needs_its_app_still() {
        let d = scratch("live-setup");
        let p = d.join("quillby-setup-2.1.exe");
        aged(&p, 5000);
        let c = seen(&p, GroupKind::OldInstallers, Level::SafeToRemove);
        let inp = Inputs { apps: Ok(vec![app("Quillby", "", "2.1")]), facts: |_| Some(Some(ago(900))), ..inputs(&d) };
        assert_eq!(check(&c, &inp), Ok(()));
        assert!(check(&c, &Inputs { exists: |_| false, ..inp.clone() }).is_err(), "uninstalled since the scan");
        assert!(check(&c, &Inputs { apps: Ok(vec![]), ..inp }).is_err());
    }

    /// The whole last look: unknown items stay, a duplicate needs its kept copy, and everything
    /// together must fit into the bin (made-up bins; nothing is moved).
    #[test]
    fn the_keeper_asks_everything() {
        let d = scratch("keeper");
        let files: Vec<PathBuf> = ["a.img", "b.img", "c.img", "kept.img"].iter().map(|n| d.join(n)).collect();
        files.iter().for_each(|p| aged(p, 8192));
        let checks: Vec<ItemCheck> = files[..3].iter().map(|p| seen(p, GroupKind::Duplicates, Level::CheckFirst)).collect();
        let size = checks[0].size;
        let dup = |p: &Path| {
            let (len, modified) = super::super::dupes::stat_now(p).unwrap();
            super::super::dupes::DupFile { path: p.into(), size: len, len, modified, web_mark: false }
        };
        let look = LastLook { checks, guards: vec![DupGuard { item: dup(&files[0]), kept: dup(&files[3]) }] };
        let inp = || inputs(Path::new("x"));
        let endless = |_: &Path| Room::Unlimited;
        let k = Keeper::new(&look, Asks { inputs: &inp, room: &endless, clock: &Instant::now });
        assert!(files[..3].iter().all(|p| k.skip(p).is_none()));
        assert!(k.skip(&files[3]).unwrap().contains("scan again"), "an item without a check stays");
        // Two fit, the third does not; the bin reports the old contents all the time.
        let room = |_: &Path| Room::Limited { drive: "x:".into(), limit: 10 + 2 * size + 1, used: 10 };
        let k = Keeper::new(&look, Asks { inputs: &inp, room: &room, clock: &Instant::now });
        assert_eq!([0, 1].map(|i| k.skip(&files[i])), [None, None]);
        assert!(k.skip(&files[2]).unwrap().contains("would not fit into the"));
        let k = Keeper::new(&look, Asks { inputs: &inp, room: &|_| Room::Unknown("not readable".into()), clock: &Instant::now });
        assert!(k.skip(&files[0]).unwrap().contains("not readable"));
        // The kept copy went.
        std::fs::remove_file(&files[3]).unwrap();
        let k = Keeper::new(&look, Asks { inputs: &inp, room: &endless, clock: &Instant::now });
        assert!(k.skip(&files[0]).unwrap().contains("gone") && k.skip(&files[1]).is_none());
    }

    /// Contents worth keeping and unreadable parts are looked at again, whatever the numbers say.
    #[test]
    fn a_folder_is_judged_again_on_its_contents() {
        let d = scratch("live-again");
        let p = d.join("Gone Tool");
        create_dir(&p).unwrap();
        aged(&p.join("a.dat"), LEFTOVER_MIN as usize + 4096);
        let inp = Inputs { facts: |_| Some(Some(ago(900))), ..inputs(&d) };
        let c = seen(&p, GroupKind::Leftovers, Level::CheckFirst);
        assert_eq!(check(&c, &inp), Ok(()));
        let dark = Inputs { measure: |p| walk(p).map(|w| Walked { denied: true, ..w }), ..inp.clone() };
        assert!(check(&c, &dark).unwrap_err().contains("could not be read"));
        std::fs::rename(p.join("a.dat"), p.join("slot1.dat")).unwrap();
        assert!(check(&c, &inp).unwrap_err().contains("scan again"), "same size, time and count, but a save");
    }

    /// A folder with a hard-linked file: an administrator (MFT) scan counts the file once, a walk
    /// may count it per name. Listed with the walk's numbers, it can go when unchanged.
    #[test]
    fn a_folder_with_hard_links_can_go() {
        let d = scratch("live-links");
        let p = d.join("Gone Tool");
        create_dir(&p).unwrap();
        aged(&p.join("a.dat"), LEFTOVER_MIN as usize + 4096);
        std::fs::hard_link(p.join("a.dat"), p.join("b.dat")).unwrap();
        // The scan's numbers as the MFT reader has them: one file.
        let mut t = crate::pro::walker::scan_blocking(&d).as_ref().clone();
        let i = t.nodes.iter().position(|n| n.name == "Gone Tool").unwrap();
        t.nodes[i].files = 1;
        t.nodes[i].size = 7 << 20;
        let inp = Inputs { facts: |_| Some(Some(ago(900))), ..inputs(&d) };
        let g = from_tree(&t, &inp, &|_, _| Verdict::Allowed).remove(0);
        let checks = checks_for(&g, &p);
        assert_eq!(checks.len(), 1, "{g:?}");
        assert_eq!(check(&checks[0], &inp), Ok(()));
    }

    /// The inventory is read once and again when it is older than half a minute (a made-up clock).
    #[test]
    fn an_old_inventory_is_read_again() {
        let d = scratch("live-clock");
        let p = d.join("a.img");
        aged(&p, 5000);
        let look = LastLook { checks: vec![seen(&p, GroupKind::LargeUntouched, Level::CheckFirst)], guards: vec![] };
        let (reads, late) = (std::cell::Cell::new(0), std::cell::Cell::new(0));
        let start = Instant::now();
        let inp = || {
            reads.set(reads.get() + 1);
            inputs(Path::new("x"))
        };
        let clock = || start + Duration::from_secs(late.get());
        let k = Keeper::new(&look, Asks { inputs: &inp, room: &|_| Room::Unlimited, clock: &clock });
        let got: Vec<i32> = [0, 29, 31, 40, 62]
            .map(|s| {
                late.set(s);
                assert_eq!(k.skip(&p), None);
                reads.get()
            })
            .to_vec();
        assert_eq!(got, vec![1, 1, 2, 2, 3]);
    }
}
