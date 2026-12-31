//! The compact mode in the real app, without a window (#441): the page at its sizes, themes and
//! scales with readings that are there, missing or long, its dialogs in the smallest window, and
//! the ways into it and out of it. The page, its dialogs and the header are also looked at in German. The readings and the processes are made up; every dialog is
//! answered with "Cancel".
//!
//! One test in a file of its own: it points this process at a scratch folder, a Docker host
//! nobody listens on and a pipe name of its own, before the app reads any of them.

use eframe::egui::{self, pos2, vec2, Event, Key, Pos2, Rect, Shape, ViewportCommand, ViewportId};
use std::sync::{Arc, Mutex};
use tmop::metrics::{GpuAdapter, GpuRead, History, Shared, Snapshot};
use tmop::process::ProcessRow;
use tmop::settings::Settings;
use tmop::testenv::TempDir;
use tmop::ui::window_mode::Mode;
use tmop::ui::{compact, App, Device, Launch, Page};

/// The smallest window, and the one with a list.
const SMALLEST: (f32, f32) = (360.0, 168.0);
const USUAL: (f32, f32) = (380.0, 528.0);
/// Made-up PIDs, far above any real one.
const PID: u32 = 900_000_000;
/// The bar with no app picked.
const NONE: &str = "Select an app to end it";
/// What the test looks for, in English and in German.
const GERMAN: [(&str, &str); 11] = [
    (NONE, "Zum Beenden App ausw\u{e4}hlen"),
    ("MEMORY", "RAM"),
    ("NETWORK", "NETZWERK"),
    ("End task", "Task beenden"),
    ("Cancel", "Abbrechen"),
    ("all 12 processes", "alle 12 Prozesse"),
    ("End only web.made (900000002)", "Nur web.made (900000002) beenden"),
    ("End all 12 processes", "Alle 12 Prozesse beenden"),
    ("End studio.made", "studio.made beenden"),
    ("frees about", "wird etwa frei"),
    ("Settings", "Einstellungen"),
];

/// Private folders for everything the app reads or writes.
fn private_env() -> TempDir {
    let home = TempDir::new("compact");
    std::fs::create_dir_all(home.join("docker")).unwrap();
    for name in ["LOCALAPPDATA", "APPDATA", "HOME", "XDG_CONFIG_HOME", "XDG_DATA_HOME", "XDG_CACHE_HOME"] {
        std::env::set_var(name, home.path());
    }
    // The same on every system; `own_title_bar` and `full_header` look at TMOP's own bar.
    std::env::set_var("TMOP_TITLEBAR", "native");
    std::env::set_var("DOCKER_CONFIG", home.join("docker"));
    std::env::set_var("DOCKER_HOST", "tcp://127.0.0.1:1");
    std::env::set_var("TMOP_TASKMGR_PIPE", format!("tmop-compact-{}", std::process::id()));
    home
}

fn row(n: u32, parent: u32, name: &str, text: &str, cpu: f32, mb: u64) -> ProcessRow {
    ProcessRow { pid: PID + n, parent_pid: PID + parent, create_time: 1000 + i64::from(n), name: name.into(), description: Some(text.into()), path: Some(format!("/opt/made/{name}")), user: Some("made".into()), cpu_pct: Some(cpu), private_working_set: Some(mb << 20), ..Default::default() }
}

fn processes(long: bool) -> Vec<ProcessRow> {
    let name = |s: &str| if long { format!("{s} with a name that goes on and on, Donaudampfschifffahrtsgesellschaft Edition 2026") } else { s.to_string() };
    let mut rows = vec![row(1, 0, "studio.made", &name("Image Studio"), 18.9, 2700), row(2, 0, "web.made", &name("Web Browser"), 0.2, 400)];
    // The busiest process of the browser is a child; one of another program is below it.
    rows.extend((3..13).map(|n| row(n, 2, "web.made", &name("Web Browser"), if n == 3 { 6.0 } else { 0.1 }, 150)));
    rows.push(row(20, 3, "helper.made", &name("Web Helper"), 0.5, 20));
    for (i, app) in ["Code Editor", "Music Player", "Mail", "Notes", "Chat", "Calendar", "Terminal", "Backup"].iter().enumerate() {
        rows.push(row(30 + i as u32, 0, &format!("app{i}.made"), &name(app), 4.0 - i as f32 * 0.5, 900 - 100 * i as u64));
    }
    // Some of this one's processes have no reading: a lower bound.
    rows.push(ProcessRow { cpu_pct: None, private_working_set: None, ..row(50, 30, "app0.made", &name("Code Editor"), 0.0, 0) });
    if long {
        rows[0].private_working_set = Some(1023 << 30);
        rows[0].cpu_pct = Some(100.0);
        rows.push(ProcessRow { cpu_pct: None, private_working_set: None, ..row(51, 1, "studio.made", &name("Image Studio"), 0.0, 0) });
    }
    rows
}

