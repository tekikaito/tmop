//! The Performance page's GPU and Disk cards in the real app, without a window (#217, rules 255
//! and 256): the "grouped | separate" switch in their head and the "GPU activity" card. The GPUs
//! and disks are made up, and the clicks go to the headless context only.
//!
//! One test in a file of its own: it points this process at a scratch folder, a Docker host
//! nobody listens on and a pipe name of its own, before the app reads any of them.

use eframe::egui::{self, pos2, vec2, Event, PointerButton, Pos2, Rect, Shape};
use tmop::i18n::Lang;
use tmop::metrics::{DiskDrive, GpuAdapter, History, Snapshot};
use tmop::settings::{Settings, Window};
use tmop::testenv::TempDir;
use tmop::ui::{App, Device, FrameData, Launch, Page, Smooth};

const WIDE: f32 = 1400.0;
/// Less than the page gets in the smallest window TMOP allows (900 less the rail).
const NARROW: f32 = 620.0;

/// Private folders for everything the app reads or writes.
fn private_env() -> TempDir {
    let home = TempDir::new("performance-cards");
    std::fs::create_dir_all(home.join("docker")).unwrap();
    for name in ["LOCALAPPDATA", "APPDATA", "HOME", "XDG_CONFIG_HOME", "XDG_DATA_HOME", "XDG_CACHE_HOME"] {
        std::env::set_var(name, home.path());
    }
    std::env::set_var("DOCKER_CONFIG", home.join("docker"));
    std::env::set_var("DOCKER_HOST", "tcp://127.0.0.1:1");
    std::env::set_var("TMOP_TASKMGR_PIPE", format!("tmop-performance-cards-{}", std::process::id()));
    home
}

#[derive(Clone, Debug)]
struct Seen {
    text: String,
    at: Rect,
}

fn texts(shape: &Shape, clip: Rect, out: &mut Vec<Seen>) {
    match shape {
        Shape::Vec(v) => v.iter().for_each(|s| texts(s, clip, out)),
        Shape::Text(t) if !t.galley.text().trim().is_empty() => {
            let at = shape.visual_bounding_rect().intersect(clip);
            if at.is_positive() {
                out.push(Seen { text: t.galley.text().to_string(), at });
            }
        }
        _ => {}
    }
}

/// Everything a click on the cards could change.
#[derive(Clone, Debug, PartialEq)]
struct State {
    page: Page,
    device: Device,
    window: Window,
    dirty: bool,
    gpu: Option<String>,
    disk: Option<String>,
    selected: Option<(u32, i64)>,
}

struct Run {
    ctx: egui::Context,
    app: App,
    snap: Snapshot,
    width: f32,
    lang: Lang,
}

impl Run {
    fn new() -> Self {
        let ctx = egui::Context::default();
        let mut s = Settings::default();
        s.general.update_speed = "paused".into();
        s.general.check_for_updates = false;
        s.docker.hide_page = true;
        s.docker.engine_update_check = false;
        s.popout.mode = "off".into();
        // A screenshot run (none is taken this early) has no tray icon and no shortcut.
        let shot = tmop::shot::Plan::parse(&["--screenshot=unused.png".to_string(), "--wait=3600".to_string()]).unwrap();
        let launch = Launch { shot, start_page: Some(Page::Performance), ..Default::default() };
        let app = App::new(&eframe::CreationContext::_new_kittest(ctx.clone()), s, String::new(), launch);
        Self { ctx, app, snap: Snapshot::default(), width: WIDE, lang: Lang::En }
    }

