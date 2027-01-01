//! The provider against made-up machines: fonts built from an embedded one with other characters.
//! No test here reads the fonts of the machine it runs on, except the one that is ignored.

use super::super::cmap::tests::{table, twelve};
use super::super::sfnt::FaceInfo;
use super::*;
use crate::testenv::TempDir;
use crate::ui::theme;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// Inter with other tables in the place of its own, or added.
fn rebuilt(replace: &[(&[u8; 4], Vec<u8>)]) -> Vec<u8> {
    let b = theme::INTER;
    let be32 = |at: usize| u32::from_be_bytes(b[at..at + 4].try_into().unwrap()) as usize;
    let count = u16::from_be_bytes([b[4], b[5]]) as usize;
    let mut tables: std::collections::BTreeMap<[u8; 4], Vec<u8>> =
        (0..count).map(|i| 12 + 16 * i).map(|r| (b[r..r + 4].try_into().unwrap(), b[be32(r + 8)..be32(r + 8) + be32(r + 12)].to_vec())).collect();
    tables.extend(replace.iter().map(|(tag, data)| (**tag, data.clone())));
    let mut out = b[..4].to_vec();
    out.extend((tables.len() as u16).to_be_bytes());
    out.extend([0; 6]);
    let mut at = 12 + 16 * tables.len();
    for (tag, data) in &tables {
        out.extend(tag);
        for v in [0, at as u32, data.len() as u32] {
            out.extend(v.to_be_bytes());
        }
        at += data.len();
    }
    out.extend(tables.into_values().flatten());
    out
}

/// The glyph Inter has for `c`.
fn glyph(c: char) -> u32 {
    use ab_glyph::Font as _;
    ab_glyph::FontRef::try_from_slice(theme::INTER).unwrap().glyph_id(c).0 as u32
}

fn cmap_of(chars: &str, shown_as: char) -> Vec<u8> {
    let mut groups: Vec<(u32, u32, u32)> = chars.chars().map(|c| (c as u32, c as u32, glyph(shown_as))).collect();
    groups.sort_unstable();
    table(&[(3, 10, twelve(&groups))])
}

/// A font that shows each of `chars` as an A.
fn font(chars: &str) -> Vec<u8> {
    rebuilt(&[(b"cmap", cmap_of(chars, 'A'))])
}

/// A machine with these fonts: family, the characters its table names, the file.
struct Fake {
    fonts: Vec<(&'static str, &'static str, Vec<u8>)>,
    log: Arc<Log>,
    /// Each file waits for a message here before it is read.
    gate: Option<Mutex<mpsc::Receiver<()>>>,
}

#[derive(Default)]
struct Log {
    scans: AtomicUsize,
    wakes: AtomicUsize,
    /// Whether egui would have got the font, had the frame come at once.
    ready: Mutex<Vec<bool>>,
    /// Files asked for, also those that wait at the gate.
    opened: AtomicUsize,
    reads: Mutex<Vec<String>>,
}

impl Log {
    fn reads(&self) -> Vec<String> {
        self.reads.lock().unwrap().clone()
    }
}

impl System for Fake {
    fn candidates(&self) -> Vec<Candidate> {
        self.log.scans.fetch_add(1, SeqCst);
        let face = |family: &str| FaceInfo { family: family.into(), weight: 400, italic: false, width: 5, index: 0 };
        self.fonts.iter().map(|(family, chars, _)| Candidate { face: face(family), path: PathBuf::from(family), coverage: Arc::new(Coverage::of(chars)) }).collect()
    }

    fn languages(&self) -> Vec<String> {
        vec!["en-US".into()]
    }

    fn read(&self, path: &Path) -> Option<Vec<u8>> {
        self.log.opened.fetch_add(1, SeqCst);
        if let Some(gate) = &self.gate {
            gate.lock().unwrap().recv_timeout(Duration::from_secs(60)).unwrap();
        }
        let name = path.to_string_lossy().into_owned();
        self.log.reads.lock().unwrap().push(name.clone());
        assert_ne!(name, "Panics", "on purpose");
        self.fonts.iter().find(|f| f.0 == name).map(|f| f.2.clone()).filter(|b| !b.is_empty())
    }
}

/// TMOP's fonts in a context without a window, on a made-up machine.
struct Bench {
    ctx: egui::Context,
    fonts: SystemFonts,
    log: Arc<Log>,
}

fn families() -> Vec<FontFamily> {
    theme::font_definitions(None).families.into_keys().collect()
}