/// The readings, as `what` has them.
fn readings(what: &str, seq: u64) -> Snapshot {
    let mut s = Snapshot { seq, ..Default::default() };
    if what == "nothing" {
        return s;
    }
    (s.cpu.total_pct, s.cpu.current_mhz) = (Some(37.0), Some(4120));
    (s.memory.total, s.memory.available, s.memory.used_pct) = (16 << 30, (16 << 30) * 2 / 5, Some(60.0));
    (s.disk.active_pct, s.disk.read_bps, s.disk.write_bps) = (Some(12.0), Some(7.0e6), Some(0.9e6));
    (s.network.rx_bps, s.network.tx_bps) = (Some(4.2e6), Some(310.0e3));
    if what != "no GPU" {
        let gpu = GpuAdapter { id: "made".into(), name: "Made GPU".into(), utilization_pct: Some(28.0), dedicated_used: Some(3 << 30), dedicated_total: Some(12 << 30), read: if what == "held" { GpuRead::Held } else { GpuRead::Now }, ..Default::default() };
        (s.gpu.utilization_pct, s.gpu.dedicated_used, s.gpu.dedicated_total) = (gpu.utilization_pct, gpu.dedicated_used, gpu.dedicated_total);
        s.gpu.adapters.push(gpu);
    }
    if what == "long" {
        for v in [&mut s.cpu.total_pct, &mut s.memory.used_pct, &mut s.disk.active_pct, &mut s.gpu.utilization_pct] {
            *v = Some(100.0);
        }
        (s.memory.total, s.memory.available) = (2047 << 30, 1 << 30);
        (s.gpu.dedicated_used, s.gpu.dedicated_total) = (Some(1000 << 30), Some(1023 << 30));
        (s.disk.read_bps, s.disk.write_bps) = (Some(1000.0 * 1048576.0), None);
        (s.network.rx_bps, s.network.tx_bps) = (Some(1000.0 * 1048576.0), Some(1000.0 * 1048576.0));
    }
    s
}

/// A text of a frame: what it says, where it is and what of it can be seen.
#[derive(Clone, Debug)]
struct Seen {
    text: String,
    ink: Rect,
    whole: Rect,
    cut: bool,
    color: egui::Color32,
    layer: usize,
}

fn texts(shape: &Shape, clip: Rect, layer: usize, out: &mut Vec<Seen>) {
    match shape {
        Shape::Vec(v) => v.iter().for_each(|s| texts(s, clip, layer, out)),
        Shape::Text(t) if !t.galley.text().trim().is_empty() => {
            let whole = shape.visual_bounding_rect();
            let ink = whole.intersect(clip);
            if ink.width() > 1.0 && ink.height() > 1.0 {
                out.push(Seen { text: t.galley.text().to_string(), ink, whole, cut: t.galley.elided, color: t.galley.job.sections[0].format.color, layer });
            }
        }
        _ => {}
    }
}

struct Run {
    ctx: egui::Context,
    app: App,
    size: (f32, f32),
    scale: f32,
    what: &'static str,
    /// Other processes than the usual ones.
    rows: Option<Vec<ProcessRow>>,
    seq: u64,
    commands: Vec<ViewportCommand>,
}

