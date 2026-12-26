//! The last look at a candidate (#339, rule 74): right before it goes, on the worker, the item is
//! measured again and compared with what the scan saw. The groups are worked out once per scan and
//! TMOP can stay open for days, so an old row proves nothing. Reads names, sizes and times only.

use super::dupes::{guard_reason, DupGuard};
use super::{installer_call, leftover_call, rollups, FolderFacts, Group, GroupKind, Inputs, Level, SEP};
use crate::pro::diskdelete::norm_path;
use crate::pro::diskspace::{allocated, filetime_to_system, system_to_filetime};
use crate::pro::trash::{Budget, Room};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::time::{Instant, SystemTime};

pub const CHANGED: &str = "changed since the scan; scan again";

/// What a listed item looked like in the scan.
#[derive(Clone, Debug, PartialEq)]
pub struct ItemCheck {
    pub path: PathBuf,
    pub is_dir: bool,
    pub size: u64,
    /// Files at or below it (1 for a file).
    pub files: u64,
    /// Newest modification time at or below it.
    pub newest: Option<SystemTime>,
    pub kind: GroupKind,
    pub level: Level,
}

/// The checks of the items of `g` at `path`.
pub fn checks_for(g: &Group, path: &Path) -> Vec<ItemCheck> {
    g.items.iter().filter(|c| c.path == path).map(|c| ItemCheck { path: c.path.clone(), is_dir: c.is_dir, size: c.size, files: c.files, newest: c.newest, kind: g.kind, level: c.level }).collect()
}

/// A folder as the normal walker sees it now. A folder candidate is measured this way when it is
/// listed and again right before it goes: an administrator (MFT) scan counts hard links, special
/// files and unreadable records differently, so its numbers cannot be compared with a walk.
#[derive(Clone, Debug, PartialEq)]
pub struct Walked {
    pub size: u64,
    pub files: u64,
    pub newest: Option<SystemTime>,
    /// Something at or below it could not be read.
    pub denied: bool,
    /// Something in it is keep-worthy by name.
    pub keep: bool,
}

/// Walks the folder at `path` (names, sizes and times only).
pub fn walk(path: &Path) -> Option<Walked> {
    let t = crate::pro::walker::scan_blocking(path);
    let r = rollups(&t);
    let root = t.nodes.first()?;
    Some(Walked { size: root.size, files: root.files, newest: filetime_to_system(*r.newest.first()?), denied: *r.denied.first()?, keep: *r.keep.first()? })
}

/// `Ok` when the item may still go: same kind, size, time and (a folder, walked again) file count
/// as when it was listed; a leftover still passes its whole rule and a *Safe to remove* installer its own,
/// both on `inp`, which the caller read just now.
pub fn check(c: &ItemCheck, inp: &Inputs) -> Result<(), String> {
    let changed = || CHANGED.to_string();
    let md = std::fs::symlink_metadata(&c.path).map_err(|e| crate::pro::diskdelete::short_error(&e))?;
    // A link or junction is never listed: it took the item's place.
    let created = (inp.facts)(&c.path).ok_or_else(changed)?;
    if md.is_dir() != c.is_dir || md.is_file() == c.is_dir {
        return Err(changed());
    }
    let name = c.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    if !c.is_dir {
        let modified = md.modified().ok().and_then(|m| filetime_to_system(system_to_filetime(m)));
        let seen = c.newest.and_then(|m| filetime_to_system(system_to_filetime(m)));
        if allocated(&md) != c.size || seen.is_none() || modified != seen {
            return Err(changed());
        }
        if c.kind == GroupKind::OldInstallers && c.level == Level::SafeToRemove {
            let apps = inp.apps.as_ref().ok().map(|a| a.as_slice());
            let still = installer_call(&name, modified.max(created), inp.now, apps, &inp.exists);
            if !matches!(still, Some((Level::SafeToRemove, _))) {
                return Err("the installed app it belongs to changed since the scan; scan again".into());
            }
        }
        return Ok(());
    }
    let w = (inp.measure)(&c.path).ok_or_else(changed)?;
    if w.denied {
        return Err("part of it could not be read".into());
    }
    if w.size != c.size || w.files != c.files || w.newest != c.newest {
        return Err(changed());
    }
    if c.kind == GroupKind::Leftovers {
        let apps = inp.leftover_apps()?;
        let norm = norm_path(&c.path);
        let f = FolderFacts { name: &name, norm: &norm, size: w.size, newest: w.newest, created, unreadable: false, keep: w.keep };
        leftover_call(&f, &super::leftover_bases(&inp.sys, SEP), &apps, &inp.used, SEP, inp.now).map_err(|why| format!("{CHANGED} ({why})"))?;
    }
    Ok(())
}

/// How long one reading of the inventory serves a removal before it is read again.
const INVENTORY_MAX_AGE: std::time::Duration = std::time::Duration::from_secs(30);

/// What must still hold for the items of one removal: the scan's facts for every item, and the
/// kept copies of the duplicates.
#[derive(Clone, Debug, Default)]
pub struct LastLook {
    pub checks: Vec<ItemCheck>,
    pub guards: Vec<DupGuard>,
}

/// What a [`LastLook`] asks the PC; tests put made-up answers in their place.
pub struct Asks<'a> {
    /// Reads the installed apps, services, drivers, startup entries and running programs.
    pub inputs: &'a dyn Fn() -> Inputs,
    /// What the Recycle Bin still takes ([`trash::room`]).
    pub room: &'a dyn Fn(&Path) -> Room,
    /// The time now, for the age of the inventory.
    pub clock: &'a dyn Fn() -> Instant,
}

/// A [`LastLook`] in use by one removal. Fails closed: an item it knows nothing about stays.
pub struct Keeper<'a> {
    look: &'a LastLook,
    asks: Asks<'a>,
    inputs: RefCell<Option<(Instant, Inputs)>>,
    budget: RefCell<Budget>,
}

impl<'a> Keeper<'a> {
    pub fn new(look: &'a LastLook, asks: Asks<'a>) -> Keeper<'a> {
        Keeper { look, asks, inputs: RefCell::new(None), budget: RefCell::new(Budget::default()) }
    }

    /// Why `path` stays, asked right before it would go; `None`: it may go, and its size is
    /// counted against the bin's limit.
    pub fn skip(&self, path: &Path) -> Option<String> {
        self.look_at(path).err()
    }

    fn look_at(&self, path: &Path) -> Result<(), String> {
        let mut size = None;
        for c in self.look.checks.iter().filter(|c| c.path == path) {
            let mut held = self.inputs.borrow_mut();
            let now = (self.asks.clock)();
            if held.as_ref().is_none_or(|(at, _)| now.saturating_duration_since(*at) > INVENTORY_MAX_AGE) {
                *held = Some((now, (self.asks.inputs)()));
            }
            if let Some((_, inp)) = held.as_ref() {
                check(c, inp)?;
                size = Some(c.size);
            }
        }
        let Some(size) = size else { return Err("not known from the scan; scan again".into()) };
        if let Some(why) = guard_reason(path, &self.look.guards) {
            return Err(why);
        }
        self.budget.borrow_mut().take(&(self.asks.room)(path), size)
    }
}
