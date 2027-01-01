//! The fonts found for missing characters, as egui gets them (#397).
//!
//! egui asks a [`FontProvider`] while it lays text out, on the UI thread and with its context
//! locked, once for each character and family; a "no" is remembered. So [`SystemFonts`] always
//! says no there, puts the character on a list and lets a thread do the reading. When the
//! thread has a font it asks for a frame, and before that frame [`SystemFonts::apply`] sets the
//! providers again. That makes egui forget its fonts and every "no", and
//! `fonts_for_family` then gives the fonts found so far to every family.
//!
//! Each character is looked for once, so whatever a font file says, the work comes to an end.
//! Before egui gets a font, the thread draws the character with it the way egui does: egui
//! panics on a font it cannot parse, and a font may have a character without a picture.

use super::cmap::Coverage;
use super::fallback::{self, Candidate, Han};
use super::sfnt;
use eframe::egui;
use egui::epaint::text::{FallbackRequest, FontInsert, FontProvider, Fonts, TextOptions, VariationCoords};
use egui::{Color32, FontData, FontDefinitions, FontFamily, FontId, Vec2};
use std::collections::HashSet;
use std::io::Read;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// Largest font file read, and the most all found fonts may use together. The fonts are read whole.
pub const MAX_FILE: u64 = 64 << 20;
const MAX_TOTAL: usize = 128 << 20;
const MAX_FONTS: usize = 12;
/// How many ranges of characters are kept of all fonts, 8 bytes each. A machine with some hundred
/// fonts has about 100,000.
const MAX_RANGES: usize = 1 << 21;
/// How many files are read for one character before it stays a box.
const MAX_TRIES: usize = 6;
/// A font that has this character has those of the interface in Chinese, too ("settings").
const CHINESE: char = '\u{8bbe}';

/// Pixels per em of the first drawing with a font: so small that a glyph of any size within its
/// units takes no more than a few MB.
const TINY: f32 = 0.25;
/// The largest glyph taken, in em. Far more than the signs of any script need.
const MAX_EM: f32 = 32.0;

/// What the search needs from the machine; the tests have their own.
pub trait System: Send + Sync {
    /// Every face that could be chosen. Called once, on the search thread.
    fn candidates(&self) -> Vec<Candidate>;
    /// The languages of the user interface, the most wanted first.
    fn languages(&self) -> Vec<String>;
    /// A whole font file; `None` when it cannot be read or is larger than [`MAX_FILE`].
    fn read(&self, path: &Path) -> Option<Vec<u8>>;
}

/// The fonts installed on this machine.
pub struct Installed {
    dirs: Box<dyn Fn() -> Vec<PathBuf> + Send + Sync>,
    /// [`MAX_FILE`], less in a test.
    max_file: u64,
}

impl Default for Installed {
    fn default() -> Self {
        Self { dirs: Box::new(sfnt::font_dirs), max_file: MAX_FILE }
    }
}

impl System for Installed {
    fn candidates(&self) -> Vec<Candidate> {
        scan(&(self.dirs)(), self.max_file, MAX_RANGES)
    }

    fn languages(&self) -> Vec<String> {
        crate::platform::languages::preferred()
    }

    fn read(&self, path: &Path) -> Option<Vec<u8>> {
        read_file(path, self.max_file)
    }
}

/// The faces in the font files under `dirs`, without files of more than `max` bytes, and with no
/// more than `left` ranges of characters.
fn scan(dirs: &[PathBuf], max: u64, mut left: usize) -> Vec<Candidate> {
    let files = sfnt::font_files(dirs).into_iter().filter(|f| f.1 <= max);
    files.flat_map(|(path, _)| sfnt::file_candidates(&path, &mut left).into_iter().map(move |(face, coverage)| Candidate { face, path: path.clone(), coverage })).collect()
}