impl Run {
    /// `text` in the language of the page.
    fn say(&self, text: &'static str) -> &'static str {
        let german = GERMAN.iter().find(|(en, _)| *en == text).filter(|_| self.app.settings.appearance.language == "de");
        german.map_or(text, |(_, de)| de)
    }

    fn new(compact: bool) -> Self {
        let ctx = egui::Context::default();
        let mut s = Settings::default();
        s.general.update_speed = "paused".into();
        s.general.check_for_updates = false;
        s.docker.hide_page = true;
        s.docker.engine_update_check = false;
        s.popout.mode = "off".into();
        s.appearance.high_frequency_visuals = false;
        // A screenshot run (none is taken this early) has no tray icon and no shortcut.
        let shot = tmop::shot::Plan::parse(&["--screenshot=unused.png".to_string(), "--wait=3600".to_string()]).unwrap();
        let launch = Launch { shot, start_page: Some(Page::Processes), compact, ..Default::default() };
        let mut app = App::new(&eframe::CreationContext::_new_kittest(ctx.clone()), s, String::new(), launch);
        // The sampler thread keeps its own store: its first sample, or one after "End task", would
        // otherwise replace the made-up readings between two frames.
        let empty = Shared { latest: Default::default(), history: Arc::new(History::new(600)), processes: Default::default() };
        app.sampler.shared = Arc::new(Mutex::new(empty));
        Self { ctx, app, size: USUAL, scale: 1.0, what: "all", rows: None, seq: 1000, commands: Vec::new() }
    }

    fn output(&mut self, events: Vec<Event>) -> egui::FullOutput {
        // The app takes what its sampler last read; that is made up here.
        {
            let mut shared = self.app.sampler.shared.lock().unwrap();
            shared.latest = Arc::new(readings(self.what, self.seq));
            shared.processes = Arc::new(match &self.rows {
                Some(rows) => rows.clone(),
                None if self.what == "nothing" => Vec::new(),
                None => processes(self.what == "long"),
            });
            let mut history = History::new(shared.history.capacity());
            history.push(&shared.latest);
            shared.history = Arc::new(history);
        }
        let rect = Rect::from_min_size(Pos2::ZERO, self.size.into());
        let time = Some(self.ctx.input(|i| i.time) + 0.1);
        let mut input = egui::RawInput { screen_rect: Some(rect), time, max_texture_side: Some(4096), events, ..Default::default() };
        let info = input.viewports.get_mut(&ViewportId::ROOT).unwrap();
        (info.native_pixels_per_point, info.inner_rect, info.outer_rect) = (Some(self.scale), Some(rect), Some(rect));
        (info.maximized, info.minimized, info.fullscreen, info.focused) = (Some(false), Some(false), Some(false), Some(true));
        let app = &mut self.app;
        let out = self.ctx.run_ui(input, |ui| eframe::App::ui(app, ui, &mut eframe::Frame::_new_kittest()));
        self.commands.extend(out.viewport_output.get(&ViewportId::ROOT).iter().flat_map(|v| v.commands.clone()));
        out
    }

    fn frame(&mut self, events: Vec<Event>) -> Vec<Seen> {
        let mut out = self.output(events);
        out.textures_delta.clear();
        let mut seen = Vec::new();
        out.shapes.iter().enumerate().for_each(|(i, s)| texts(&s.shape, s.clip_rect, i, &mut seen));
        seen
    }

    /// The window at rest, with a new sample.
    fn settled(&mut self) -> Vec<Seen> {
        self.seq += 1;
        for _ in 0..4 {
            self.frame(Vec::new());
        }
        self.frame(Vec::new())
    }

    fn click(&mut self, at: Pos2) -> Vec<Seen> {
        let button = |pressed| Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        self.frame(vec![Event::PointerMoved(at)]);
        self.frame(vec![button(true)]);
        self.frame(vec![button(false)]);
        // The pointer away again: no hover text over the page.
        self.frame(vec![Event::PointerGone]);
        self.settled()
    }

    fn press(&mut self, text: &str) -> Vec<Seen> {
        let seen = self.settled();
        let at = seen.iter().rev().find(|s| s.text == text).unwrap_or_else(|| panic!("no {text:?} in {seen:#?}")).ink.center();
        self.click(at)
    }

    /// Clicks the app's row in the list; its name in the bar comes after it.
    fn pick(&mut self, app: &str) -> Vec<Seen> {
        let at = self.settled().iter().find(|s| s.text == app).unwrap_or_else(|| panic!("no {app:?}")).ink.center();
        self.click(at)
    }

    fn key(&mut self, key: Key, modifiers: egui::Modifiers) -> Vec<Seen> {
        self.frame(vec![Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers }]);
        self.settled()
    }
}

