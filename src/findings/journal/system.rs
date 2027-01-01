//! The run of `journalctl` (#343). What its answer means is decided in [`super::answer`].

use super::{answer, arguments, is_entry, Failure, Raw, LIMIT, MAX_ENTRIES, PERSISTENT};
use crate::findings::program;
use std::process::Command;

pub fn read(now: i64) -> Result<Raw, Failure> {
    let mut command = Command::new("journalctl");
    // Its hints about rights are notices: shown from the level "info" on, and plain.
    command.args(arguments(now)).env("SYSTEMD_LOG_LEVEL", "info").env("SYSTEMD_LOG_TARGET", "console").env("SYSTEMD_COLORS", "0");
    answer(program::run(&mut command, MAX_ENTRIES, LIMIT, is_entry), std::path::Path::new(PERSISTENT).is_dir())
}

#[cfg(test)]
mod tests {
    use crate::findings::journal::{report, FIELDS};
    use crate::findings::{now_secs, SourceState};

    /// The real journal, where there is one: every entry decodes. Only counts are printed.
    #[test]
    fn the_real_journal_decodes() {
        let now = now_secs();
        let raw = super::read(now);
        let lines = raw.as_ref().map(|r| r.lines.clone()).unwrap_or_default();
        let r = report(raw, now);
        eprintln!("journal: {} read, {} not judged, {} found, {:?}, {:?}", r.examined, r.unjudged, r.observations.len(), r.state, r.stopped);
        assert_eq!(r.skipped, 0);
        assert_eq!(r.examined as usize, lines.len());
        assert!(r.state != SourceState::NotReadable(String::new()));
        for l in &lines {
            let v: serde_json::Value = serde_json::from_str(l).unwrap();
            let other = v.as_object().unwrap().keys().find(|k| !k.starts_with("__") && *k != "_BOOT_ID" && !FIELDS.contains(&k.as_str())).cloned();
            assert_eq!(other, None, "a field that was not asked for");
        }
    }
}