/// A file of at most `max` bytes.
fn read_file(path: &Path, max: u64) -> Option<Vec<u8>> {
    let file = std::fs::File::open(path).ok()?;
    let len = file.metadata().ok()?.len();
    read_whole(file, len, max)
}

/// All of a file that said it has `len` bytes; `None` when it has more than `max`, also when it
/// grows while it is read.
fn read_whole(file: impl Read, len: u64, max: u64) -> Option<Vec<u8>> {
    if len > max {
        return None;
    }
    let mut bytes = Vec::with_capacity(len as usize);
    file.take(max + 1).read_to_end(&mut bytes).ok()?;
    (bytes.len() as u64 <= max).then_some(bytes)
}

/// A font egui has, or gets with the next [`SystemFonts::apply`].
struct Loaded {
    /// The face's place in the list of candidates.
    face: usize,
    name: String,
    data: FontData,
    coverage: Arc<Coverage>,
    /// Its place among the fonts for Chinese characters.
    rank: usize,
}

#[derive(Default)]
struct State {
    /// Every character egui asked for; each is looked for once.
    seen: HashSet<char>,
    waiting: Vec<char>,
    /// The search thread runs.
    running: bool,
    loaded: Vec<Loaded>,
    /// egui does not know all of `loaded` yet.
    changed: bool,
    /// The language whose way of writing goes before those of the system: TMOP's own, when it is written in Chinese characters.
    first: Option<&'static str>,
}

struct Inner {
    system: Box<dyn System>,
    /// Asks for a frame.
    wake: Box<dyn Fn() + Send + Sync>,
    /// Held only for moments, never while a file is read: the UI thread waits for it.
    state: Mutex<State>,
    search: Mutex<Search>,
    /// [`MAX_TOTAL`], less in a test.
    max_total: usize,
    /// [`CHINESE`] was looked for, and no font here shows it.
    no_chinese: AtomicBool,
}

/// What the search thread knows. Nothing before the first missing character.
#[derive(Default)]
struct Search {
    faces: Option<Vec<Candidate>>,
    /// The order of the languages, and the `State::first` it was made with.
    order: Option<(Option<&'static str>, Vec<Han>)>,
    /// Files that cannot be used. One bad face is enough, so that a broken collection is read once.
    failed: HashSet<PathBuf>,
}

impl Inner {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The search thread: looks for the waiting characters until none is left.
    fn run(&self) {
        let mut search = self.search.lock().unwrap_or_else(PoisonError::into_inner);
        loop {
            let batch = {
                let mut s = self.state();
                if s.waiting.is_empty() {
                    s.running = false;
                    return;
                }
                std::mem::take(&mut s.waiting)
            };
            let mut found = false;
            for c in batch {
                // A panic would leave `running` set, and no other character would be looked for.
                found |= catch_unwind(AssertUnwindSafe(|| self.find(&mut search, c))).unwrap_or(false);
                if c == CHINESE {
                    self.no_chinese.store(!self.state().loaded.iter().any(|l| l.coverage.has(c)), Relaxed);
                }
            }
            if found {
                self.state().changed = true;
                (self.wake)();
            }
        }
    }

    /// The order of the languages with `first` before those of the system.
    fn order(&self, first: Option<&str>) -> Vec<Han> {
        let tags: Vec<String> = first.map(str::to_string).into_iter().chain(self.system.languages()).collect();
        fallback::han_order(&tags)
    }