/// Texts over each other, or not whole in the window.
fn misplaced(seen: &[Seen], size: (f32, f32)) -> Vec<String> {
    let window = Rect::from_min_size(Pos2::ZERO, size.into()).expand(0.5);
    let mut out = Vec::new();
    for (i, a) in seen.iter().enumerate() {
        if !window.contains_rect(a.whole) {
            out.push(format!("{:?} leaves the window: {:?}", a.text, a.whole));
        }
        for b in &seen[i + 1..] {
            if a.ink.shrink(1.0).intersects(b.ink.shrink(1.0)) {
                out.push(format!("over each other: {:?} at {:?} and {:?} at {:?}", a.text, a.ink, b.text, b.ink));
            }
        }
    }
    out
}

fn has(seen: &[Seen], text: &str) -> bool {
    seen.iter().any(|s| s.text == text && !s.cut)
}

/// The page at every size, in both themes, with every kind of reading.
fn pages(run: &mut Run, wrong: &mut Vec<String>) {
    let sizes = [SMALLEST, (380.0, 168.0), USUAL, (360.0, 454.0), (360.0, 455.0), (380.0, 285.0), (560.0, 500.0), (900.0, 420.0), (1500.0, 1000.0)];
    for (theme, what) in ["all", "nothing", "no GPU", "held", "long"].iter().flat_map(|w| [("dark", *w), ("light", *w)]) {
        run.app.settings.appearance.theme = theme.into();
        run.what = what;
        for size in sizes {
            // A whole window has whole pixels, so its size in points depends on the scale.
            for scale in [1.0, 1.25, 1.5] {
                run.scale = scale;
                run.size = ((size.0 * scale).round() / scale, (size.1 * scale).round() / scale);
                let seen = run.settled();
                let mut here = misplaced(&seen, run.size);
                let mut wanted = vec!["CPU", "MEMORY", "DISK", "NETWORK"];
                wanted.extend((what != "no GPU" && what != "nothing").then_some("GPU"));
                wanted.extend((size.1 > 285.0).then_some("End task"));
                wanted.extend(match what {
                    "all" => vec!["37", "60", "12", "28", "4.0 MB/s", "302.7 KB/s"],
                    "long" => vec!["100"],
                    "nothing" => vec!["\u{2014}"],
                    _ => vec!["37"],
                });
                here.extend(wanted.iter().map(|w| run.say(w)).filter(|w| !has(&seen, w)).map(|w| format!("missing: {w:?}")));
                // Only names, the verdict and the last footer may be cut short, never a figure.
                here.extend(seen.iter().filter(|s| s.cut && s.text.starts_with(|c: char| c.is_ascii_digit() || c == '\u{2265}')).map(|s| format!("cut short: {:?}", s.text)));
                // The GPU's last reading, not one of now, is faint; every other figure is not.
                let faint = if theme == "dark" { tmop::ui::theme::DARK } else { tmop::ui::theme::LIGHT }.text_faint;
                here.extend(["37", "60", "12", "28"].iter().filter(|f| seen.iter().any(|s| s.text == **f && (s.color == faint) != (what == "held" && **f == "28"))).map(|f| format!("held or not: {f}")));
                if what == "no GPU" && seen.iter().any(|s| s.text.contains("GPU")) {
                    here.push("a GPU is shown".into());
                }
                if ["Processes", "Prozesse", run.say("Settings"), "Ctrl K", "Strg K"].iter().any(|t| has(&seen, t)) {
                    here.push("a part of the full view is shown".into());
                }
                wrong.extend(here.into_iter().map(|w| format!("{what}, {theme}, {}x{} at {scale}: {w}", size.0, size.1)));
            }
        }
    }
    (run.what, run.scale) = ("all", 1.0);
}

