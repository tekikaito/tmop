//! `--screenshot=<file.png>`: the window renders its own frames to PNG files (maintainers use it for
//! the README images). Nothing is captured from the desktop, the window may sit behind others.
//!
//! The run uses a private settings folder ([`private_home`]; without `--shot-home=` each run uses a
//! folder of its own and removes it at the end) and neutral host and user names in the
//! header, waits `--wait=<seconds>` (default 25) so the graphs have history, then writes
//! `--frames=<n>` PNGs `--every=<ms>` apart and exits. One frame goes to the file as given; several
//! to `name-0001.png`, `name-0002.png`, ...

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::platform::transparency::Corners;

/// What `--screenshot=` asked for.
#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    pub path: PathBuf,
    pub frames: u32,
    pub every: Duration,
    pub wait: Duration,
    /// The id of a built-in palette ([`crate::palette::built_in`]).
    pub theme: String,
    /// `--shot-home=`, the caller's folder for settings; `None` for one of the run's own.
    pub home: Option<PathBuf>,
}

impl Plan {
    /// `None` without `--screenshot=`; an error for a value that does not parse.
    pub fn parse(args: &[String]) -> Result<Option<Plan>, String> {
        let value = |name: &str| args.iter().find_map(|a| a.strip_prefix(name).map(str::to_string));
        let Some(path) = value("--screenshot=") else { return Ok(None) };
        if path.trim().is_empty() {
            return Err("--screenshot= needs a file name".into());
        }
        let number = |name: &str, default: u64| match value(name) {
            None => Ok(default),
            Some(v) => v.trim().parse::<u64>().map_err(|_| format!("{name} needs a whole number, not {v:?}")),
        };
        let theme = value("--theme=").unwrap_or_else(|| "dark".into());
        let ids: Vec<String> = crate::palette::built_in().into_iter().map(|p| p.id).collect();
        if !ids.contains(&theme) {
            return Err(format!("--theme= is one of {}, not {theme:?}", ids.join(", ")));
        }
        let frames = number("--frames=", 1)?.clamp(1, 10_000) as u32;
        Ok(Some(Plan {
            path: PathBuf::from(path),
            frames,
            every: Duration::from_millis(number("--every=", 1000)?.max(100)),
            wait: Duration::from_secs(number("--wait=", 25)?),
            theme,
            home: value("--shot-home=").map(PathBuf::from),
        }))
    }

    /// The file of frame `n` (0-based).
    pub fn frame_path(&self, n: u32) -> PathBuf {
        if self.frames == 1 {
            return self.path.clone();
        }
        let stem = self.path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        self.path.with_file_name(format!("{stem}-{:04}.png", n + 1))
    }
}

/// The folder a screenshot run keeps its settings and data in.
#[derive(Clone, Debug, PartialEq)]
pub struct Home {
    pub dir: PathBuf,
    /// TMOP made it for this run and removes it at the end. Never true for `--shot-home=`.
    pub owned: bool,
}

/// Which folder a run uses: `--shot-home=` as given, else `tmop-screenshot-<pid>-<n>` in `temp`.
pub fn choose_home(plan: &Plan, temp: &Path, pid: u32, n: u32) -> Home {
    match &plan.home {
        Some(dir) => Home { dir: dir.clone(), owned: false },
        None => Home { dir: temp.join(format!("tmop-screenshot-{pid}-{n}")), owned: true },
    }
}

/// Holds the run's [`Home`] until the run ends: dropping it removes an owned folder with all it
/// holds, and leaves any other alone.
#[derive(Debug)]
#[must_use = "dropping it removes the folder"]
pub struct HomeGuard(Home);

