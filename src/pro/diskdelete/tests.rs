use crate::testenv::TempDir;
use super::*;
use crate::pro::recent::Origin;

fn sys() -> SystemPaths {
    SystemPaths {
        system_root: r"d:\windows".into(),
        program_files: vec![r"d:\program files".into(), r"d:\program files (x86)".into()],
        program_data: r"d:\programdata".into(),
        users_root: r"d:\users".into(),
        profiles: vec![r"d:\users\me".into(), r"d:\users\public".into()],
        appdata: vec![r"d:\users\me\appdata".into(), r"d:\users\public\appdata".into()],
        known: vec![
            (r"d:\users\me\documents".into(), "Documents"),
            (r"d:\users\me\pictures".into(), "Pictures"),
            (r"d:\users\me\desktop".into(), "Desktop"),
            (r"d:\users\me\downloads".into(), "Downloads"),
            (r"d:\users\me\music".into(), "Music"),
            (r"d:\users\me\videos".into(), "Videos"),
            (r"d:\users\me\saved games".into(), "Saved Games"),
        ],
        onedrive: vec![r"d:\onedrive".into()],
        temp: r"d:\users\me\appdata\local\temp".into(),
        local_appdata: r"d:\users\me\appdata\local".into(),
        ..Default::default()
    }
}

fn rules() -> Rules {
    Rules { sys: sys(), inv: Inventory::default() }
}

fn file(p: &str, r: &Rules) -> Verdict {
    classify_win(p, ItemMeta::default(), r)
}

fn dir(p: &str, r: &Rules) -> Verdict {
    classify_win(p, ItemMeta { is_dir: true, ..Default::default() }, r)
}

fn is_blocked(v: &Verdict) -> bool {
    matches!(v, Verdict::Blocked(_))
}

fn reasons(v: &Verdict) -> Vec<String> {
    match v {
        Verdict::Warn(r) => r.clone(),
        other => panic!("expected Warn, got {other:?}"),
    }
}