/// Picks an app and asks to end it, then looks at the dialog in the smallest window.
fn dialogs(run: &mut Run, wrong: &mut Vec<String>) {
    for (what, app, title, buttons) in [
        ("all", "Web Browser", "all 12 processes", vec!["Cancel", "End only web.made (900000002)", "End all 12 processes"]),
        ("all", "Image Studio", "studio.made", vec!["Cancel", "End studio.made"]),
    ] {
        let (title, buttons) = (run.say(title), buttons.into_iter().map(|b| run.say(b)).collect::<Vec<_>>());
        (run.what, run.size) = (what, USUAL);
        run.settled();
        run.pick(app);
        let seen = run.press(run.say("End task"));
        if !seen.iter().any(|s| s.text.replace("**", "").contains(title)) {
            wrong.push(format!("{app}: no dialog that says {title:?}: {:?}", seen.iter().map(|s| &s.text).collect::<Vec<_>>()));
        }
        for size in [USUAL, SMALLEST, (900.0, 180.0)] {
            run.size = size;
            let seen = run.settled();
            // The dialog is drawn after the page: from the layer of its title on.
            let from = seen.iter().filter(|s| s.text.contains(title)).map(|s| s.layer).min().unwrap_or(usize::MAX);
            let dialog: Vec<Seen> = seen.iter().filter(|s| s.layer >= from).cloned().collect();
            for b in &buttons {
                match dialog.iter().find(|s| s.text == *b) {
                    Some(s) if s.ink.height() >= s.whole.height() - 0.5 && s.ink.width() >= s.whole.width() - 0.5 => {}
                    other => wrong.push(format!("{app} at {size:?}: the button {b:?} is not whole: {other:?}")),
                }
            }
            // What is scrolled out of view is cut by the clip, not misplaced.
            let inside: Vec<Seen> = dialog.iter().map(|s| Seen { whole: s.ink, ..s.clone() }).collect();
            wrong.extend(misplaced(&inside, size).into_iter().map(|w| format!("{app} at {size:?}: {w}")));
        }
        // All of it can be reached with the wheel, and the title is what is seen first.
        run.size = SMALLEST;
        let seen = run.settled();
        let head = seen.iter().find(|s| s.text.contains(title)).expect("the title");
        assert!(head.ink.top() <= head.whole.top() + 0.5, "{app}: the dialog does not start at its title: {head:?}");
        let mut found = false;
        for _ in 0..12 {
            run.frame(vec![Event::PointerMoved(pos2(180.0, 40.0))]);
            run.frame(vec![Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: vec2(0.0, -20.0), modifiers: Default::default(), phase: egui::TouchPhase::Move, source: egui::MouseWheelSource::Wheel }]);
            for _ in 0..10 {
                run.frame(Vec::new());
            }
            found |= run.settled().iter().any(|s| s.text.to_lowercase().starts_with(run.say("frees about")) && s.ink.height() >= s.whole.height() - 0.5);
        }
        if !found {
            wrong.push(format!("{app}: the end of the dialog cannot be reached"));
        }
        let seen = run.press(run.say("Cancel"));
        assert!(!seen.iter().any(|s| s.text.contains(title) && s.text.contains('?')), "{app}: the dialog is still there");
        run.size = USUAL;
        // The same row again: nothing is picked.
        let none = run.say(NONE);
        assert!(has(&run.pick(app), none), "{app} is still picked");
    }
}

/// The app picked exits: nothing is picked, also when it is started again at once.
fn exits(run: &mut Run, wrong: &mut Vec<String>) {
    run.size = USUAL;
    let none = run.say(NONE);
    assert!(has(&run.settled(), none));
    // Once gone it comes back at the end of the calm order, so that is last.
    for again in [true, false] {
        let seen = run.pick("Music Player");
        // In the list and in the bar.
        if has(&seen, none) || seen.iter().filter(|s| s.text == "Music Player").count() != 2 {
            wrong.push("the app is not picked".into());
        }
        let mut rows = processes(false);
        let at = rows.iter().position(|r| r.name == "app1.made").unwrap();
        if again {
            // The same program, and even the same PID.
            rows[at].create_time += 5000;
        } else {
            rows.remove(at);
        }
        run.rows = Some(rows);
        let seen = run.settled();
        if !has(&seen, none) || seen.iter().filter(|s| s.text == "Music Player").count() != usize::from(again) {
            wrong.push(format!("still picked after its exit (started again: {again})"));
        }
        run.rows = None;
        run.settled();
    }
}