    /// `device` with `n` of its kind, everything at its default and the pointer away.
    fn show(&mut self, device: Device, n: usize, width: f32) {
        let mut snap = Snapshot { seq: 1, ..Default::default() };
        snap.gpu.utilization_pct = Some(7.0);
        snap.gpu.adapters = (0..n).map(|i| GpuAdapter { id: format!("g{i}"), name: format!("Made-up Graphics Adapter {i}000 Ti SUPER"), utilization_pct: Some(7.0), ..Default::default() }).collect();
        (snap.disk.active_pct, snap.disk.read_bps, snap.disk.write_bps) = (Some(7.0), Some(3.0), Some(0.0));
        snap.disk.drives = (0..n).map(|i| DiskDrive { id: format!("d{i}"), name: format!("Disk {i}"), title: format!("Disk {i} (Q: R: S: T: U: V: W:)"), model: "Made-up Solid State Drive 990 PRO 2TB".into(), active_pct: Some(7.0), read_bps: Some(3.0), write_bps: Some(0.0), ..Default::default() }).collect();
        (self.snap, self.width) = (snap, width);
        self.app.page = Page::Performance;
        self.app.device = device;
        self.app.settings.window = Window::default();
        self.app.settings_dirty = false;
        (self.app.perf.gpu_selected, self.app.perf.disk_selected) = (Some("gone".into()), Some("gone too".into()));
        self.app.caps.proc.gpu = true;
        self.frame(vec![Event::PointerGone]);
        self.settled();
    }

    fn frame(&mut self, events: Vec<Event>) -> Vec<Seen> {
        let time = Some(self.ctx.input(|i| i.time) + 0.1);
        let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(self.width, 2000.0))), time, max_texture_side: Some(4096), events, ..Default::default() };
        let mut hist = History::new(60);
        hist.push(&self.snap);
        let smooth = Smooth::default();
        let w = &self.app.settings.window;
        let (gpus_separated, disks_separated) = (w.gpus_separated && self.snap.gpu.adapters.len() >= 2, w.disks_separated && self.snap.disk.drives.len() >= 2);
        let fd = FrameData { snap: &self.snap, taken: &self.snap, age: Default::default(), hist: &hist, rows: &[], smooth: &smooth, pal: tmop::ui::theme::DARK, metric_colors: Default::default(), bloom: 0.0, phase: 0.0, lang: self.lang, glide: false, time: 0.0, show_self: false, lasting: Default::default(), gpus_separated, disks_separated };
        let app = &mut self.app;
        let mut out = self.ctx.run_ui(input, |root| {
            egui::CentralPanel::default().show(root, |ui| app.performance_page(ui, &fd));
        });
        out.textures_delta.clear();
        let mut seen = Vec::new();
        out.shapes.iter().for_each(|s| texts(&s.shape, s.clip_rect, &mut seen));
        seen
    }

    fn settled(&mut self) -> Vec<Seen> {
        for _ in 0..3 {
            self.frame(Vec::new());
        }
        self.frame(Vec::new())
    }

    fn state(&self) -> State {
        let a = &self.app;
        State { page: a.page, device: a.device, window: a.settings.window.clone(), dirty: a.settings_dirty, gpu: a.perf.gpu_selected.clone(), disk: a.perf.disk_selected.clone(), selected: a.selected }
    }

    fn click(&mut self, at: Pos2, button: PointerButton) {
        self.frame(vec![Event::PointerMoved(at)]);
        for pressed in [true, false] {
            self.frame(vec![Event::PointerButton { pos: at, button, pressed, modifiers: egui::Modifiers::NONE }]);
        }
        self.settled();
    }

    /// Clicks the text `label`, which is there once.
    fn press(&mut self, label: &str) {
        let at = one(&self.settled(), label);
        self.click(at.center(), PointerButton::Primary);
    }

    /// Clicks an entry of the context menu that a right-click at `at` opens.
    fn menu(&mut self, at: Pos2, entry: &str) {
        self.click(at, PointerButton::Secondary);
        self.press(entry);
    }
}

fn find<'a>(seen: &'a [Seen], text: &'a str) -> impl Iterator<Item = Rect> + 'a {
    seen.iter().filter(move |s| s.text == text).map(|s| s.at)
}

#[track_caller]
fn one(seen: &[Seen], text: &str) -> Rect {
    let all: Vec<Rect> = find(seen, text).collect();
    assert_eq!(all.len(), 1, "{text:?}: {all:?} in {seen:?}");
    all[0]
}

const DEVICES: [Device; 2] = [Device::Gpu, Device::Disk];

fn separated(d: Device, on: bool, w: Window) -> Window {
    if d == Device::Gpu {
        Window { gpus_separated: on, ..w }
    } else {
        Window { disks_separated: on, ..w }
    }
}