impl Bench {
    fn new(fonts: Vec<(&'static str, &'static str, Vec<u8>)>) -> Self {
        Self::with(fonts, None, 1 << 30)
    }

    fn with(fonts: Vec<(&'static str, &'static str, Vec<u8>)>, gate: Option<Mutex<mpsc::Receiver<()>>>, max_total: usize) -> Self {
        let log = Arc::new(Log::default());
        Self::on(Fake { fonts, log: log.clone(), gate }, log, max_total)
    }

    fn on(system: impl System + 'static, log: Arc<Log>, max_total: usize) -> Self {
        let ctx = egui::Context::default();
        theme::install_fonts(&ctx, None);
        let (wakes, this) = (log.clone(), Arc::new(std::sync::OnceLock::<SystemFonts>::new()));
        let own = this.clone();
        let fonts = SystemFonts::new(system, max_total, move || {
            wakes.wakes.fetch_add(1, SeqCst);
            wakes.ready.lock().unwrap().extend(own.get().map(|f| f.0.state().changed));
        });
        let _ = this.set(fonts.clone());
        ctx.add_font_provider(Arc::new(fonts.clone()));
        Self { ctx, fonts, log }
    }

    /// One frame, as eframe runs it, with `text` in every font family.
    fn frame(&self, text: &str) {
        self.fonts.apply(&self.ctx);
        self.ctx
            .run_ui(egui::RawInput::default(), |ui| {
                for family in families() {
                    ui.label(egui::RichText::new(text).font(FontId::new(14.0, family)));
                }
            })
            .drop_without_applying_deltas();
    }

    fn settle(&self) {
        self.until(|| !self.fonts.0.state().running);
    }