    /// Looks for a font for `c`. True when one was loaded, so that egui has to start over.
    fn find(&self, search: &mut Search, c: char) -> bool {
        // Egui asked before it had a font that was loaded in the meantime, and gets that one anyway.
        let first = {
            let s = self.state();
            if s.loaded.iter().any(|l| l.coverage.has(c)) {
                return false;
            }
            s.first
        };
        let faces = search.faces.get_or_insert_with(|| self.system.candidates());
        if search.order.as_ref().is_none_or(|o| o.0 != first) {
            search.order = Some((first, self.order(first)));
        }
        let order = search.order.as_ref().map_or(&[][..], |o| &o.1);
        let mut without_picture = HashSet::new();
        for _ in 0..MAX_TRIES {
            let (count, total) = {
                let s = self.state();
                (s.loaded.len(), s.loaded.iter().map(|l| l.data.bytes().len()).sum::<usize>())
            };
            if count >= MAX_FONTS {
                return false;
            }
            let Some(i) = fallback::choose(c, faces, order, |i| search.failed.contains(&faces[i].path) || without_picture.contains(&faces[i].path)) else { return false };
            let f = &faces[i];
            let Some(bytes) = self.system.read(&f.path).filter(|b| total + b.len() <= self.max_total) else {
                search.failed.insert(f.path.clone());
                continue;
            };
            let name = format!("system {i}: {}", f.face.family);
            match catch_unwind(AssertUnwindSafe(|| prepare(&name, bytes, f.face.index, c))).unwrap_or(Trial::Unusable) {
                Trial::Draws(data) => {
                    let rank = fallback::han_rank(&f.face.family, order).unwrap_or(usize::MAX);
                    let mut s = self.state();
                    if s.first != first {
                        // Chosen for another language; egui asks for the character again.
                        return false;
                    }
                    s.loaded.push(Loaded { face: i, name, data, coverage: f.coverage.clone(), rank });
                    // The same order in every family, whichever character came first.
                    s.loaded.sort_by_key(|l| (l.rank, l.face));
                    return true;
                }
                Trial::NoPicture => {
                    without_picture.insert(f.path.clone());
                }
                Trial::Unusable => {
                    search.failed.insert(f.path.clone());
                }
            }
        }
        false
    }
}

#[derive(Debug, PartialEq)]
enum Trial {
    /// egui draws the character with it.
    Draws(FontData),
    /// It parses, and has nothing to show for this character.
    NoPicture,
    Unusable,
}

/// The font as egui gets it, once egui's own code has drawn `c` with it. Slow for a large font.
fn prepare(name: &str, bytes: Vec<u8>, index: u32, c: char) -> Trial {
    // Before any drawing: memory that cannot be had is no panic that could be caught.
    if !sfnt::units_ok(&bytes, index) {
        return Trial::Unusable;
    }
    let mut data = FontData { index, ..FontData::from_owned(bytes) };
    // A variable font may start at its thinnest.
    if let Some(axis) = data.variation_axes().iter().find(|a| a.tag == egui::epaint::text::IntoTag::into_tag(b"wght")) {
        data.tweak.coords = VariationCoords::new([(b"wght", 400f32.clamp(axis.range.min, axis.range.max))]);
    }
    // Without hinting, which is not made for this size.
    let mut plain = data.clone();
    plain.tweak.hinting = Some(false);
    let nothing_to_draw = match draw(name, plain, c, TINY) {
        None => return Trial::Unusable,
        Some(size) if size.max_elem() > MAX_EM * TINY => return Trial::Unusable,
        Some(size) => size == Vec2::ZERO,
    };
    // Again as in the window: a font may only fail with its hinting.
    if !nothing_to_draw && draw(name, data.clone(), c, 14.0).is_none_or(|size| size == Vec2::ZERO) {
        return Trial::NoPicture;
    }
    if nothing_to_draw && !c.is_whitespace() { Trial::NoPicture } else { Trial::Draws(data) }
}

/// Draws `c` with egui's own code: the size of its picture in pixels, zero when it has none; `None`
/// when egui cannot use the font or does not find the character in it.
fn draw(name: &str, data: FontData, c: char, size: f32) -> Option<Vec2> {
    let insert = FontInsert::new(name, data, Vec::new());
    // Through a provider, where a font that cannot be parsed is refused; as a configured font it would be a panic.
    let provider = Arc::new(move |_: &FallbackRequest<'_>| Some(insert.clone()));
    let mut fonts = Fonts::new(TextOptions::default(), FontDefinitions::empty()).with_font_providers(vec![provider]);
    let font = FontId::new(size, FontFamily::Proportional);
    if !fonts.has_glyph(&font, c) {
        return None;
    }
    let galley = fonts.with_pixels_per_point(1.0).layout_no_wrap(c.to_string(), font, Color32::WHITE);
    Some(galley.rows.iter().flat_map(|r| &r.row.glyphs).filter(|g| !g.uv_rect.is_nothing()).fold(Vec2::ZERO, |all, g| all.max(g.uv_rect.size)))
}

/// Fonts of the system for characters TMOP's own fonts do not have.
#[derive(Clone)]
pub struct SystemFonts(Arc<Inner>);

impl SystemFonts {
    /// Adds it to `ctx`. Nothing is read before a character is missing.
    pub fn install(ctx: &egui::Context) -> Self {
        let wake = ctx.clone();
        let fonts = Self::new(Installed::default(), MAX_TOTAL, move || wake.request_repaint());
        ctx.add_font_provider(Arc::new(fonts.clone()));
        fonts
    }

    fn new(system: impl System + 'static, max_total: usize, wake: impl Fn() + Send + Sync + 'static) -> Self {
        Self(Arc::new(Inner { system: Box::new(system), wake: Box::new(wake), state: Mutex::default(), search: Mutex::default(), max_total, no_chinese: AtomicBool::new(false) }))
    }

    /// Puts `c` on the list, once, and starts the search.
    fn ask(&self, c: char) {
        let mut s = self.0.state();
        if s.seen.insert(c) {
            s.waiting.push(c);
            if !s.running {
                let inner = self.0.clone();
                // Without a thread the character waits for the next one that is missing.
                s.running = std::thread::Builder::new().name("system fonts".into()).spawn(move || inner.run()).is_ok();
            }
        }
    }

    /// TMOP's own language, when it is written in Chinese characters: its way of writing them goes before those of the system,
    /// so that the texts of one page are not from two fonts. When that changes the order, all fonts are looked for anew.
    pub fn prefer(&self, language: Option<&'static str>) {
        let was = self.0.state().first;
        if was == language {
            return;
        }
        let same = self.0.order(was) == self.0.order(language);
        let mut s = self.0.state();
        s.first = language;
        if !same && !s.seen.is_empty() {
            s.seen.clear();
            s.loaded.clear();
            s.changed = true;
        }
    }

    /// Looks for a font with Chinese characters before the first frame, and waits for it up to `most`: else a TMOP in Chinese would
    /// start with boxes.
    pub fn find_chinese(&self, most: Duration) {
        self.ask(CHINESE);
        let start = Instant::now();
        while self.0.state().running && start.elapsed() < most {
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    /// No installed font has Chinese characters. False until one was looked for.
    pub fn no_chinese(&self) -> bool {
        self.0.no_chinese.load(Relaxed)
    }

    /// Gives egui the fonts found since the last call. Between frames only: in a frame, the texts
    /// that are already laid out would be drawn with the new fonts' picture.
    pub fn apply(&self, ctx: &egui::Context) {
        if std::mem::take(&mut self.0.state().changed) {
            ctx.set_font_providers(vec![Arc::new(self.clone())]);
        }
    }
}

impl FontProvider for SystemFonts {
    fn fonts_for_family(&self, _family: &FontFamily) -> Vec<FontInsert> {
        self.0.state().loaded.iter().map(|l| FontInsert::new(&l.name, l.data.clone(), Vec::new())).collect()
    }

    /// Always "no" for now; see the top of this file.
    fn font_for(&self, request: &FallbackRequest<'_>) -> Option<FontInsert> {
        let c = request.cluster.chars().next().filter(|c| fallback::searchable(*c))?;
        self.ask(c);
        None
    }
}

#[cfg(test)]
mod tests;