/// The page under TMOP's own title bar, from its smallest window on.
fn own_title_bar(run: &mut Run, wrong: &mut Vec<String>) {
    run.app.own_title_bar = true;
    let [w, h] = compact::min_size(true);
    let [uw, uh] = compact::default_size(true);
    for (what, size) in ["all", "long"].iter().flat_map(|what| [(w, h), (uw, uh), (900.0, 500.0)].map(|s| (*what, s))) {
        (run.what, run.size) = (what, size);
        let seen = run.settled();
        wrong.extend(misplaced(&seen, size).into_iter().chain(controls_over_each_other(run, f32::INFINITY)).map(|w| format!("own title bar, {what}, {size:?}: {w}")));
        if !has(&seen, "TMOP") || !has(&seen, run.say("NETWORK")) {
            wrong.push(format!("own title bar, {what}, {size:?}: a part is missing"));
        }
        if seen.iter().any(|s| s.text != "TMOP" && s.ink.top() < 30.0) {
            wrong.push(format!("own title bar, {what}, {size:?}: the page reaches into it"));
        }
    }
    (run.app.own_title_bar, run.what) = (false, "all");
}

/// Buttons, and other things that take a click, that lie over each other in the last frame or
/// leave the window, of those that start in its upper `height`. The title bar's drag areas are below
/// what is on them; nothing else there is dragged.
fn controls_over_each_other(run: &Run, height: f32) -> Vec<String> {
    let window = Rect::from_min_size(Pos2::ZERO, run.size.into()).expand(0.5);
    let rects: Vec<Rect> = run.ctx.viewport(|v| v.prev_pass.widgets.get_layer(egui::LayerId::background()).filter(|w| w.sense.senses_click() && !w.sense.senses_drag()).map(|w| w.interact_rect).filter(|r| r.is_positive() && r.top() < height).collect());
    let mut out = Vec::new();
    for (i, a) in rects.iter().enumerate() {
        if !window.contains_rect(*a) {
            out.push(format!("a control leaves the window: {a:?}"));
        }
        out.extend(rects[i + 1..].iter().filter(|b| a.shrink(1.0).intersects(b.shrink(1.0))).map(|b| format!("controls over each other: {a:?} and {b:?}")));
    }
    out
}

/// The full view's header with the button to the compact mode, in the smallest window, with and
/// without TMOP's own title bar.
fn full_header(run: &mut Run, wrong: &mut Vec<String>) {
    for (own, width) in [(false, 900.0), (true, 900.0), (false, 1320.0), (true, 1320.0)] {
        run.app.own_title_bar = own;
        run.size = (width, 600.0);
        let seen: Vec<Seen> = run.settled().into_iter().filter(|s| s.ink.top() < 64.0).collect();
        let name = format!("header at {width}, own title bar {own}");
        if !has(&seen, "Ctrl K") && !has(&seen, "Strg K") {
            wrong.push(format!("{name}: not drawn"));
        }
        wrong.extend(misplaced(&seen, run.size).into_iter().map(|w| format!("{name}: {w}")));
        let header = run.ctx.viewport(|v| v.prev_pass.widgets.get_layer(egui::LayerId::background()).filter(|w| w.sense.senses_click() && w.interact_rect.bottom() < 64.0).count());
        if header < if own { 7 } else { 4 } {
            wrong.push(format!("{name}: only {header} controls"));
        }
        wrong.extend(controls_over_each_other(run, 64.0).into_iter().map(|w| format!("{name}: {w}")));
    }
    run.app.own_title_bar = false;
}

/// The recording is shown, also in the smallest window.
fn recording(run: &mut Run, home: &TempDir, wrong: &mut Vec<String>) {
    run.app.recorder.dir = home.join("recordings");
    run.app.recorder.start(None).unwrap();
    for size in [SMALLEST, USUAL] {
        run.size = size;
        let seen = run.settled();
        wrong.extend(misplaced(&seen, size).into_iter().map(|w| format!("recording at {size:?}: {w}")));
        if !seen.iter().any(|s| s.text.starts_with("0:00:") || s.text.starts_with("00:00:")) {
            wrong.push(format!("recording at {size:?}: no time shown: {:?}", seen.iter().map(|s| &s.text).collect::<Vec<_>>()));
        }
    }
    run.app.recorder.stop();
}