#[test]
fn norm_paths() {
    assert_eq!(norm_path_win(r"\\?\C:\A\B\"), r"c:\a\b");
    assert_eq!(norm_path_win("C:/x/"), r"c:\x");
    assert_eq!(norm_path_win(r"C:\"), r"c:\");
    assert_eq!(norm_path_win("C:"), r"c:\");
    assert_eq!(norm_path_win(r"\\?\UNC\srv\share\f"), r"\\srv\share\f");
    assert!(is_drive_root(r"c:\") && is_drive_root(r"\\srv\share") && !is_drive_root(r"c:\x") && !is_drive_root(r"\\srv\share\f"));
    assert!(!under(r"c:\a\bc", r"c:\a\b"));
    assert!(under(r"c:\a\b", r"c:\a\b") && under(r"c:\a\b\c", r"c:\a\b") && under(r"c:\a", r"c:\"));
}

#[test]
fn classify_blocked() {
    let r = rules();
    for p in [
        r"D:\",
        r"D:\Windows\System32\kernel32.dll",
        r"D:\Windows",
        r"D:\Program Files",
        r"D:\Program Files (x86)",
        r"D:\ProgramData",
        r"D:\Program Files\WindowsApps\x",
        r"D:\Program Files\WindowsApps",
        r"D:\Users",
        r"D:\Users\me",
        r"D:\Users\Public",
        r"D:\Users\me\AppData",
        r"D:\Users\me\AppData\Local",
        r"D:\Users\me\NTUSER.DAT",
        r"D:\Users\me\ntuser.dat.LOG1",
        r"D:\Users\me\AppData\Local\Microsoft\Windows\UsrClass.dat",
        r"D:\Users\me\AppData\Roaming\Microsoft\Credentials\abc",
        r"D:\Users\me\AppData\Local\Microsoft\Credentials",
        r"D:\Users\me\AppData\Roaming\Microsoft\Protect\S-1-5-21",
        r"D:\Users\me\AppData\Local\Microsoft\Protect\S-1-5-21",
        r"D:\System Volume Information",
        r"D:\System Volume Information\x",
        r"D:\$Recycle.Bin\S-1-5",
        r"D:\Recovery",
        r"D:\pagefile.sys",
        r"D:\hiberfil.sys",
        r"D:\swapfile.sys",
        r"\\?\D:\WINDOWS\System32\",
    ] {
        assert!(is_blocked(&file(p, &r)), "{p} should be blocked");
        assert!(is_blocked(&dir(p, &r)), "{p} (dir) should be blocked");
    }
    // Not blocked: look-alikes.
    for p in [r"D:\Windows2\x", r"D:\Program Files\App\x", r"D:\Users\me\Downloads\ntuser.txt", r"D:\data\Recovery", r"D:\data\pagefile.sys", r"D:\Users\me\AppData\Local\Temp\x"] {
        assert!(!is_blocked(&file(p, &r)), "{p} should not be blocked");
    }
    // Another drive layout: Windows on C:, profile elsewhere.
    let mut r2 = rules();
    r2.sys.system_root = r"c:\windows".into();
    assert!(is_blocked(&file(r"C:\Windows\System32", &r2)));
    assert!(!is_blocked(&file(r"D:\Windows\System32", &r2)));
}

#[test]
fn classify_system_root_exceptions() {
    let r = rules();
    for p in [r"D:\Windows\Temp\x.tmp", r"D:\Windows\Logs\CBS\a.log", r"D:\Windows\Prefetch\a.pf", r"D:\Windows\Minidump\1.dmp", r"D:\Windows\MEMORY.DMP"] {
        assert_eq!(file(p, &r), Verdict::Allowed, "{p}");
    }
    let v = file(r"D:\Windows\SoftwareDistribution\Download\abc", &r);
    let rs = reasons(&v);
    assert_eq!(rs.len(), 1);
    assert!(rs[0].contains("Windows Update"));
    assert!(is_blocked(&file(r"D:\Windows\SoftwareDistribution\DataStore", &r)));
    assert!(is_blocked(&file(r"D:\Windows\Tempx", &r)));
}

#[test]
fn cleanup_locations_never_blocked() {
    let r = rules();
    for p in [
        r"D:\Users\me\AppData\Local\Temp\foo",
        r"D:\Windows\Temp\foo",
        r"D:\Users\me\AppData\Local\Google\Chrome\User Data\Default\Cache\data_0",
        r"D:\Users\me\AppData\Local\Microsoft\Edge\User Data\Default\Code Cache",
        r"D:\Users\me\AppData\Local\Mozilla\Firefox\Profiles\x.default\cache2",
        r"D:\ProgramData\Microsoft\Windows\WER\ReportArchive\r1",
        r"D:\ProgramData\Microsoft\Windows\WER\ReportQueue\r1",
        r"D:\Users\me\AppData\Local\Microsoft\Windows\WER\ReportArchive",
        r"D:\Users\me\AppData\Local\CrashDumps\a.dmp",
        r"D:\Windows\Minidump\a.dmp",
        r"D:\Windows\MEMORY.DMP",
        r"D:\Users\me\AppData\Local\Microsoft\Windows\Explorer\thumbcache_32.db",
        r"D:\Windows\SoftwareDistribution\Download\x",
        r"D:\Windows\ServiceProfiles\NetworkService\AppData\Local\Microsoft\Windows\DeliveryOptimization\Cache\x",
        r"D:\Users\me\Downloads\old.zip",
        r"D:\Users\me\src\proj\node_modules",
        r"D:\Users\me\src\proj\target",
        r"D:\Users\me\.gradle\caches",
        r"D:\Users\me\AppData\Local\npm-cache",
        r"D:\Users\me\AppData\Local\pip\cache",
        r"D:\Users\me\AppData\Local\Yarn\Cache",
    ] {
        assert!(!is_blocked(&dir(p, &r)), "{p}");
    }
}

#[test]
fn classify_warn_inventory() {
    let mut r = rules();
    r.inv.app_dirs = vec![(r"d:\apps\foo".into(), "Foo".into())];
    r.inv.service_images = vec![(r"d:\svc\s.exe".into(), "Svc".into())];
    r.inv.startup_targets = vec![(r"d:\start\a.exe".into(), "Starter".into())];
    r.inv.process_exes = vec![(r"d:\run\r.exe".into(), 42, "r.exe".into())];
    assert!(reasons(&dir(r"D:\apps\foo\bin", &r))[0].contains("install folder of Foo"));
    assert!(reasons(&dir(r"D:\apps\foo", &r))[0].contains("Foo"));
    assert!(reasons(&dir(r"D:\apps", &r))[0].contains("contains the install folder of Foo"));
    assert!(reasons(&dir(r"D:\svc", &r))[0].contains("Svc"));
    assert!(reasons(&file(r"D:\svc\s.exe", &r))[0].contains("Svc"));
    assert!(reasons(&file(r"D:\start\a.exe", &r))[0].contains("Starter"));
    assert!(reasons(&dir(r"D:\run", &r))[0].contains("running process"));
    assert!(reasons(&file(r"D:\run\r.exe", &r))[0].contains("PID 42"));
    assert_eq!(file(r"D:\run\other.txt", &r), Verdict::Allowed);
    assert_eq!(file(r"D:\other\x.txt", &r), Verdict::Allowed);
    // Two matches, two reasons.
    r.inv.startup_targets.push((r"d:\apps\foo\bin\x.exe".into(), "X".into()));
    assert_eq!(reasons(&file(r"D:\apps\foo\bin\x.exe", &r)).len(), 2);
    // Broad install locations are ignored.
    r.inv.app_dirs.push((r"d:\".into(), "Weird".into()));
    r.inv.app_dirs.push((r"d:\program files".into(), "Weird2".into()));
    assert_eq!(file(r"D:\other\x.txt", &r), Verdict::Allowed);
}

#[test]
fn classify_warn_free() {
    let r = rules();
    let warn = |p: &str, d: bool| {
        let v = classify_win(p, ItemMeta { is_dir: d, ..Default::default() }, &r);
        assert!(matches!(v, Verdict::Warn(_)), "{p}: {v:?}");
        let up = classify_win(&p.to_uppercase(), ItemMeta { is_dir: d, ..Default::default() }, &r);
        assert_eq!(v, up, "case: {p}");
    };
    for p in [
        r"D:\vm\disk.vhdx",
        r"D:\vm\disk.vmdk",
        r"D:\vm\disk.vdi",
        r"D:\Users\me\vault.kdbx",
        r"D:\Users\me\mail.pst",
        r"D:\Users\me\.ssh\id_rsa",
        r"D:\Users\me\.aws\credentials",
        r"D:\Users\me\saved games\x",
        r"D:\Users\me\Documents\My Games\x",
    ] {
        warn(p, false);
    }
    for p in [
        r"D:\src\proj\.git\objects",
        r"D:\Users\me\.kube",
        r"D:\Users\me\.gnupg",
        r"D:\Users\me\Documents",
        r"D:\Users\me\Pictures",
        r"D:\Users\me\Desktop",
        r"D:\Users\me\Downloads",
        r"D:\Users\me\Music",
        r"D:\Users\me\Videos",
        r"D:\OneDrive",
        r"D:\Windows.old\x",
        r"D:\ProgramData\Package Cache\{guid}",
        r"D:\Users\me\AppData\Local\Google\Chrome\User Data\Default",
        r"D:\Users\me\AppData\Local\Google\Chrome\User Data\Profile 1",
        r"D:\Users\me\AppData\Local\Google\Chrome\User Data",
        r"D:\Users\me\AppData\Local\Microsoft\Edge\User Data\Default",
        r"D:\Users\me\AppData\Local\Microsoft\Edge\User Data\Profile 2",
        r"D:\Users\me\AppData\Roaming\Mozilla\Firefox\Profiles\abcd.default-release",
        r"D:\Users\me\AppData\Roaming\Thunderbird\Profiles\abcd.default",
    ] {
        warn(p, true);
    }
    assert_eq!(file(r"D:\Users\me\Documents\report.docx", &r), Verdict::Allowed);
    assert_eq!(dir(r"D:\Users\me\Documents\Projects", &r), Verdict::Allowed);
    assert_eq!(dir(r"D:\Users\me\AppData\Local\Google\Chrome\User Data\Default\Cache", &r), Verdict::Allowed);
}

#[test]
fn log_line_format() {
    let p = Path::new(r"D:\x\y.txt");
    assert_eq!(log_line("2025-01-02 03:04:05", Mode::Permanent, 12, &Ok(()), p), "2025-01-02 03:04:05\tpermanent\t12\tok\tD:\\x\\y.txt");
    assert_eq!(log_line("t", Mode::Recycle, 0, &Err("access denied".into()), p), "t\trecycle\t0\tfailed: access denied\tD:\\x\\y.txt");
}

#[test]
fn relaunch_args_quote_the_root() {
    assert_eq!(relaunch_args(Path::new(r"C:\Program Files")), r#"--replacing --page=disk-space --disk-root="C:\Program Files""#);
    // A trailing backslash would escape the closing quote: it is doubled.
    assert_eq!(relaunch_args(Path::new(r"C:\")), r#"--replacing --page=disk-space --disk-root="C:\\""#);
    assert_eq!(relaunch_args(Path::new(r"\\srv\share\")), r#"--replacing --page=disk-space --disk-root="\\srv\share\\""#);
}

fn target(p: &Path, size: u64, is_dir: bool) -> Target {
    Target { path: p.to_path_buf(), size, is_dir, node: None, file: None }
}

#[test]
fn permanent_delete_in_temp() {
    let base = TempDir::new("del");
    let (victim, keep) = (base.join("victim"), base.join("keep"));
    std::fs::create_dir_all(victim.join("sub")).unwrap();
    std::fs::create_dir_all(&keep).unwrap();
    std::fs::write(victim.join("sub").join("a.bin"), [1u8; 100]).unwrap();
    std::fs::write(keep.join("precious.txt"), b"x").unwrap();
    let lone = base.join("lone.txt");
    std::fs::write(&lone, [0u8; 7]).unwrap();
    // A directory link inside the victim pointing at `keep`: it must go, the target must stay.
    #[cfg(windows)]
    let linked = crate::pro::winutil::make_junction(&victim.join("link"), &keep);
    #[cfg(unix)]
    let linked = std::os::unix::fs::symlink(&keep, victim.join("link")).is_ok();
    #[cfg(windows)]
    assert!(linked, "junctions need no privilege");
    let log = base.join("deletions.log");
    let missing = base.join("missing");
    let rep = run_with_log(vec![target(&victim, 100, true), target(&lone, 7, false), target(&missing, 5, false)], Mode::Permanent, Some((&log, &Job::now(Origin::Hand))), None, &|_| None, false);
    assert_eq!(rep.deleted.len(), 2);
    assert_eq!(rep.freed, 107);
    assert_eq!(rep.skipped.len(), 1);
    assert_eq!(rep.skipped[0].1, "no longer exists");
    assert!(!victim.exists() && !lone.exists());
    assert!(keep.join("precious.txt").exists(), "link target must survive (linked: {linked})");
    let text = std::fs::read_to_string(&log).unwrap();
    assert_eq!(text.lines().count(), 3);
    assert!(text.lines().any(|l| l.contains("\tpermanent by-hand ") && l.contains("\t100\tok\t")) && text.contains("failed: no longer exists"));
    // A link on its own is removed without touching its target.
    if linked {
        std::fs::create_dir_all(base.join("x")).unwrap();
        #[cfg(windows)]
        assert!(crate::pro::winutil::make_junction(&base.join("x").join("l2"), &keep));
        #[cfg(unix)]
        std::os::unix::fs::symlink(&keep, base.join("x").join("l2")).unwrap();
        delete_permanent(&base.join("x").join("l2")).unwrap();
        assert!(keep.join("precious.txt").exists() && std::fs::symlink_metadata(base.join("x").join("l2")).is_err());
    }
}

#[cfg(windows)]
#[test]
fn refuse_reason_is_pure() {
    for p in [r"C:\", r"\\srv\share", r"\\?\D:\", "D:", r"d:/", r"\\localhost\c$\"] {
        assert!(refuse_reason(Path::new(p)).is_some(), "{p}");
    }
    for p in [r"C:\x", r"\\srv\share\f",r"D:\Windows \.."] {
        assert_eq!(refuse_reason(Path::new(p)).is_some(), p.ends_with(".."), "{p}");
    }
}

#[cfg(unix)]
#[test]
fn refuse_reason_is_pure() {
    for p in ["/", "//", "/.", "relative/x", "x", "/tmp/..", "/tmp/../etc", ""] {
        assert!(refuse_reason(Path::new(p)).is_some(), "{p:?}");
    }
    for p in ["/tmp/x", "/home/me/a b", "/x/./y"] {
        assert!(refuse_reason(Path::new(p)).is_none(), "{p}");
    }
}

#[test]
fn run_rechecks_rules_before_deleting() {
    // Only paths inside this test's own temp dir are ever handed to the worker.
    let base = TempDir::new("del-block");
    let (guarded, plain) = (base.join("guarded"), base.join("plain"));
    std::fs::create_dir_all(&guarded).unwrap();
    std::fs::write(&plain, b"x").unwrap();
    #[cfg(windows)]
    let r = {
        let mut r = Rules::default();
        r.sys.system_root = norm_path_long(&guarded);
        r
    };
    // Off Windows the real rules (temp folders) plus a pretend mount point.
    #[cfg(not(windows))]
    let r = {
        let mut r = Rules { sys: system_paths(), inv: Inventory::default() };
        r.sys.unix.mounts.push(norm_path(&std::fs::canonicalize(&guarded).unwrap()));
        r
    };
    let rep = run_with_log(vec![target(&guarded, 1, true), target(&plain, 1, false)], Mode::Permanent, None, Some(&r), &|_| None, false);
    assert_eq!(rep.deleted.len(), 1);
    assert_eq!(rep.skipped.len(), 1);
    assert!(rep.skipped[0].1.starts_with("blocked"), "{:?}", rep.skipped);
    assert!(guarded.exists() && !plain.exists());
}

/// S4: an item that was a file at scan time and is a folder now (or the other way round) is
/// judged as it is now, and left alone: the old row would skip every folder rule.
#[cfg(unix)]
#[test]
fn run_refuses_an_item_whose_type_changed_since_the_scan() {
    let base = TempDir::new("del-kind");
    std::fs::create_dir_all(base.join("stuff").join("inner")).unwrap();
    std::fs::write(base.join("stuff").join("inner").join("x"), b"x").unwrap();
    std::fs::write(base.join("file"), b"f").unwrap();
    let rep = run_with_log(vec![target(&base.join("stuff"), 1, false), target(&base.join("file"), 1, true)], Mode::Permanent, None, None, &|_| None, false);
    assert!(rep.deleted.is_empty(), "{:?}", rep.deleted);
    assert_eq!(rep.skipped.len(), 2);
    assert!(rep.skipped.iter().all(|(_, why)| why.contains("changed since the scan")), "{:?}", rep.skipped);
    assert!(base.join("stuff").join("inner").join("x").exists() && base.join("file").exists());
}

#[test]
fn classify_normalises_tricks() {
    let r = rules();
    assert_eq!(norm_path_win(r"C:\Windows "), r"c:\windows");
    assert_eq!(norm_path_win(r"C:\Windows.\System32 ."), r"c:\windows\system32");
    assert_eq!(norm_path_win(r"D:\Users\..\Windows\.\System32"), r"d:\windows\system32");
    assert_eq!(norm_path_win(r"D:\..\..\x"), r"d:\x");
    assert_eq!(norm_path_win(r"\\localhost\C$\Windows"), r"c:\windows");
    assert_eq!(norm_path_win(r"\\127.0.0.1\c$"), r"c:\");
    assert_eq!(norm_path_win(r"\\srv\share\..\..\x"), r"\\srv\share\x");
    for p in [r"D:\Windows ", r"D:\Windows .\x", r"D:\Users\..\Windows\System32", r"D:\Users\me\..\..\Windows\x", r"d:\Users\me.\AppData ", r"\\localhost\D$\Windows\System32"] {
        assert!(is_blocked(&file(p, &r)), "{p}");
        assert!(is_blocked(&dir(p, &r)), "{p} (dir)");
    }
    assert!(is_blocked(&dir(r"D:\Users\..", &r)), "drive root");
}

#[test]
fn classify_blocks_parents_of_protected_dirs() {
    let mut r = rules();
    r.sys.profiles = vec![r"d:\profiles\me".into()];
    r.sys.appdata = vec![r"d:\profiles\me\appdata".into()];
    r.sys.known = vec![(r"d:\profiles\me\documents".into(), "Documents")];
    r.sys.users_root = r"d:\home\users".into();
    assert!(is_blocked(&dir(r"D:\Profiles", &r)));
    assert!(is_blocked(&dir(r"D:\Home", &r)));
    assert!(is_blocked(&dir(r"D:\", &r)));
    assert!(!is_blocked(&dir(r"D:\Other", &r)));
    // Only folders can contain something.
    assert!(!is_blocked(&file(r"D:\Profiles", &r)));
    // The folder holding DPAPI / credentials.
    let r = rules();
    assert!(is_blocked(&dir(r"D:\Users\me\AppData\Roaming\Microsoft", &r)));
    assert!(is_blocked(&dir(r"D:\Users\me\AppData\Local\Microsoft", &r)));
    assert!(!is_blocked(&dir(r"D:\Users\me\AppData\Local\Microsoft\Edge", &r)));
    // A folder containing a redirected known folder warns.
    let mut r = rules();
    r.sys.known = vec![(r"e:\data\docs".into(), "Documents")];
    r.sys.onedrive = vec![r"e:\data\onedrive".into()];
    let w = reasons(&dir(r"E:\data", &r));
    assert!(w.iter().any(|x| x.contains("Documents")) && w.iter().any(|x| x.contains("OneDrive")), "{w:?}");
    assert_eq!(dir(r"E:\other", &r), Verdict::Allowed);
}

#[test]
fn temp_folders_themselves_are_blocked() {
    let r = rules();
    for p in [r"D:\Windows\Temp", r"D:\Windows\Logs", r"D:\Windows\Prefetch", r"D:\Windows\Minidump", r"D:\Windows\SoftwareDistribution\Download", r"D:\Users\me\AppData\Local\Temp"] {
        assert!(is_blocked(&dir(p, &r)), "{p}");
        assert!(!is_blocked(&file(&format!(r"{p}\x.tmp"), &r)) || p.contains("Download"), "{p}");
    }
    assert_eq!(dir(r"D:\Windows\Temp\sub", &r), Verdict::Allowed);
    assert_eq!(dir(r"D:\Users\me\AppData\Local\Temp\sub", &r), Verdict::Allowed);
}

#[cfg(windows)]
#[test]
fn classify_resolved_follows_links_in_the_parent_chain() {
    let base = TempDir::new("del-link");
    let fake_win = base.join("fakewin");
    std::fs::create_dir_all(fake_win.join("system32")).unwrap();
    std::fs::create_dir_all(base.join("plain")).unwrap();
    let link = base.join("plain").join("alias");
    assert!(crate::pro::winutil::make_junction(&link, &fake_win), "junctions need no privilege");
    let mut r = Rules::default();
    r.sys.system_root = norm_path(&std::fs::canonicalize(&fake_win).unwrap());
    let via_link = link.join("system32");
    let meta = ItemMeta { is_dir: true, ..Default::default() };
    assert_eq!(classify(&via_link, meta, &r), Verdict::Allowed, "lexically harmless");
    assert!(is_blocked(&classify_resolved(&via_link, meta, &r)));
    assert_eq!(classify_resolved(&base.join("plain"), meta, &r), Verdict::Allowed);
    let _ = std::fs::remove_dir(&link);
}

#[cfg(windows)]
#[test]
fn assess_marks_blocked_and_allowed() {
    let r = rules();
    let a = assess(vec![target(Path::new(r"D:\Windows\System32"), 1, true), target(Path::new(r"D:\nonexistent-tmop\x.txt"), 1, false)], &r);
    assert!(is_blocked(&a[0].verdict));
    assert_eq!(a[1].verdict, Verdict::Allowed);
}

#[cfg(windows)]
#[test]
#[ignore = "moves a temp file to the real Recycle Bin"]
fn recycle_delete_in_temp() {
    let tmp = TempDir::new("recycle");
    let f = tmp.join("file.txt");
    std::fs::write(&f, b"x").unwrap();
    let rep = run_with_log(vec![target(&f, 1, false)], Mode::Recycle, None, None, &|_| None, false);
    assert_eq!(rep.deleted.len(), 1, "{:?}", rep.skipped);
    assert!(!f.exists());
}

#[cfg(windows)]
#[test]
fn system_paths_resolve() {
    let s = system_paths();
    assert!(!s.system_root.is_empty() && !s.program_data.is_empty() && !s.users_root.is_empty());
    assert!(!s.profiles.is_empty() && s.known.len() >= 6, "{s:?}");
    let me = norm_path(Path::new(&std::env::var_os("USERPROFILE").unwrap()));
    assert!(s.profiles.contains(&me));
    assert!(is_blocked(&dir(&me, &Rules { sys: s, inv: Inventory::default() })));
}

#[cfg(windows)]
#[test]
fn has_recycle_bin_for_system_drive() {
    let d = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into());
    assert!(has_recycle_bin(Path::new(&format!(r"{d}\"))));
    assert!(!has_recycle_bin(Path::new(r"\\server\share\x")));
}

#[test]
fn verbatim_form_of_paths() {
    assert_eq!(verbatim(Path::new(r"C:\a\b. ")), PathBuf::from(r"\\?\C:\a\b. "));
    assert_eq!(verbatim(Path::new("c:/a/b")), PathBuf::from(r"\\?\c:\a\b"));
    assert_eq!(verbatim(Path::new(r"\\srv\share\f")), PathBuf::from(r"\\?\UNC\srv\share\f"));
    for same in [r"\\?\C:\x", r"\\?\UNC\s\h\x", r"\\.\PhysicalDrive0", r"rel\x", r"C:x"] {
        assert_eq!(verbatim(Path::new(same)), PathBuf::from(same), "{same}");
    }
}

#[cfg(windows)]
#[test]
fn permanent_delete_never_hits_a_trailing_dot_sibling() {
    let base = TempDir::new("del-dot");
    let sibling = base.join("report");
    std::fs::write(&sibling, b"keep").unwrap();
    // Win32 would fold `report.` to `report`; the verbatim form is looked up as written.
    let dotted = PathBuf::from(format!("{}.", sibling.display()));
    assert!(delete_permanent(&dotted).is_err());
    assert!(sibling.exists());
}

// Win32 folding: elsewhere `b.` is its own name, and `C:\a. \c` is one component.
#[cfg(windows)]
#[test]
fn trailing_dot_or_space_names_are_detected() {
    for p in [r"C:\a\b.", r"C:\a\b ", r"C:\a. \c", r"\srv\share\x."] {
        assert!(folds_to_sibling(Path::new(p)), "{p}");
    }
    for p in [r"C:\a\b", r"C:\a\.git", r"C:\a\b.txt", r"C:\a\..\b", r"C:\"] {
        assert!(!folds_to_sibling(Path::new(p)), "{p}");
    }
}

// Targets without a classifier (neither Windows, Linux nor macOS) never delete.
#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
#[test]
fn run_deletes_nothing_while_delete_is_off() {
    assert!(!crate::platform::Caps::get().delete_safe);
    let tmp = TempDir::new("del-off");
    let f = tmp.join("file.txt");
    std::fs::write(&f, b"x").unwrap();
    let rep = run(vec![target(&f, 1, false)], Mode::Permanent, None);
    assert!(f.exists());
    assert!(rep.deleted.is_empty());
    assert_eq!(rep.skipped.len(), 1);
}

/// The Candidates view's check: what does not fit into the bin next to its contents and the items
/// before it, or whose bin cannot tell, is blocked; no reason advises a permanent delete.
#[test]
fn items_that_do_not_fit_into_the_bin_are_blocked() {
    use crate::pro::trash::Room;
    let item = |p: &str, size: u64, v: Verdict| Assessed { target: target(Path::new(p), size, false), verdict: v };
    let mut v = vec![item("a", 40, Verdict::Allowed), item("gone", 900, Verdict::Blocked("x".into())), item("b", 40, Verdict::Warn(vec![])), item("c", 10, Verdict::Allowed), item("other", 40, Verdict::Allowed), item("dark", 1, Verdict::Allowed)];
    let room = |p: &Path| match p.to_str() {
        Some("other") => Room::Limited { drive: "y:".into(), limit: 100, used: 0 },
        Some("dark") => Room::Unknown("the contents could not be read".into()),
        _ => Room::Limited { drive: "x:".into(), limit: 100, used: 30 },
    };
    assert_eq!(block_over_limit(&mut v, &room), 2);
    let why = |a: &Assessed| match &a.verdict {
        Verdict::Blocked(w) => w.clone(),
        _ => String::new(),
    };
    assert_eq!(why(&v[0]), "");
    assert!(why(&v[2]).contains("would not fit into the") && why(&v[2]).contains("nothing was removed"));
    assert_eq!((why(&v[3]), why(&v[4])), (String::new(), String::new()), "a smaller item and another drive still fit");
    assert!(why(&v[5]).contains("could not be read") && v.iter().all(|a| !why(a).contains("permanent")));
}

/// The log of a Candidates removal never advises a permanent delete either (everything is
/// skipped here: nothing is moved).
#[test]
fn a_bin_only_log_has_no_permanent_advice() {
    let d = crate::testenv::TempDir::new("binlog");
    let log = d.join("deletions.log");
    let skip = |_: &Target| Some("too large for the Recycle Bin; use permanent delete".to_string());
    let rep = run_with_log(vec![target(&d.join("a"), 1, false)], Mode::Recycle, Some((&log, &Job::now(Origin::Hand))), None, &skip, true);
    let text = std::fs::read_to_string(&log).unwrap();
    assert!(text.contains("too large") && !text.contains("permanent"), "{text}");
    assert_eq!(rep.skipped[0].1, "too large for the Recycle Bin");
}

/// Windows too: a folder where the scan had a file, and the other way round, stays.
#[cfg(windows)]
#[test]
fn an_item_of_another_kind_stays() {
    let d = crate::testenv::TempDir::new("kind");
    std::fs::create_dir_all(d.join("dir")).unwrap();
    std::fs::write(d.join("file"), b"x").unwrap();
    let rep = run_with_log(vec![target(&d.join("dir"), 1, false), target(&d.join("file"), 1, true)], Mode::Permanent, None, None, &|_| None, false);
    assert!(rep.deleted.is_empty() && d.join("dir").exists() && d.join("file").exists());
    assert!(rep.skipped.iter().all(|(_, w)| w.contains("changed since the scan")), "{:?}", rep.skipped);
}

/// Clean up lists a link to a folder as a file: the link goes, its target stays.
#[test]
fn a_link_to_a_folder_goes_and_its_target_stays() {
    let d = crate::testenv::TempDir::new("linkdel");
    let real = d.join("real");
    std::fs::create_dir_all(&real).unwrap();
    std::fs::write(real.join("f"), b"x").unwrap();
    let link = d.join("link");
    #[cfg(windows)]
    assert!(crate::pro::winutil::make_junction(&link, &real));
    #[cfg(unix)]
    std::os::unix::fs::symlink(&real, &link).unwrap();
    let rep = run_with_log(vec![target(&link, 0, false)], Mode::Permanent, None, None, &|_| None, false);
    assert_eq!(rep.deleted.len(), 1, "{:?}", rep.skipped);
    assert!(std::fs::symlink_metadata(&link).is_err() && real.join("f").exists());
}

/// One service whose configuration nobody can read makes the list unread; one the registry still
/// describes, or one that just has no path, does not.
#[test]
fn a_service_without_a_configuration_is_unread() {
    use crate::pro::drivers::Service;
    let exe = if cfg!(windows) { r"C:\Agent\a.exe" } else { "/agent/a" };
    let svc = |name: &str, unread: bool, path: &str| Service { name: name.into(), unread, path: path.into(), ..Default::default() };
    let registry = |n: &str| (n == "known").then(|| exe.to_string());
    let mut inv = Inventory::default();
    inv.add_services(vec![svc("known", true, ""), svc("plain", false, exe), svc("none", false, "")], &registry);
    assert_eq!((inv.service_images.len(), inv.unread.len()), (2, 0));
    inv.add_services(vec![svc("dark", true, ""), svc("dark2", true, "")], &registry);
    assert_eq!(inv.unread, vec!["the configuration of 2 services or drivers"]);
}

/// A list that could not be read is noted by name.
#[test]
fn an_unread_list_is_noted() {
    let mut inv = Inventory::default();
    assert_eq!(inv.take("services", Ok(vec![1])), vec![1]);
    assert!(inv.unread.is_empty());
    assert!(inv.take::<u8>("drivers", Err("access denied".into())).is_empty());
    assert_eq!(inv.unread, vec!["drivers (access denied)"]);
}

/// The question right before each item keeps the item and gives the reason.
#[test]
fn run_asks_right_before_each_item() {
    let d = crate::testenv::TempDir::new("runcheck");
    let (a, b) = (d.join("a"), d.join("b"));
    std::fs::write(&a, b"x").unwrap();
    std::fs::write(&b, b"x").unwrap();
    let skip = |t: &Target| (t.path == a).then(|| "kept copy is gone".to_string());
    let rep = run_with_log(vec![target(&a, 1, false), target(&b, 1, false)], Mode::Permanent, None, None, &skip, false);
    assert!(a.exists() && !b.exists());
    assert_eq!((rep.deleted.len(), rep.skipped[0].1.as_str()), (1, "kept copy is gone"));
}

// ---------------------------------------------------------------- the system's folders, not the environment's

fn answers() -> UserAnswers {
    let s = |p: &str| Some(p.to_string());
    UserAnswers {
        profile: s(r"d:\users\me"),
        local: s(r"d:\users\me\appdata\local"),
        roaming: s(r"d:\users\me\appdata\roaming"),
        low: s(r"d:\users\me\appdata\locallow"),
        env_profile: s(r"d:\users\me"),
        env_local: s(r"d:\users\me\appdata\local"),
        env_roaming: s(r"d:\users\me\appdata\roaming"),
        env_temp: s(r"d:\users\me\appdata\local\temp"),
    }
}

fn decided(a: UserAnswers) -> (SystemPaths, bool) {
    let mut sp = SystemPaths::default();
    let moved = decide_user(&mut sp, a);
    (sp, moved)
}

fn three(sp: &SystemPaths) -> [&str; 3] {
    [&sp.local_appdata, &sp.roaming, &sp.local_low]
}

const REAL: [&str; 3] = [r"d:\users\me\appdata\local", r"d:\users\me\appdata\roaming", r"d:\users\me\appdata\locallow"];

/// The system's answer wins, the environment is the fallback, and what differs is only protected.
#[test]
fn app_data_folders_come_from_the_system() {
    let (sp, moved) = decided(answers());
    assert_eq!((three(&sp), sp.other_appdata.len(), moved), (REAL, 0, false), "both agree");
    // A TMOP started with a LOCALAPPDATA (and APPDATA) of its own.
    let (sp, moved) = decided(UserAnswers { env_local: Some(r"e:\scratch\local".into()), env_roaming: Some(r"e:\scratch\roam".into()), ..answers() });
    assert_eq!((three(&sp), moved), (REAL, false));
    assert_eq!(sp.other_appdata, vec![r"e:\scratch\local", r"e:\scratch\roam"]);
    // No answer from the system: the environment, and no guess for LocalLow here.
    let (sp, _) = decided(UserAnswers { profile: None, local: None, roaming: None, low: None, ..answers() });
    assert_eq!((three(&sp), sp.other_appdata.len()), ([REAL[0], REAL[1], ""], 0));
    let (sp, _) = decided(UserAnswers::default());
    assert_eq!((three(&sp), sp.appdata_dirs().count()), (["", "", ""], 0), "nothing known stays nothing");
}

/// Windows expands Local and Roaming with this process's `USERPROFILE`: with a wrong one its
/// answers are wrong too, and the real profile's own folders are taken.
#[test]
fn a_wrong_userprofile_does_not_move_the_app_data_folders() {
    let fake = |s: &str| Some(format!(r"e:\fake{s}"));
    for (local, roaming) in [(fake(r"\appdata\local"), fake(r"\appdata\roaming")), (None, None)] {
        let (sp, moved) = decided(UserAnswers { local: local.clone(), roaming, env_profile: fake(""), ..answers() });
        assert_eq!((three(&sp), moved), (REAL, true));
        assert_eq!(sp.other_appdata.len(), if local.is_some() { 2 } else { 0 });
        assert!(sp.profiles.iter().any(|p| p == r"d:\users\me") && sp.profiles.iter().any(|p| p == r"e:\fake"), "both are profiles");
    }
}

/// The classifier protects the environment's app-data folder like the real ones.
#[test]
fn a_differing_app_data_folder_is_protected_too() {
    let mut r = rules();
    r.sys.roaming = r"f:\redirected\roam".into();
    r.sys.other_appdata = vec![r"e:\scratch\local".into()];
    for base in [r"E:\Scratch\Local", r"F:\Redirected\Roam", r"D:\Users\me\AppData\Local"] {
        for sub in ["", r"\Temp", r"\Microsoft\Protect", r"\Microsoft\Credentials\x", r"\Microsoft"] {
            assert!(is_blocked(&dir(&format!("{base}{sub}"), &r)), "{base}{sub}");
        }
        assert!(reasons(&dir(&format!(r"{base}\Package Cache\x"), &r)).iter().any(|w| w.contains("Package Cache")), "{base}");
        assert_eq!(dir(&format!(r"{base}\Tool"), &r), Verdict::Allowed, "{base}");
        assert!(is_blocked(&file(base, &r)), "a link in its place: {base}");
    }
    assert!(is_blocked(&dir(r"E:\Scratch", &r)), "holds it");
    assert_eq!(dir(r"E:\Scratch", &rules()), Verdict::Allowed);
}

/// `%TEMP%` set to a folder that is no temp folder is not one to clean.
#[test]
fn a_broad_or_personal_temp_folder_is_not_cleaned() {
    let mut s = sys();
    s.other_appdata = vec![r"e:\scratch\local".into()];
    let mut call = |t: &str| {
        s.temp = t.into();
        clean_temp(&s).map(|t| t.map(str::to_string))
    };
    for t in [
        r"d:\", r"e:\", r"d:\users", r"d:\users\me", r"d:\users\me\appdata", r"d:\users\me\appdata\local", r"d:\users\me\documents", r"d:\users\me\downloads\tmp", r"d:\onedrive\x", r"d:\windows", r"d:\windows\system32",
        r"d:\program files", r"d:\program files\tool", r"d:\programdata", r"e:\scratch", r"e:\scratch\local",
    ] {
        assert!(call(t).is_err(), "{t}");
    }
    for t in [r"d:\users\me\appdata\local\temp", r"d:\users\me\appdata\local\temp\2", r"d:\windows\temp", r"e:\temp", r"e:\scratch\local\temp"] {
        assert_eq!(call(t), Ok(Some(t.to_string())), "{t}");
    }
    assert_eq!(call(""), Ok(None));
}

/// The real reads, in a process of its own with a changed `LOCALAPPDATA` (nothing is written).
#[cfg(windows)]
#[test]
fn a_changed_localappdata_does_not_move_the_real_folders() {
    const CHILD: &str = "TMOP_TEST_APPDATA_CHILD";
    if let Some(real) = std::env::var_os(CHILD) {
        let sp = system_paths();
        let env = norm_path_long(Path::new(&std::env::var_os("LOCALAPPDATA").unwrap()));
        assert!(sp.local_appdata == norm_path_long(Path::new(&real)), "the system's folder");
        assert!(sp.other_appdata.contains(&env) && !sp.roaming.is_empty() && !sp.local_low.is_empty());
        return;
    }
    use windows::Win32::UI::Shell::FOLDERID_LocalAppData;
    let real = crate::pro::winutil::known_folder(&FOLDERID_LocalAppData).expect("a Local folder");
    let d = TempDir::new("appdata");
    let out = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "pro::diskdelete::tests::a_changed_localappdata_does_not_move_the_real_folders"])
        .env("LOCALAPPDATA", d.path())
        .env(CHILD, &real)
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success() && text.contains("1 passed"), "{text}");
}