/// Rule 255: the switch is there from two on, only on the card of that device.
fn offered_from_two_on(run: &mut Run) {
    for n in 0..4 {
        for d in Device::ALL.into_iter().filter(|d| !matches!(d, Device::Docker | Device::Thermal)) {
            run.show(d, n, WIDE);
            // A machine without a GPU has no GPU view: the page shows the CPU then.
            let want = usize::from(n >= 2 && DEVICES.contains(&d));
            let seen = run.settled();
            for label in ["grouped", "separate"] {
                assert_eq!(find(&seen, label).count(), want, "{d:?} with {n}: {label}");
            }
        }
    }
}

/// Rule 255: a click on the side that is off changes that one setting, to be saved, as the menu
/// entry does; on the side that is on, nothing.
fn the_switch_does_what_the_menu_does(run: &mut Run) {
    for width in [WIDE, NARROW] {
        for d in DEVICES {
            run.show(d, 2, width);
            let before = run.state();
            assert_eq!(before.window, Window::default(), "grouped is the default");
            run.press("grouped");
            assert_eq!(run.state(), before, "{d:?} is grouped already");
            let on = State { window: separated(d, true, before.window.clone()), dirty: true, ..before.clone() };
            run.press("separate");
            assert_eq!(run.state(), on, "{d:?} at {width}");
            run.press("separate");
            assert_eq!(run.state(), on, "{d:?} is separate already");
            run.press("grouped");
            assert_eq!(run.state(), State { dirty: true, ..before.clone() }, "{d:?} at {width}");

            // The entries of the right-click menu are still there, on the plot below the head.
            let (shown, grouped) = if d == Device::Gpu { ("Show GPUs separately", "Show GPUs grouped") } else { ("Show disks separately", "Show disks grouped") };
            let below = one(&run.settled(), "grouped").center() + vec2(0.0, 90.0);
            run.menu(below, shown);
            assert_eq!(run.state(), on, "{shown}");
            run.menu(below, grouped);
            assert_eq!(run.state(), State { dirty: true, ..before }, "{grouped}");
        }
    }
}

/// Rule 255: at every width the switch stands clear of every other text, its place does not
/// depend on the figures, and it is beside the value where there is room for it.
fn the_switch_overlaps_nothing(run: &mut Run, [grouped, separate]: [&str; 2]) {
    for d in DEVICES {
        for on in [false, true] {
            let mut own_row = Vec::new();
            for width in (560..=1500).step_by(20) {
                run.show(d, 2, width as f32);
                run.app.settings.window = separated(d, on, Window::default());
                let mut places = Vec::new();
                for (pct, rate) in [(7.0, 0.0), (100.0, 1023.94 * 1024.0 * 1024.0)] {
                    run.snap.gpu.adapters.iter_mut().for_each(|a| a.utilization_pct = Some(pct));
                    run.snap.disk.drives.iter_mut().for_each(|a| (a.active_pct, a.read_bps, a.write_bps) = (Some(pct), Some(rate), Some(rate)));
                    (run.snap.gpu.utilization_pct, run.snap.disk.active_pct) = (Some(pct), Some(pct));
                    (run.snap.disk.read_bps, run.snap.disk.write_bps) = (Some(rate), Some(rate));
                    let seen = run.settled();
                    // The frame around the two labels.
                    let frame = one(&seen, grouped).union(one(&seen, separate)).expand2(vec2(12.0, 8.0));
                    for s in seen.iter().filter(|s| ![grouped, separate].contains(&s.text.as_str())) {
                        assert!(!s.at.intersects(frame), "{d:?} separate {on} at {width}: {s:?} is over the switch at {frame:?}");
                    }
                    assert!(frame.right() < width as f32 - 8.0, "{d:?} at {width}: {frame:?}");
                    places.push(frame);
                }
                assert_eq!(places[0], places[1], "{d:?} at {width}: the switch moves with the figures");
                own_row.push(places[0].top() > 60.0);
            }
            assert!(own_row[0] && !own_row[own_row.len() - 1], "{d:?}: {own_row:?}");
            assert!(own_row.windows(2).all(|w| w[0] || !w[1]), "{d:?}: a row of its own only below one width: {own_row:?}");
        }
    }
}

const TITLE: &str = "GPU ACTIVITY";
/// Texts of the card's content: the overview's and the process table's empty state.
const CONTENT: &str = "Waiting for GPU activity";