/// Into the compact mode and back, by its button and by a shortcut that opens a page.
fn switches(run: &mut Run) {
    run.size = USUAL;
    run.settled();
    run.commands.clear();
    let seen = run.press("Full view");
    assert!(!run.app.settings.window.compact);
    assert!(run.commands.contains(&ViewportCommand::MinInnerSize(vec2(900.0, 600.0))) && run.commands.contains(&ViewportCommand::InnerSize(vec2(1320.0, 860.0))), "{:?}", run.commands);
    assert!(has(&seen, "End task"), "the compact page stays until the window has grown");
    run.size = (1320.0, 860.0);
    let seen = run.settled();
    assert!(has(&seen, "Ctrl K") && !has(&seen, "Full view"), "the full view");
    // The button in the header, left of the theme button.
    run.commands.clear();
    run.click(pos2(1320.0 - 28.0 - 108.0, 36.0));
    assert!(run.app.settings.window.compact, "the button leads to the compact mode");
    let min = compact::min_size(run.app.own_title_bar);
    assert!(run.commands.contains(&ViewportCommand::MinInnerSize(min.into())), "{:?}", run.commands);
    run.size = USUAL;
    assert!(has(&run.settled(), "Full view"));
    run.key(Key::Num2, egui::Modifiers::CTRL | egui::Modifiers::COMMAND);
    assert!(!run.app.settings.window.compact && run.app.page != Page::Summary, "a shortcut to a page opens it in the full view");
}

/// A click on a reading opens its view of Performance in the full view, at both layouts; not while
/// a dialog is open.
fn tiles_open_performance(run: &mut Run) {
    run.what = "all";
    for size in [USUAL, SMALLEST] {
        let l = compact::layout(Rect::from_min_size(Pos2::ZERO, size.into()), run.app.own_title_bar, 4);
        let devices = [Device::Cpu, Device::Memory, Device::Disk, Device::Gpu, Device::Network];
        for (device, rect) in devices.into_iter().zip(l.tiles.iter().chain([&l.network])) {
            (run.app.page, run.app.device) = (Page::Summary, if device == Device::Cpu { Device::Gpu } else { Device::Cpu });
            run.app.set_window_mode(Mode::Compact);
            run.size = size;
            assert!(!has(&run.settled(), "Ctrl K"));
            run.click(rect.center());
            assert!(!run.app.settings.window.compact, "{device:?} at {size:?} leads to the full view");
            assert_eq!((run.app.page, run.app.device), (Page::Performance, device), "{size:?}");
            run.size = (1320.0, 860.0);
            assert!(has(&run.settled(), "Ctrl K"));
        }
    }
    run.app.page = Page::Summary;
    run.app.set_window_mode(Mode::Compact);
    run.size = USUAL;
    run.pick("Mail");
    assert!(has(&run.press("End task"), "Cancel"));
    let l = compact::layout(Rect::from_min_size(Pos2::ZERO, USUAL.into()), run.app.own_title_bar, 4);
    run.click(l.tiles[0].left_top() + vec2(4.0, 4.0));
    assert!(run.app.settings.window.compact && run.app.page == Page::Summary, "the dialog comes first");
    run.press("Cancel");
    run.app.set_window_mode(Mode::Full);
    run.size = (1320.0, 860.0);
    run.settled();
}

#[test]
fn the_compact_mode_holds_together() {
    let home = private_env();
    let mut wrong = Vec::new();
    let mut run = Run::new(true);
    for language in ["en", "de"] {
        run.app.settings.appearance.language = language.into();
        let mut here = Vec::new();
        pages(&mut run, &mut here);
        dialogs(&mut run, &mut here);
        exits(&mut run, &mut here);
        own_title_bar(&mut run, &mut here);
        recording(&mut run, &home, &mut here);
        wrong.extend(here.into_iter().map(|w| format!("{language}: {w}")));
    }
    run.app.settings.appearance.language = "en".into();
    switches(&mut run);
    tiles_open_performance(&mut run);
    for language in ["en", "de"] {
        run.app.settings.appearance.language = language.into();
        let mut here = Vec::new();
        full_header(&mut run, &mut here);
        wrong.extend(here.into_iter().map(|w| format!("{language}: {w}")));
    }
    let wrong: std::collections::BTreeSet<String> = wrong.into_iter().collect();
    assert!(wrong.is_empty(), "{} wrong\n{}", wrong.len(), wrong.into_iter().take(40).collect::<Vec<_>>().join("\n"));
}
