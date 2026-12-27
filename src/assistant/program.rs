//! The search for a program the assistant starts (`curl`, `secret-tool`).

use std::ffi::OsStr;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;

/// The first program with this name in the folders of `path` (a PATH) that are written from the root. An
/// empty or relative entry means the current folder, where anybody could have put one.
pub(super) fn find(path: &OsStr, name: &str) -> Option<PathBuf> {
    std::env::split_paths(path).filter(|dir| dir.is_absolute()).map(|dir| dir.join(name)).find(|file| std::fs::metadata(file).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testenv::TempDir;

    #[test]
    fn a_program_is_looked_for_in_whole_paths_only() {
        let dir = TempDir::new("program");
        for (name, mode) in [("no", 0o644), ("first", 0o755), ("second", 0o755)] {
            std::fs::create_dir(dir.join(name)).unwrap();
            std::fs::write(dir.join(name).join("curl"), "").unwrap();
            std::fs::set_permissions(dir.join(name).join("curl"), std::fs::Permissions::from_mode(mode)).unwrap();
        }
        std::fs::create_dir_all(dir.join("folder/curl")).unwrap();
        let path = |names: &[&str]| std::env::join_paths(names.iter().map(|n| dir.join(n))).unwrap();
        let find = |path: &OsStr| find(path, "curl");
        assert_eq!(find(&path(&["none", "no", "folder", "first", "second"])), Some(dir.join("first/curl")));
        assert_eq!(find(&path(&["none", "no", "folder"])), None);
        assert_eq!(super::find(&path(&["first"]), "secret-tool"), None);
        // The current folder of a test is the one with Cargo.toml.
        std::fs::metadata("Cargo.toml").expect("the folder of the package");
        let up = "../".repeat(40);
        let relative = format!("{}{}", up, dir.join("first").strip_prefix("/").unwrap().display());
        assert!(std::fs::metadata(&relative).is_ok(), "{relative} leads nowhere");
        for path in [relative.clone(), format!(":{relative}:"), String::new(), ".".into(), "bin".into()] {
            assert_eq!(find(path.as_ref()), None, "{path}");
        }
        // One of them does not hide a good one.
        assert_eq!(find(format!(":{relative}:{}", dir.join("second").display()).as_ref()), Some(dir.join("second/curl")));
    }
}
