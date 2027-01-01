//! The calls behind the sources of macOS (#343). What they give is judged in the files beside this one.

use super::{drives, log as entries, reports};
use crate::findings::program::{self, Printed};
use std::io::Read;
use std::path::Path;
use std::process::Command;
use std::time::{Duration, SystemTime};

/// The newest reports of both folders.
pub fn folders(now: i64) -> Vec<reports::Folder> {
    let own = crate::platform::home().map(|h| h.join("Library/Logs/DiagnosticReports"));
    let all = [(true, own), (false, Some("/Library/Logs/DiagnosticReports".into()))];
    all.into_iter().filter_map(|(own, path)| Some(reports::Folder { own, files: files(&path?, now).map_err(|e| e.kind()) })).collect()
}

fn files(folder: &Path, now: i64) -> std::io::Result<reports::Files> {
    let back = Duration::from_secs(u64::try_from(now).unwrap_or(0)).saturating_sub(Duration::from_secs(u64::from(reports::DAYS) * 86_400));
    let oldest = SystemTime::UNIX_EPOCH + back;
    let mut found = Vec::new();
    for entry in std::fs::read_dir(folder)? {
        let entry = entry?;
        if !entry.file_name().to_str().is_some_and(reports::is_report) {
            continue;
        }
        // Of the link itself, if it is one: only plain files are opened.
        let Ok(about) = entry.metadata() else { continue };
        let changed = about.modified().unwrap_or(SystemTime::UNIX_EPOCH);
        if about.is_file() && changed >= oldest {
            found.push((changed, entry.path()));
        }
    }
    found.sort_by(|a, b| b.cmp(a));
    let more = found.len() > reports::MAX_FILES;
    let head = |path: &Path| {
        let mut bytes = Vec::new();
        crate::platform::open_regular(path).ok()?.take(reports::HEAD).read_to_end(&mut bytes).ok()?;
        Some(bytes)
    };
    Ok(reports::Files { heads: found.iter().take(reports::MAX_FILES).map(|(_, p)| head(p)).collect(), more })
}

pub fn log() -> std::io::Result<Printed> {
    program::run(Command::new("/usr/bin/log").args(entries::arguments()), entries::MAX_ENTRIES, entries::LIMIT, entries::is_entry)
}

pub fn diskutil(arguments: &[&str]) -> Result<String, String> {
    drives::answer(program::run(Command::new("/usr/sbin/diskutil").args(arguments), 100_000, drives::LIMIT, |_| true))
}

#[cfg(test)]
mod tests {
    use crate::findings::{now_secs, SourceState};

    /// The real sources: what they answer is understood. Only counts are printed.
    #[test]
    fn the_real_sources_are_understood() {
        for s in crate::findings::macos::sources() {
            let r = s.read(now_secs());
            eprintln!("{}: {} read, {} not decoded, {} found, {:?}, {:?}, {:?}", r.source.id, r.examined, r.skipped, r.observations.len(), r.state, r.stopped, r.scope);
            assert_ne!(r.state, SourceState::NotAvailable, "{}", r.source.id);
            assert_ne!(r.state, SourceState::NotReadable("the reply could not be decoded".into()));
        }
    }
}
