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
use egui::{Color32, FontData, FontDefinitions, FontFamily, FontId};
use std::collections::HashSet;
use std::io::Read;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// Largest font file read, and the most all found fonts may use together. The fonts are read whole.
pub const MAX_FILE: u64 = 64 << 20;
const MAX_TOTAL: usize = 128 << 20;
const MAX_FONTS: usize = 12;
/// How many fonts are read for one character before it stays a box.
const MAX_TRIES: usize = 6;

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
pub struct Installed;

impl System for Installed {
    fn candidates(&self) -> Vec<Candidate> {
        scan(&sfnt::font_dirs(), MAX_FILE)
    }

    fn languages(&self) -> Vec<String> {
        fallback::system_tags()
    }

    fn read(&self, path: &Path) -> Option<Vec<u8>> {
        read_file(path, MAX_FILE)
    }
}

/// The faces in the font files under `dirs`, without files of more than `max` bytes.
fn scan(dirs: &[std::path::PathBuf], max: u64) -> Vec<Candidate> {
    let files = sfnt::font_files(dirs).into_iter().filter(|f| f.1 <= max);
    files.flat_map(|(path, _)| sfnt::file_candidates(&path).into_iter().map(move |(face, coverage)| Candidate { face, path: path.clone(), coverage })).collect()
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
}

/// What the search thread knows. Nothing before the first missing character.
#[derive(Default)]
struct Search {
    /// The faces, and the order of the languages.
    known: Option<(Vec<Candidate>, Vec<Han>)>,
    /// Faces that cannot be used.
    failed: HashSet<usize>,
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
            }
            if found {
                self.state().changed = true;
                (self.wake)();
            }
        }
    }

    /// Looks for a font for `c`. True when one was loaded, so that egui has to start over.
    fn find(&self, search: &mut Search, c: char) -> bool {
        // Egui asked before it had a font that was loaded in the meantime, and gets that one anyway.
        if self.state().loaded.iter().any(|l| l.coverage.has(c)) {
            return false;
        }
        let (faces, order) = search.known.get_or_insert_with(|| (self.system.candidates(), fallback::han_order(&self.system.languages())));
        let mut without_picture = HashSet::new();
        for _ in 0..MAX_TRIES {
            let (count, total) = {
                let s = self.state();
                (s.loaded.len(), s.loaded.iter().map(|l| l.data.bytes().len()).sum::<usize>())
            };
            if count >= MAX_FONTS {
                return false;
            }
            let Some(i) = fallback::choose(c, faces, order, |i| search.failed.contains(&i) || without_picture.contains(&i)) else { return false };
            let f = &faces[i];
            let Some(bytes) = self.system.read(&f.path).filter(|b| total + b.len() <= self.max_total) else {
                search.failed.insert(i);
                continue;
            };
            let name = format!("system {i}: {}", f.face.family);
            match catch_unwind(AssertUnwindSafe(|| prepare(&name, bytes, f.face.index, c))).unwrap_or(Trial::Unusable) {
                Trial::Draws(data) => {
                    let rank = fallback::han_rank(&f.face.family, order).unwrap_or(usize::MAX);
                    let mut s = self.state();
                    s.loaded.push(Loaded { face: i, name, data, coverage: f.coverage.clone(), rank });
                    // The same order in every family, whichever character came first.
                    s.loaded.sort_by_key(|l| (l.rank, l.face));
                    return true;
                }
                Trial::NoPicture => {
                    without_picture.insert(i);
                }
                Trial::Unusable => {
                    search.failed.insert(i);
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
    let mut data = FontData { index, ..FontData::from_owned(bytes) };
    // A variable font may start at its thinnest.
    if let Some(axis) = data.variation_axes().iter().find(|a| a.tag == egui::epaint::text::IntoTag::into_tag(b"wght")) {
        data.tweak.coords = VariationCoords::new([(b"wght", 400f32.clamp(axis.range.min, axis.range.max))]);
    }
    let insert = FontInsert::new(name, data.clone(), Vec::new());
    // Through a provider, where a font that cannot be parsed is refused; as a configured font it would be a panic.
    let provider = Arc::new(move |_: &FallbackRequest<'_>| Some(insert.clone()));
    let mut fonts = Fonts::new(TextOptions::default(), FontDefinitions::empty()).with_font_providers(vec![provider]);
    let font = FontId::new(14.0, FontFamily::Proportional);
    if !fonts.has_glyph(&font, c) {
        return Trial::Unusable;
    }
    let galley = fonts.with_pixels_per_point(1.0).layout_no_wrap(c.to_string(), font, Color32::WHITE);
    let drawn = galley.rows.iter().flat_map(|r| &r.row.glyphs).any(|g| !g.uv_rect.is_nothing());
    if drawn || c.is_whitespace() { Trial::Draws(data) } else { Trial::NoPicture }
}

/// Fonts of the system for characters TMOP's own fonts do not have.
#[derive(Clone)]
pub struct SystemFonts(Arc<Inner>);

impl SystemFonts {
    /// Adds it to `ctx`. Nothing is read before a character is missing.
    pub fn install(ctx: &egui::Context) -> Self {
        let wake = ctx.clone();
        let fonts = Self::new(Installed, MAX_TOTAL, move || wake.request_repaint());
        ctx.add_font_provider(Arc::new(fonts.clone()));
        fonts
    }

    fn new(system: impl System + 'static, max_total: usize, wake: impl Fn() + Send + Sync + 'static) -> Self {
        Self(Arc::new(Inner { system: Box::new(system), wake: Box::new(wake), state: Mutex::default(), search: Mutex::default(), max_total }))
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
        let mut s = self.0.state();
        if s.seen.insert(c) {
            s.waiting.push(c);
            if !s.running {
                let inner = self.0.clone();
                // Without a thread the character waits for the next one that is missing.
                s.running = std::thread::Builder::new().name("system fonts".into()).spawn(move || inner.run()).is_ok();
            }
        }
        None
    }
}

#[cfg(test)]
mod tests;
