//! Property tests of the clean-up candidates (#339): rules 74, 78 and 115 on generated input.

use super::*;
use proptest::prelude::*;

fn level() -> impl Strategy<Value = Level> {
    prop_oneof![Just(Level::SafeToRemove), Just(Level::CheckFirst), Just(Level::YourDecision)]
}

fn verdict() -> impl Strategy<Value = Verdict> {
    prop_oneof![Just(Verdict::Allowed), proptest::collection::vec(".{0,12}", 0..3).prop_map(Verdict::Warn), ".{0,12}".prop_map(Verdict::Blocked)]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    /// Rule 74 for any item: a group never lists a Blocked item, never calls a warned item safe,
    /// and keeps every item the classifier allows with the rule's level.
    #[test]
    fn groups_never_raise_a_level(items in proptest::collection::vec((level(), verdict(), 0u64..1_000), 0..20)) {
        let found: Vec<(Level, String, Candidate)> = items
            .iter()
            .enumerate()
            .map(|(i, (l, _, size))| (*l, "why".to_string(), Candidate { path: PathBuf::from(format!("f{i}")), size: *size, is_dir: false, level: *l, reason: String::new(), files: 1, newest: None, node: None, file: None, warned: false, kept: None }))
            .collect();
        let verdict_of = |p: &Path| -> Verdict {
            let i: usize = p.to_string_lossy()[1..].parse().unwrap();
            items[i].1.clone()
        };
        let g = Group::ready(GroupKind::LargeUntouched, found, &SystemPaths::default(), &|p, _| verdict_of(p));
        let blocked = items.iter().filter(|x| matches!(x.1, Verdict::Blocked(_))).count();
        prop_assert_eq!(g.blocked, blocked);
        prop_assert_eq!(g.items.len(), items.len() - blocked);
        for c in &g.items {
            let i: usize = c.path.to_string_lossy()[1..].parse().unwrap();
            match &items[i].1 {
                Verdict::Blocked(_) => prop_assert!(false, "a blocked item is listed"),
                Verdict::Warn(_) => prop_assert_eq!(c.level, Level::CheckFirst),
                Verdict::Allowed => prop_assert_eq!(c.level, items[i].0),
            }
            prop_assert!(!c.reason.is_empty());
        }
        prop_assert_eq!(g.bytes, g.items.iter().map(|c| c.size).sum::<u64>());
    }

    /// Rule 78: whatever is selected, at least one copy of every duplicate set stays.
    #[test]
    fn one_copy_of_every_set_stays(sizes in proptest::collection::vec(2usize..5, 1..5), picks in proptest::collection::vec(any::<bool>(), 20), keeps in proptest::collection::vec(0usize..5, 5), folders in proptest::collection::vec(any::<bool>(), 2)) {
        let sets: Vec<dupes::DupSet> = sizes
            .iter()
            .enumerate()
            .map(|(s, &n)| dupes::DupSet { size: 1, files: (0..n).map(|i| dupes::DupFile { path: PathBuf::from(format!("d{}/s{s}-{i}", i % 2)), size: 1, len: 1, modified: None, web_mark: false }).collect(), keep: keeps[s] % n, keep_why: String::new() })
            .collect();
        let mut targets: Vec<Target> = sets
            .iter()
            .flat_map(|s| s.files.iter())
            .zip(picks.iter().cycle())
            .filter(|(_, p)| **p)
            .map(|(f, _)| Target { path: f.path.clone(), size: 1, is_dir: false, node: None, file: None })
            .collect();
        // Folder targets as well (d0, d1 hold copies of every set).
        targets.extend(folders.iter().enumerate().filter(|(_, p)| **p).map(|(i, _)| Target { path: PathBuf::from(format!("d{i}")), size: 1, is_dir: true, node: None, file: None }));
        dupes::protect_kept(&mut targets, &sets);
        for s in &sets {
            prop_assert!(s.files.iter().any(|f| !targets.iter().any(|t| f.path.starts_with(&t.path))), "every copy of a set would go");
        }
    }

    /// The name and version rules never panic on any text.
    #[test]
    fn names_never_panic(s in ".{0,40}", v in ".{0,20}") {
        let _ = names::version_in(&s);
        let apps = [AppRef { name: s.clone(), publisher: v.clone(), version: v.clone(), arch: names::arch_in(&s), home: vec!["home".into()] }];
        let _ = names::match_installer(&s, &apps);
        let _ = names::folder_app(&s, &apps);
        let _ = installer_call(&s, Some(SystemTime::UNIX_EPOCH), SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1 << 31), Some(&apps), &|_| true);
        let _ = shared_name(&s);
        let _ = area::Area::new(&SystemPaths::default(), &[], '\\', true).holds(&s);
        let _ = area::broad_folder(&s, &SystemPaths::default(), '\\');
        let _ = area::Area::new(&SystemPaths::default(), &[], '/', false).holds(&s);
        let _ = area::broad_folder(&s, &SystemPaths::default(), '/');
        let _ = trace_paths(&UninstallEntry { location: s.clone(), uninstall: s.clone(), icon: format!("{v}{s}"), ..Default::default() });
        let _ = (keep_worthy_dir(&s), keep_worthy_file(&s), names::product_words(&s));
    }

    /// Rule 115 for any groups: the file reads back as it was written, within its size, with the
    /// true totals and never a safer level.
    #[test]
    fn the_file_keeps_the_totals_and_levels(items in proptest::collection::vec((".{0,30}", level(), verdict(), any::<u64>()), 0..40), other in 0usize..4) {
        use saved::{decode, tests::scan, Saved};
        let kind = GroupKind::ALL[other];
        // Only a setup file can be safe (rule 76).
        let ext = if kind == GroupKind::OldInstallers { "/setup.msi" } else { "" };
        let found = items.iter().map(|(name, l, _, size)| {
            let l = if kind != GroupKind::OldInstallers && *l == Level::SafeToRemove { Level::CheckFirst } else { *l };
            (l, "why".to_string(), Candidate { path: PathBuf::from(format!("d/{name}{ext}")), size: *size, is_dir: kind == GroupKind::Leftovers, level: l, reason: String::new(), files: 1, newest: None, node: None, file: None, warned: false, kept: (kind == GroupKind::Duplicates).then(|| "kept\u{0}".into()) })
        });
        let g = Group::new(kind, GroupState::Ready);
        let mut g = Group { items: found.zip(&items).filter_map(|((l, why, c), (_, _, v, _))| capped(l, v).map(|l| Candidate { level: l, reason: with_warnings(&why, v), warned: matches!(v, Verdict::Warn(_)), ..c })).collect(), ..g };
        g.items.sort_by_key(|c| std::cmp::Reverse(c.size));
        let done = saved::Compared::Done(g.clone());
        let s = Saved::new(&scan(1), std::slice::from_ref(&g), (kind == GroupKind::Duplicates).then_some(&done));
        let back = decode(&serde_json::to_vec(&s).unwrap());
        prop_assert_eq!(back.as_ref(), Ok(&s));
        for t in s.categories.iter().flat_map(|c| &c.totals) {
            let of = || g.items.iter().filter(|c| c.level == t.level);
            if t.count > 0 {
                prop_assert_eq!((t.count as usize, t.bytes), (of().count(), of().fold(0u64, |n, c| n.saturating_add(c.size))));
            }
        }
        prop_assert!(s.rows.iter().all(|r| !(r.warned && r.level == Level::SafeToRemove)));
    }

    /// Any bytes, and any change of one byte of a real file: an answer, never a panic.
    #[test]
    fn any_file_is_read_or_refused(bytes in proptest::collection::vec(any::<u8>(), 0..300), at in any::<prop::sample::Index>(), b in any::<u8>()) {
        use saved::{decode, tests::saved};
        prop_assert!(decode(&bytes).is_err());
        let mut file = serde_json::to_vec(&saved()).unwrap();
        let at = at.index(file.len());
        file[at] = b;
        if let Ok(s) = decode(&file) {
            prop_assert!(s.rows.iter().all(|r| r.level != Level::SafeToRemove || r.category == GroupKind::OldInstallers));
        }
    }
}