    fn until(&self, done: impl Fn() -> bool) {
        let end = Instant::now() + Duration::from_secs(60);
        while !done() {
            assert!(Instant::now() < end, "the search does not get on");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    /// Frames with `text` until nothing is looked for any more.
    fn show(&self, text: &str) {
        for _ in 0..3 {
            self.frame(text);
            self.settle();
        }
    }

    /// The families in which `c` is not a box.
    fn shown_in(&self, c: char) -> usize {
        families().into_iter().filter(|f| self.ctx.fonts_mut(|fonts| fonts.has_glyph(&FontId::new(14.0, f.clone()), c))).count()
    }

    fn loaded(&self) -> Vec<String> {
        self.fonts.fonts_for_family(&FontFamily::Proportional).into_iter().map(|f| f.name).collect()
    }
}

/// Rule 218: one search and one read serve every family and every later character of the font.
#[test]
fn a_found_font_serves_every_family() {
    // The file is held back until the frame is over: a family that is first used after the font
    // was found has it at once.
    let (open, gate) = mpsc::channel();
    let b = Bench::with(vec![("Latin", "abc", font("abc")), ("Some Font", "中文", font("中文"))], Some(Mutex::new(gate)), 1 << 30);
    b.frame("中");
    assert_eq!(b.shown_in('中'), 0, "the frame does not wait");
    open.send(()).unwrap();
    b.settle();
    assert_eq!((b.shown_in('中'), b.log.wakes.load(SeqCst)), (0, 1), "a frame is asked for");
    assert_eq!(*b.log.ready.lock().unwrap(), [true], "not before the font is ready for it");
    b.frame("中");
    assert_eq!((b.shown_in('中'), b.shown_in('文')), (families().len(), families().len()));
    b.show("中文");
    assert_eq!((b.log.scans.load(SeqCst), b.log.reads(), b.log.wakes.load(SeqCst)), (1, vec!["Some Font".to_string()], 1));
    assert!(!b.fonts.0.state().changed, "egui starts over once, not in every frame");
    // Another display font makes egui start over: the found font stays, without a search.
    theme::install_fonts(&b.ctx, None);
    b.frame("中");
    assert_eq!((b.shown_in('中'), b.log.scans.load(SeqCst), b.log.reads().len()), (families().len(), 1, 1));
}

/// Rule 219: nothing is read while nothing is missing.
#[test]
fn nothing_is_read_without_a_missing_character() {
    let b = Bench::new(vec![("Some Font", "中\u{e123}", font("中"))]);
    b.show("chrome.exe Größe Ж \u{2192} \u{25cf} 42 %\n\u{200b}\u{e123}");
    assert_eq!((b.log.scans.load(SeqCst), b.log.reads().len(), b.log.wakes.load(SeqCst)), (0, 0, 0));
}

/// Rule 220: without a font the box stays, and the character is looked for once.
#[test]
fn without_a_font_the_box_stays() {
    let b = Bench::new(vec![("Latin", "abc", font("abc"))]);
    for _ in 0..3 {
        b.show("中文");
    }
    assert_eq!((b.shown_in('中'), b.log.scans.load(SeqCst), b.log.reads().len(), b.log.wakes.load(SeqCst)), (0, 1, 0, 0));
    assert!(!b.fonts.0.state().changed);
}

/// Rule 221: files that cannot be used are left out, once, and the next font is taken.
#[test]
fn a_broken_font_is_passed_over() {
    let good = font("中文");
    let cut = good[..good.len() / 3].to_vec();
    let b = Bench::new(vec![
        ("Microsoft YaHei", "中ไ", vec![]),
        ("PingFang SC", "中ไ", b"not a font".to_vec()),
        ("Hiragino Sans GB", "中ไ", cut),
        // Its table promised a character that the file does not have.
        ("Heiti SC", "中ไ", font("abc")),
        ("SimSun", "ไ", font("ไ")),
        ("Zzz", "中", good),
    ]);
    b.show("中");
    assert_eq!((b.shown_in('中'), b.loaded()), (families().len(), vec!["system 5: Zzz".to_string()]));
    assert_eq!(b.log.reads(), ["Microsoft YaHei", "PingFang SC", "Hiragino Sans GB", "Heiti SC", "Zzz"]);
    b.show("中ไ");
    assert_eq!((b.shown_in('ไ'), b.log.reads().len()), (families().len(), 6), "the others are not read again");
}

/// A panic in the search ends the look-up of one character, not of the next one.
#[test]
fn a_panic_does_not_end_the_search() {
    let b = Bench::new(vec![("Panics", "中", vec![]), ("Good", "ไ", font("ไ"))]);
    b.show("中");
    b.show("中ไ");
    assert_eq!((b.shown_in('中'), b.shown_in('ไ')), (0, families().len()));
}

/// A font that has the character without a picture would show nothing at all: worse than a box.
#[test]
fn a_font_without_the_picture_is_not_taken() {
    let blank = || rebuilt(&[(b"cmap", cmap_of("中\u{3000}", ' '))]);
    let b = Bench::new(vec![("Microsoft YaHei", "中\u{3000}", blank()), ("Zzz", "中", font("中"))]);
    b.show("中");
    assert_eq!(b.loaded(), ["system 1: Zzz"]);
    // It stays in the choice for others: a space needs no picture.
    b.show("\u{3000}");
    assert_eq!((b.loaded().len(), b.shown_in('\u{3000}')), (2, families().len()));
    assert_eq!(b.loaded()[0], "system 0: Microsoft YaHei", "Chinese fonts in the order of the languages, not of the search");
}

/// Rule 222: at most six files for one character, and no more memory than allowed.
#[test]
fn tries_and_memory_are_limited() {
    let bad = |name| (name, "中", b"bad".to_vec());
    let b = Bench::new(vec![bad("A"), bad("B"), bad("C"), bad("D"), bad("E"), bad("F"), ("G", "中", font("中"))]);
    b.show("中");
    assert_eq!((b.shown_in('中'), b.log.reads().len()), (0, MAX_TRIES));

    let (one, two) = (font("中"), font("ไ"));
    let room = one.len() + two.len();
    let load = |max: usize| {
        let b = Bench::with(vec![("One", "中", one.clone()), ("Two", "ไ", two.clone())], None, max);
        b.show("中");
        b.show("中ไ");
        b.loaded().len()
    };
    assert_eq!((load(room), load(room - 1)), (2, 1));

    let many: Vec<char> = ('\u{4e00}'..).take(MAX_FONTS + 1).collect();
    let names: [&'static str; MAX_FONTS + 1] = ["a", "b", "c", "d", "e", "f", "g", "h", "i", "j", "k", "l", "m"];
    let texts: Vec<&'static str> = many.iter().map(|c| &*Box::leak(c.to_string().into_boxed_str())).collect();
    let b = Bench::new(names.iter().zip(&texts).map(|(n, t)| (*n, *t, font(t))).collect());
    b.show(&many.iter().collect::<String>());
    assert_eq!(b.loaded().len(), MAX_FONTS);
}

/// Fonts in one file, as a collection.
fn collection(fonts: &[Vec<u8>]) -> Vec<u8> {
    let mut out = b"ttcf\0\x01\0\0".to_vec();
    out.extend((fonts.len() as u32).to_be_bytes());
    let mut at = 12 + 4 * fonts.len();
    for f in fonts {
        out.extend((at as u32).to_be_bytes());
        at += f.len();
    }
    for f in fonts {
        let (base, mut f) = (out.len() as u32, f.clone());
        for r in (0..f[5] as usize).map(|i| 12 + 16 * i + 8) {
            let at = u32::from_be_bytes(f[r..r + 4].try_into().unwrap()) + base;
            f[r..r + 4].copy_from_slice(&at.to_be_bytes());
        }
        out.extend(f);
    }
    out
}

/// Real files in a folder of the test's own: the face of a collection that has the character is
/// the one egui gets, and a file over the limit is neither offered nor read.
#[test]
fn a_face_in_a_collection_and_the_limit_of_a_file() {
    let dir = TempDir::new("fallback-ttc");
    let file = collection(&[font("abc"), font("中")]);
    let path = dir.join("two.ttc");
    std::fs::write(&path, &file).unwrap();
    let bench = |max_file: usize| {
        let dirs = vec![dir.to_path_buf()];
        Bench::on(Installed { dirs: Box::new(move || dirs.clone()), max_file: max_file as u64 }, Arc::default(), 1 << 30)
    };
    let b = bench(file.len());
    b.show("中");
    assert_eq!((b.shown_in('中'), b.loaded().len()), (families().len(), 1));
    assert_eq!(b.fonts.0.state().loaded[0].data.index, 1);
    let b = bench(file.len() - 1);
    b.show("中");
    assert_eq!((b.shown_in('中'), b.loaded().len()), (0, 0));
    assert_eq!(b.fonts.0.system.read(&path), None);
    assert!(b.fonts.0.system.candidates().is_empty());
}

/// Rule 222: the limits of the program itself. Nothing is read here.
#[test]
fn the_limits_of_the_program() {
    let ctx = egui::Context::default();
    assert_eq!((SystemFonts::install(&ctx).0.max_total, Installed::default().max_file), (128 << 20, 64 << 20));
}

/// A collection that is broken in every face costs one of the tries, not all of them.
#[test]
fn a_broken_collection_is_read_once() {
    let mut fonts = vec![("Bad", "中", b"bad".to_vec()); 8];
    fonts.push(("Good", "中", font("中")));
    let b = Bench::new(fonts);
    b.show("中");
    assert_eq!((b.shown_in('中'), b.log.reads()), (families().len(), vec!["Bad".to_string(), "Good".to_string()]));
}

/// Rule 221: units per em that OpenType does not allow, and a glyph that is far too large, are
/// refused before anything is drawn at the size of the window. Inter's A is about 1,500 units wide.
#[test]
fn oversized_glyphs_are_refused() {
    let head = {
        let b = theme::INTER;
        let r = (0..b[5] as usize).map(|i| 12 + 16 * i).find(|r| &b[*r..r + 4] == b"head").unwrap();
        let at = u32::from_be_bytes(b[r + 8..r + 12].try_into().unwrap()) as usize;
        b[at..at + 54].to_vec()
    };
    let with = |units: u16| {
        let mut head = head.clone();
        head[18..20].copy_from_slice(&units.to_be_bytes());
        prepare("u", rebuilt(&[(b"cmap", cmap_of("中", 'A')), (b"head", head)]), 0, '中')
    };
    for units in [15, 16, 32, 16385] {
        assert_eq!(with(units), Trial::Unusable, "{units}");
    }
    for units in [256, 1000, 2048, 16384] {
        assert!(matches!(with(units), Trial::Draws(_)), "{units}");
    }
}

/// Rule 219: frames go on while a file is read.
#[test]
fn a_slow_disk_does_not_hold_a_frame() {
    let (open, gate) = mpsc::channel();
    let b = Bench::with(vec![("Slow", "中文", font("中文"))], Some(Mutex::new(gate)), 1 << 30);
    b.frame("中");
    // The others are asked for while the file is read.
    b.until(|| b.log.opened.load(SeqCst) == 1);
    b.frame("中文");
    b.frame("文ไ");
    assert!(b.fonts.0.state().running && b.log.reads().is_empty());
    open.send(()).unwrap();
    b.settle();
    assert_eq!(b.log.wakes.load(SeqCst), 1, "one start for the font, not one for each character");
    b.frame("中文");
    assert_eq!((b.shown_in('中'), b.shown_in('文'), b.log.reads().len()), (families().len(), families().len(), 1));
}

/// A variable font that starts at its thinnest is used at regular weight.
#[test]
fn a_variable_font_is_regular() {
    let fvar = |min: i32, default: i32, max: i32| -> Vec<u8> {
        let head: Vec<u8> = [1u16, 0, 16, 2, 1, 20, 0, 8].iter().flat_map(|v| v.to_be_bytes()).collect();
        let axis = b"wght".iter().copied().chain([min, default, max].into_iter().flat_map(|v| (v << 16).to_be_bytes())).chain([0, 0, 1, 0]);
        head.into_iter().chain(axis).collect()
    };
    let weight = |fvar| match prepare("v", rebuilt(&[(b"cmap", cmap_of("中", 'A')), (b"fvar", fvar)]), 0, '中') {
        Trial::Draws(data) => data.tweak.coords.as_ref().first().map(|c| c.1),
        other => panic!("{other:?}"),
    };
    assert_eq!((weight(fvar(100, 100, 900)), weight(fvar(100, 100, 300)), weight(fvar(500, 600, 900))), (Some(400.0), Some(300.0), Some(500.0)));
    let Trial::Draws(plain) = prepare("p", font("中"), 0, '中') else { panic!() };
    assert!(plain.tweak.coords.as_ref().is_empty());
}

/// Files on a disk: the characters come from the file, one that is too large is not opened, and
/// one that grows while it is read is not taken.
#[test]
fn reads_font_files_up_to_the_limit() {
    let dir = TempDir::new("fallback-fonts");
    let bytes = font("中文");
    std::fs::write(dir.join("a.ttf"), &bytes).unwrap();
    std::fs::write(dir.join("b.ttf"), b"\0\x01\0\0junk").unwrap();
    let dirs = [dir.to_path_buf()];
    let size = bytes.len() as u64;
    let found = scan(&dirs, size, 1000);
    assert_eq!(found.len(), 1);
    assert!(found[0].coverage.has('中') && !found[0].coverage.has('A') && !found[0].face.family.is_empty());
    assert!(scan(&dirs, size - 1, 1000).is_empty() && scan(&dirs, size, 0).is_empty());
    let path = &found[0].path;
    assert_eq!(read_file(path, size).map(|b| b == bytes), Some(true));
    assert_eq!(read_file(path, size - 1), None);
    assert_eq!(read_file(&dir.join("missing.ttf"), size), None);
    // The ranges are counted over all files. These two characters are two ranges.
    std::fs::write(dir.join("c.ttf"), &bytes).unwrap();
    assert_eq!([4, 3, 2, 1].map(|left| scan(&dirs, size, left).len()), [2, 1, 1, 0]);
    let read = |len, max| read_whole(&bytes[..], len, max).map(|b| b.len() as u64);
    assert_eq!((read(size, size), read(10, size), read(10, size - 1), read(u64::MAX, size)), (Some(size), Some(size), None, None));
}

/// The machine of `Fake` is English, so Simplified goes first; here it is Japanese.
struct Japanese(Fake);

impl System for Japanese {
    fn candidates(&self) -> Vec<Candidate> {
        self.0.candidates()
    }

    fn languages(&self) -> Vec<String> {
        vec!["ja-JP".into()]
    }

    fn read(&self, path: &Path) -> Option<Vec<u8>> {
        self.0.read(path)
    }
}

/// #398: TMOP in Chinese takes the font for it before that of the system's language, also when the language changes while it runs.
#[test]
fn the_language_of_tmop_goes_before_that_of_the_system() {
    let han = "\u{8bbe}\u{7f6e}";
    let bench = || {
        let log = Arc::new(Log::default());
        let fonts = vec![("Yu Gothic UI", han, font(han)), ("Microsoft YaHei", han, font(han))];
        Bench::on(Japanese(Fake { fonts, log: log.clone(), gate: None }), log, 1 << 30)
    };
    let b = bench();
    b.show(han);
    assert_eq!(b.loaded(), ["system 0: Yu Gothic UI"]);
    b.fonts.prefer(Some("zh-CN"));
    b.show(han);
    assert_eq!(b.loaded(), ["system 1: Microsoft YaHei"], "the other one is gone, so a page is never from both");
    b.fonts.prefer(Some("zh-CN"));
    b.show(han);
    assert_eq!(b.log.reads().len(), 2, "the same language again reads nothing");
    b.fonts.prefer(None);
    b.show(han);
    assert_eq!(b.loaded(), ["system 0: Yu Gothic UI"]);
    // Where the order stays as it is, nothing is read again.
    let b = Bench::new(vec![("Microsoft YaHei", han, font(han))]);
    b.show(han);
    b.fonts.prefer(Some("zh-CN"));
    b.show(han);
    assert_eq!(b.log.reads().len(), 1);
}

/// #398: a start in Chinese has its font in the first frame, and a machine without one is known before it.
#[test]
fn a_start_in_chinese() {
    let long = Duration::from_secs(60);
    let b = Bench::new(vec![("Microsoft YaHei", "\u{8bbe}", font("\u{8bbe}"))]);
    b.fonts.find_chinese(long);
    assert_eq!((b.loaded(), b.fonts.no_chinese()), (vec!["system 0: Microsoft YaHei".to_string()], false));
    let b = Bench::new(vec![("Nobody Knows", "abc", font("abc"))]);
    assert!(!b.fonts.no_chinese(), "nothing was looked for");
    b.fonts.find_chinese(long);
    assert!(b.fonts.no_chinese());
}

/// Damage at any place of a font file: never a panic that leaves the search, whatever comes out.
#[test]
fn damaged_files_do_not_get_through() {
    let whole = font("中");
    for i in 0..60usize {
        let mut b = whole.clone();
        // The directory first, then the tables.
        let at = if i < 40 { 4 + i * 7 } else { (i * 7919 * 131) % whole.len() };
        for x in b.iter_mut().skip(at).take(4) {
            *x = 0xFF;
        }
        let _ = catch_unwind(AssertUnwindSafe(|| prepare("d", b, 0, '中')));
    }
    assert_eq!(prepare("i", whole, 7, '中'), Trial::Unusable, "a face the file does not have");
}

/// What this machine would choose: run by hand with `--ignored --nocapture`. Prints file names only.
#[test]
#[ignore = "reads the fonts of this machine"]
fn what_this_machine_chooses() {
    let start = Instant::now();
    let installed = Installed::default();
    let faces = installed.candidates();
    let ranges: usize = faces.iter().map(|f| f.coverage.ranges()).sum();
    println!("{} faces in {:?}, {ranges} ranges", faces.len(), start.elapsed());
    let order = fallback::han_order(&crate::platform::languages::preferred());
    println!("order {order:?}");
    for c in "中语語の한ไทअעع→😀𠀀ဗកሀ\u{fffff}".chars() {
        let Some(i) = fallback::choose(c, &faces, &order, |_| false) else {
            println!("{c} U+{:04X}: none", c as u32);
            continue;
        };
        let f = &faces[i];
        let start = Instant::now();
        let bytes = installed.read(&f.path).unwrap();
        let (len, read) = (bytes.len(), start.elapsed());
        let start = Instant::now();
        let trial = prepare("x", bytes, f.face.index, c);
        let result = match trial {
            Trial::Draws(_) => "draws",
            Trial::NoPicture => "no picture",
            Trial::Unusable => "unusable",
        };
        println!("{c} U+{:04X}: {} face {} ({} KB, read {read:?}, tried {:?}): {result}", c as u32, f.path.file_name().unwrap().to_string_lossy(), f.face.index, len / 1024, start.elapsed());
    }
    // The whole way, as in the window: how long the frames take, and how long the box stays.
    let ctx = egui::Context::default();
    theme::install_fonts(&ctx, None);
    let fonts = SystemFonts::install(&ctx);
    let b = Bench { ctx, fonts, log: Arc::default() };
    b.frame("chrome.exe");
    let timed = |what: &str, text: &str| {
        let start = Instant::now();
        b.frame(text);
        println!("{what}: {:?}", start.elapsed());
    };
    for text in ["中文名称.exe", "プロセス名", "프로세스", "โปรแกรม", "नाम"] {
        timed("frame with what the fonts have", "chrome.exe 1234");
        let start = Instant::now();
        timed("frame with a missing character", text);
        b.settle();
        println!("found after {:?}", start.elapsed());
        timed("first frame with it", text);
        timed("next frame", text);
        b.show(text);
        println!("{text}: {} of {} characters; fonts {:?}", text.chars().filter(|c| b.shown_in(*c) > 0).count(), text.chars().count(), b.loaded());
    }
    println!("{} KB of font files in memory", b.fonts.0.state().loaded.iter().map(|l| l.data.bytes().len()).sum::<usize>() / 1024);
}