/// Rule 256: the card is always on the GPU view, collapsed to its header row until a click
/// anywhere on that row, or the menu entry, opens it; open or not is a setting.
fn the_activity_card_folds(run: &mut Run) {
    for d in [Device::Cpu, Device::Disk] {
        run.show(d, 2, WIDE);
        assert_eq!(find(&run.settled(), TITLE).count(), 0, "{d:?}");
    }
    for (n, width) in [(1, WIDE), (2, WIDE), (2, NARROW)] {
        run.show(Device::Gpu, n, width);
        let before = run.state();
        let open = State { window: Window { gpu_activity_expanded: true, ..before.window.clone() }, dirty: true, ..before.clone() };
        let closed = State { dirty: true, ..before.clone() };
        let seen = run.settled();
        let title = one(&seen, TITLE);
        assert_eq!(find(&seen, CONTENT).count(), 0);
        // The strip of the other devices follows at once: its first label moves with the height.
        let strip = |seen: &[Seen]| seen.iter().filter(|s| s.at.left() > 250.0 && s.at.top() > title.bottom() && s.text == "CPU").map(|s| s.at.top()).fold(f32::NAN, f32::min);
        let collapsed_strip = strip(&seen);
        assert!(collapsed_strip - title.top() < 70.0, "{collapsed_strip} below {title:?}");

        // Left at the title, in the empty middle, at the chevron.
        for x in [title.left() + 3.0, (title.right() + width) / 2.0, width - 8.0 - 32.0] {
            let at = pos2(x, title.center().y);
            run.click(at, PointerButton::Primary);
            assert_eq!(run.state(), open, "opened at {at:?}, {n} GPUs, width {width}");
            let seen = run.settled();
            assert_eq!(one(&seen, TITLE), title, "the header row stays where it is");
            one(&seen, CONTENT);
            assert_eq!(find(&seen, "Hide").count(), 0, "no button beside the chevron");
            assert!(strip(&seen) > collapsed_strip + 300.0, "{n} GPUs, width {width}: the strip at {} instead of {collapsed_strip}", strip(&seen));
            run.click(at, PointerButton::Primary);
            assert_eq!(run.state(), closed, "collapsed at {at:?}");
            assert_eq!(find(&run.settled(), CONTENT).count(), 0);
        }
        // Below the header row of the open card a click does not collapse it.
        run.click(title.center(), PointerButton::Primary);
        let content = one(&run.settled(), CONTENT);
        run.click(pos2(title.center().x, content.bottom() + 20.0), PointerButton::Primary);
        assert_eq!(run.state(), open);

        // The menu entries say and do the same, on the plot of the card above.
        let plot = pos2(width - 100.0, 180.0);
        run.menu(plot, "Hide GPU activity");
        assert_eq!(run.state(), closed);
        run.menu(plot, "View GPU activity");
        assert_eq!(run.state(), open);
    }
}

/// "View GPU activity" from another device's page goes to the GPU with the card open.
fn the_menu_opens_the_card_from_elsewhere(run: &mut Run) {
    run.show(Device::Cpu, 1, WIDE);
    let before = run.state();
    // The GPU's card in the list on the left.
    let seen = run.settled();
    let card = seen.iter().filter(|s| s.text == "GPU" && s.at.left() < 240.0).map(|s| s.at.center()).next().expect("the GPU is listed");
    run.menu(card, "View GPU activity");
    assert_eq!(run.state(), State { device: Device::Gpu, window: Window { gpu_activity_expanded: true, ..before.window.clone() }, dirty: true, ..before });
    one(&run.settled(), CONTENT);
}

#[test]
fn the_gpu_and_disk_cards() {
    let _home = private_env();
    let mut run = Run::new();
    offered_from_two_on(&mut run);
    the_switch_does_what_the_menu_does(&mut run);
    the_switch_overlaps_nothing(&mut run, ["grouped", "separate"]);
    run.lang = Lang::De;
    the_switch_overlaps_nothing(&mut run, ["gruppiert", "einzeln"]);
    run.lang = Lang::En;
    the_activity_card_folds(&mut run);
    the_menu_opens_the_card_from_elsewhere(&mut run);
}