impl HomeGuard {
    /// Creates the folder. An owned one is always new: a name already taken (left by an earlier
    /// process with the same id) is passed over, never reused. A folder that cannot be created is
    /// not owned, so nothing is removed later.
    pub fn create(plan: &Plan, temp: &Path, pid: u32) -> Self {
        let mut n = 0;
        loop {
            let mut home = choose_home(plan, temp, pid, n);
            if !home.owned {
                let _ = std::fs::create_dir_all(&home.dir);
                return Self(home);
            }
            let _ = std::fs::create_dir_all(temp);
            match std::fs::create_dir(&home.dir) {
                Ok(()) => return Self(home),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists && n < u32::MAX => n += 1,
                Err(e) => {
                    eprintln!("TMOP: cannot create {}: {e}", home.dir.display());
                    home.owned = false;
                    return Self(home);
                }
            }
        }
    }

    pub fn dir(&self) -> &Path {
        &self.0.dir
    }
}

impl Drop for HomeGuard {
    fn drop(&mut self) {
        if !self.0.owned {
            return;
        }
        // A few tries: on Windows a scanner or an ending thread can hold a file for a moment.
        for attempt in 1.. {
            match std::fs::remove_dir_all(&self.0.dir) {
                Ok(()) => return,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
                Err(e) if attempt == 5 => {
                    // Not eprintln!: it panics when stderr is gone.
                    let _ = writeln!(std::io::stderr(), "TMOP: cannot remove {}: {e}", self.0.dir.display());
                    return;
                }
                Err(_) => std::thread::sleep(Duration::from_millis(50)),
            }
        }
    }
}

/// Points settings, data and cache at a folder of their own so the run neither reads nor changes the
/// user's settings, and the Settings page shows no profile path. Call before anything reads them,
/// and keep the returned guard until the run has ended. `std::process::exit` skips destructors:
/// drop the guard before it.
pub fn private_home(plan: &Plan) -> HomeGuard {
    let home = HomeGuard::create(plan, &std::env::temp_dir(), std::process::id());
    let dir = home.dir();
    #[cfg(windows)]
    std::env::set_var("LOCALAPPDATA", dir);
    #[cfg(target_os = "linux")]
    {
        std::env::set_var("XDG_CONFIG_HOME", dir.join("config"));
        std::env::set_var("XDG_DATA_HOME", dir.join("data"));
    }
    #[cfg(target_os = "macos")]
    std::env::set_var("HOME", dir);
    home
}

/// Names shown in the header in place of the machine's own.
pub const MACHINE: &str = "DESKTOP \u{b7} user";

/// A run in progress: asks for a frame when it is due, writes it, closes the window after the last.
pub struct Run {
    plan: Plan,
    started: Instant,
    next_at: Instant,
    taken: u32,
    waiting: bool,
    inbox: Arc<Mutex<Option<Arc<eframe::egui::ColorImage>>>>,
    /// A `--popout` run: the corners the popout drew with. The PNGs keep the framebuffer's alpha
    /// and each frame's corners are checked against them ([`check_popout`]).
    popout: Option<Corners>,
    /// A main window run: the background opacity it draws with, percent (#291); each frame's
    /// background alpha is checked against it ([`check_background`]).
    background: Option<u32>,
}

impl Run {
    pub fn new(plan: Plan) -> Self {
        let now = Instant::now();
        Self { next_at: now + plan.wait, plan, started: now, taken: 0, waiting: false, inbox: Default::default(), popout: None, background: None }
    }

    /// Makes this a run of the `--popout` window drawn with `corners`.
    pub fn popout(mut self, corners: Corners) -> Self {
        self.popout = Some(corners);
        self
    }

    /// Makes this a run of the main window whose background is drawn at `opacity` percent.
    pub fn background(mut self, opacity: u32) -> Self {
        self.background = Some(opacity);
        self
    }

    /// Called once per frame: collects an arrived screenshot, asks for the next one when due.
    pub fn step(&mut self, ctx: &eframe::egui::Context) {
        use eframe::egui::ViewportCommand;
        let arrived = self.inbox.lock().ok().and_then(|mut g| g.take());
        if let Some(image) = arrived {
            self.waiting = false;
            let path = self.plan.frame_path(self.taken);
            if let Some(corners) = self.popout {
                match check_popout(&image, corners) {
                    Ok(what) => eprintln!("TMOP: popout check ok: {what}"),
                    Err(what) => eprintln!("TMOP: popout check FAILED: {what}"),
                }
            }
            if let Some(opacity) = self.background {
                match check_background(&image, opacity) {
                    Ok(what) => eprintln!("TMOP: background check ok: {what}"),
                    Err(what) => eprintln!("TMOP: background check FAILED: {what}"),
                }
            }
            match write_png(&path, &image, self.popout.is_some()) {
                Ok(()) => eprintln!("TMOP: wrote {} ({}x{})", path.display(), image.width(), image.height()),
                Err(e) => {
                    eprintln!("TMOP: cannot write {}: {e}", path.display());
                    ctx.send_viewport_cmd(ViewportCommand::Close);
                    return;
                }
            }
            self.taken += 1;
            // Frames are spaced from the previous request, not from when the file was written.
            self.next_at += self.plan.every;
            if self.taken >= self.plan.frames {
                ctx.send_viewport_cmd(ViewportCommand::Close);
                return;
            }
        }
        if !self.waiting && Instant::now() >= self.next_at {
            self.waiting = true;
            let inbox = Arc::clone(&self.inbox);
            let repaint = ctx.clone();
            ctx.request_screenshot(move |image| {
                if let Ok(mut g) = inbox.lock() {
                    *g = Some(image);
                }
                repaint.request_repaint();
            });
        }
        // Frames are due on a clock, not on input.
        ctx.request_repaint_after(Duration::from_millis(50));
        // A frame that never arrives must not leave a window open for good.
        if self.started.elapsed() > self.plan.wait + self.plan.every * (self.plan.frames + 1) + Duration::from_secs(60) {
            eprintln!("TMOP: no screenshot arrived, giving up");
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
    }
}

/// Checks a frame of the `--popout` window against the `corners` it was drawn with (#166): the
/// four outermost corner pixels are transparent (alpha 0) for [`Corners::Rounded`], opaque and
/// not black for [`Corners::Square`]; the centre pixel is opaque either way. Returns the pixel
/// values found (as `r,g,b,a`, alpha premultiplied as read from the framebuffer).
pub fn check_popout(image: &eframe::egui::ColorImage, corners: Corners) -> Result<String, String> {
    let (w, h) = (image.width(), image.height());
    if w < 2 || h < 2 {
        return Err(format!("{w}x{h} image"));
    }
    let px = |x: usize, y: usize| image.pixels()[y * w + x];
    let rgba = |c: eframe::egui::Color32| format!("{},{},{},{}", c.r(), c.g(), c.b(), c.a());
    let edges = [px(0, 0), px(w - 1, 0), px(0, h - 1), px(w - 1, h - 1)];
    let centre = px(w / 2, h / 2);
    let what = format!("{corners:?}, {w}x{h}, corners {}, centre {}", edges.iter().map(|c| rgba(*c)).collect::<Vec<_>>().join(" "), rgba(centre));
    let corners_ok = match corners {
        Corners::Rounded => edges.iter().all(|c| c.a() == 0),
        Corners::Square => edges.iter().all(|c| c.a() == 255 && (c.r(), c.g(), c.b()) != (0, 0, 0)),
    };
    if corners_ok && centre.a() == 255 {
        Ok(what)
    } else {
        Err(what)
    }
}

/// Checks a frame of the main window against the background `opacity` (percent) it was drawn
/// with (#291): the alpha of a background pixel (in the central panel's right margin, halfway
/// down, where no page draws) is that opacity of 255, within 2. A framebuffer without alpha bits
/// reads 255 there, so at 100 % this passes on any window, and below 100 % only where the
/// window's surface really has the alpha. Returns the pixel found (`r,g,b,a`, premultiplied).
pub fn check_background(image: &eframe::egui::ColorImage, opacity: u32) -> Result<String, String> {
    let (w, h) = (image.width(), image.height());
    if w < 40 || h < 2 {
        return Err(format!("{w}x{h} image"));
    }
    let c = image.pixels()[(h / 2) * w + (w - 16)];
    let expected = (opacity.min(100) as f32 * 2.55).round() as i32;
    let what = format!("{opacity} %, {w}x{h}, pixel ({},{}) {},{},{},{}, alpha expected {expected}", w - 16, h / 2, c.r(), c.g(), c.b(), c.a());
    if (c.a() as i32 - expected).abs() <= 2 {
        Ok(what)
    } else {
        Err(what)
    }
}

/// Writes `image` as an RGBA PNG: opaque, or with the framebuffer's alpha (`keep_alpha`,
/// converted from premultiplied to the straight alpha PNG stores).
pub fn write_png(path: &Path, image: &eframe::egui::ColorImage, keep_alpha: bool) -> Result<(), String> {
    let (w, h) = (image.width(), image.height());
    let mut data = Vec::with_capacity(w * h * 4);
    for p in image.pixels() {
        if keep_alpha {
            data.extend_from_slice(&p.to_srgba_unmultiplied());
        } else {
            data.extend_from_slice(&[p.r(), p.g(), p.b(), 255]);
        }
    }
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let file = std::fs::File::create(path).map_err(|e| e.to_string())?;
    let mut enc = png::Encoder::new(std::io::BufWriter::new(file), w as u32, h as u32);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.set_compression(png::Compression::High);
    enc.write_header().and_then(|mut w| w.write_image_data(&data)).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn no_flag_no_plan() {
        assert_eq!(Plan::parse(&args(&["--page=summary"])), Ok(None));
    }

    #[test]
    fn defaults() {
        let p = Plan::parse(&args(&["--screenshot=a.png"])).unwrap().unwrap();
        assert_eq!((p.frames, p.wait, p.theme.as_str()), (1, Duration::from_secs(25), "dark"));
        assert_eq!(p.frame_path(0), PathBuf::from("a.png"));
    }

    #[test]
    fn frames_are_numbered() {
        let p = Plan::parse(&args(&["--screenshot=out/perf.png", "--frames=3", "--every=500", "--theme=light"])).unwrap().unwrap();
        assert_eq!((p.every, p.theme.as_str()), (Duration::from_millis(500), "light"));
        assert_eq!(p.frame_path(1), PathBuf::from("out/perf-0002.png"));
    }

    fn plan(extra: &[&str]) -> Plan {
        let mut list = vec!["--screenshot=a.png"];
        list.extend_from_slice(extra);
        Plan::parse(&args(&list)).unwrap().unwrap()
    }

    #[test]
    fn without_shot_home_each_run_owns_its_own_folder() {
        let temp = Path::new("tmp");
        let a = choose_home(&plan(&[]), temp, 42, 0);
        assert_eq!(a, Home { dir: temp.join("tmop-screenshot-42-0"), owned: true });
        assert_ne!(a.dir, choose_home(&plan(&[]), temp, 43, 0).dir, "another process");
        assert_ne!(a.dir, choose_home(&plan(&[]), temp, 42, 1).dir, "the same process id again");
    }

    #[test]
    fn shot_home_is_the_callers() {
        let home = choose_home(&plan(&["--shot-home=mine"]), Path::new("tmp"), 42, 0);
        assert_eq!(home, Home { dir: PathBuf::from("mine"), owned: false });
    }

    #[test]
    fn an_owned_folder_is_new_and_goes_with_its_content() {
        let tmp = crate::testenv::TempDir::new("shot-owned");
        // Left by an earlier process with the same id.
        let old = tmp.join("tmop-screenshot-7-0");
        std::fs::create_dir(&old).unwrap();
        std::fs::write(old.join("settings.json"), b"old").unwrap();
        let (a, b) = (HomeGuard::create(&plan(&[]), &tmp, 7), HomeGuard::create(&plan(&[]), &tmp, 7));
        assert!(a.dir() != old && b.dir() != old && a.dir() != b.dir());
        std::fs::create_dir_all(a.dir().join("TMOP")).unwrap();
        std::fs::write(a.dir().join("TMOP").join("settings.json"), b"{}").unwrap();
        let (a_dir, b_dir) = (a.dir().to_path_buf(), b.dir().to_path_buf());
        drop(a);
        assert!(!a_dir.exists() && b_dir.is_dir());
        drop(b);
        assert!(!b_dir.exists());
        assert_eq!(std::fs::read(old.join("settings.json")).unwrap(), b"old");
        assert!(tmp.is_dir(), "the parent stays");
    }

    #[test]
    fn a_shot_home_is_never_removed() {
        let tmp = crate::testenv::TempDir::new("shot-given");
        let mine = tmp.join("mine");
        let flag = format!("--shot-home={}", mine.display());
        let home = HomeGuard::create(&plan(&[&flag]), &tmp.join("temp"), 7);
        assert_eq!(home.dir(), mine);
        std::fs::write(mine.join("f"), b"x").unwrap();
        drop(home);
        assert!(mine.join("f").is_file());
    }

    #[test]
    fn a_folder_that_cannot_be_created_is_not_removed() {
        let tmp = crate::testenv::TempDir::new("shot-nocreate");
        // A file where the temp folder should be.
        let temp = tmp.join("file");
        std::fs::write(&temp, b"x").unwrap();
        drop(HomeGuard::create(&plan(&[]), &temp, 7));
        assert_eq!(std::fs::read(&temp).unwrap(), b"x");
    }

    #[test]
    fn every_built_in_palette_can_be_shot() {
        for p in crate::palette::built_in() {
            let plan = Plan::parse(&args(&["--screenshot=a.png", &format!("--theme={}", p.id)])).unwrap().unwrap();
            assert_eq!(plan.theme, p.id);
        }
    }

    #[test]
    fn bad_values_are_errors() {
        assert!(Plan::parse(&args(&["--screenshot=a.png", "--frames=x"])).is_err());
        let err = Plan::parse(&args(&["--screenshot=a.png", "--theme=blue"])).unwrap_err();
        assert_eq!(err, "--theme= is one of dark, light, high-contrast, nord, solarized-light, classic-dark, classic-light, unicorn, starry-night, cherry-blossom, dragon, deep-space, neon-city, mountains, forest, ocean, not \"blue\"");
        assert!(Plan::parse(&args(&["--screenshot="])).is_err());
    }

    #[test]
    fn png_round_trip() {
        let tmp = crate::testenv::TempDir::new("shot-test");
        let dir = tmp.join("shot");
        let path = dir.join("x.png");
        let img = eframe::egui::ColorImage::filled([3, 2], eframe::egui::Color32::from_rgb(1, 2, 3));
        write_png(&path, &img, false).unwrap();
        let dec = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(&path).unwrap()));
        let reader = dec.read_info().unwrap();
        assert_eq!((reader.info().width, reader.info().height), (3, 2));
    }

    fn first_pixel(img: &eframe::egui::ColorImage, keep_alpha: bool) -> Vec<u8> {
        let tmp = crate::testenv::TempDir::new(&format!("shot-alpha-{keep_alpha}"));
        let dir = tmp.join("shot");
        let path = dir.join("x.png");
        write_png(&path, img, keep_alpha).unwrap();
        let mut reader = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(&path).unwrap())).read_info().unwrap();
        let mut buf = vec![0; reader.output_buffer_size().unwrap()];
        reader.next_frame(&mut buf).unwrap();
        buf[..4].to_vec()
    }

    #[test]
    fn png_keeps_alpha_when_asked() {
        use eframe::egui::Color32;
        let clear = eframe::egui::ColorImage::filled([2, 2], Color32::TRANSPARENT);
        assert_eq!(first_pixel(&clear, true), [0, 0, 0, 0]);
        assert_eq!(first_pixel(&clear, false), [0, 0, 0, 255], "the README images stay opaque");
        let half = eframe::egui::ColorImage::filled([2, 2], Color32::from_rgba_premultiplied(100, 50, 0, 128));
        let p = first_pixel(&half, true);
        assert_eq!(p[3], 128);
        assert!((198..=200).contains(&p[0]), "unpremultiplied: {p:?}");
    }

    /// A 40x30 frame: `inside` everywhere but the four corner pixels, which are `corner`.
    fn frame(inside: eframe::egui::Color32, corner: eframe::egui::Color32) -> eframe::egui::ColorImage {
        let mut img = eframe::egui::ColorImage::filled([40, 30], inside);
        for (x, y) in [(0, 0), (39, 0), (0, 29), (39, 29)] {
            img.pixels_mut()[y * 40 + x] = corner;
        }
        img
    }

    #[test]
    fn background_alpha_is_checked() {
        use eframe::egui::{Color32, ColorImage};
        let body = Color32::from_rgb(11, 15, 28);
        assert!(check_background(&ColorImage::filled([200, 100], body), 100).is_ok());
        let sixty = Color32::from_rgba_premultiplied(7, 9, 17, 153);
        assert!(check_background(&ColorImage::filled([200, 100], sixty), 60).is_ok());
        assert!(check_background(&ColorImage::filled([200, 100], sixty), 100).is_err(), "see-through at 100 %");
        // Within 2 of 153 passes, 3 off does not (a lenient check would hide a wrong alpha).
        let alpha = |a: u8| ColorImage::filled([200, 100], Color32::from_rgba_premultiplied(4, 6, 11, a));
        assert!(check_background(&alpha(155), 60).is_ok() && check_background(&alpha(151), 60).is_ok());
        assert!(check_background(&alpha(156), 60).is_err() && check_background(&alpha(150), 60).is_err());
        assert!(check_background(&alpha(250), 100).is_err());
        let opaque = check_background(&ColorImage::filled([200, 100], body), 60).unwrap_err();
        assert!(opaque.contains("expected 153"), "{opaque}");
        // Only the pixel in the right margin counts: a card elsewhere does not.
        let mut img = ColorImage::filled([200, 100], sixty);
        img.pixels_mut()[50 * 200 + 20] = body;
        assert!(check_background(&img, 60).is_ok());
        img.pixels_mut()[50 * 200 + 184] = body;
        assert!(check_background(&img, 60).is_err());
        assert!(check_background(&ColorImage::filled([10, 10], body), 100).is_err());
    }

    #[test]
    fn popout_corners_are_checked() {
        use eframe::egui::Color32;
        let body = Color32::from_rgb(14, 17, 30);
        assert!(check_popout(&frame(body, Color32::TRANSPARENT), Corners::Rounded).is_ok());
        let black = check_popout(&frame(body, Color32::BLACK), Corners::Rounded).unwrap_err();
        assert!(black.contains("0,0,0,255"), "{black}");
        assert!(check_popout(&frame(body, body), Corners::Square).is_ok());
        assert!(check_popout(&frame(body, Color32::BLACK), Corners::Square).is_err(), "opaque black is the fault itself");
        assert!(check_popout(&frame(body, Color32::TRANSPARENT), Corners::Square).is_err());
        assert!(check_popout(&frame(Color32::TRANSPARENT, Color32::TRANSPARENT), Corners::Rounded).is_err(), "nothing drawn");
        assert!(check_popout(&eframe::egui::ColorImage::filled([1, 1], body), Corners::Square).is_err());
    }
}
