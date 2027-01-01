//! The linked history of the Performance page in the real app, without a window: what a click on a chart, Esc and a menu do to
//! the held sample, and what stands where nothing was read. The data is made up, the clicks go to the headless context only.
//!
//! One test in a file of its own: it points this process at a scratch folder, a Docker host nobody listens on and a pipe
//! name of its own, before the app reads any of them.

use eframe::egui::{self, pos2, vec2, Event, Key, Modifiers, PointerButton, Pos2, Rect, Shape};
use std::time::Duration;
use tmop::i18n::Lang;
use tmop::metrics::drive_temp::DriveTemp;
use tmop::metrics::process_history::RankingSampler;
use tmop::metrics::{DiskDrive, GpuAdapter, History, Snapshot};
use tmop::process::ProcessRow;
use tmop::settings::Settings;
use tmop::testenv::TempDir;
use tmop::ui::{App, Device, FrameData, Launch, Page, Smooth};

const SAMPLES: usize = 60;
/// A point of every device's big chart, and one of the device cards in the list.
const CHART: Pos2 = pos2(700.0, 180.0);
const CARD: Pos2 = pos2(125.0, 46.0);

/// Private folders for everything the app reads or writes.
fn private_env() -> TempDir {
    let home = TempDir::new("linked-history");
    std::fs::create_dir_all(home.join("docker")).unwrap();
    for name in ["LOCALAPPDATA", "APPDATA", "HOME", "XDG_CONFIG_HOME", "XDG_DATA_HOME", "XDG_CACHE_HOME"] {
        std::env::set_var(name, home.path());
    }
    std::env::set_var("DOCKER_CONFIG", home.join("docker"));
    std::env::set_var("DOCKER_HOST", "tcp://127.0.0.1:1");
    std::env::set_var("TMOP_TASKMGR_PIPE", format!("tmop-linked-history-{}", std::process::id()));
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

/// Sample `i`: two GPUs and two drives, whose temperatures are only read in the last three samples.
fn sample(i: usize) -> Snapshot {
    let mut s = Snapshot { seq: i as u64, ..Default::default() };
    s.cpu.total_pct = Some(30.0);
    s.gpu.utilization_pct = Some(7.0);
    s.gpu.adapters = (0..2).map(|n| GpuAdapter { id: format!("g{n}"), name: format!("Made-up GPU {n}"), utilization_pct: Some(7.0), engines: vec![("3D".into(), 7.0)], ..Default::default() }).collect();
    (s.disk.active_pct, s.disk.read_bps, s.disk.write_bps) = (Some(7.0), Some(3.0), Some(1.0));
    let temperature = |c| (i + 3 >= SAMPLES).then(|| DriveTemp { c, sensors: Vec::new(), warning_c: None, critical_c: None, source: "made up" });
    s.disk.drives = (0..2).map(|n| DiskDrive { id: format!("d{n}"), name: format!("Disk {n}"), active_pct: Some(7.0), temperature: temperature(41.0), ..Default::default() }).collect();
    s.thermal.cpu = Some(("made up".into(), 55.0));
    s
}

struct Run {
    ctx: egui::Context,
    app: App,
    hist: History,
    snap: Snapshot,
    rows: Vec<ProcessRow>,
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
        let shot = tmop::shot::Plan::parse(&["--screenshot=unused.png".to_string(), "--wait=3600".to_string()]).unwrap();
        let launch = Launch { shot, start_page: Some(Page::Performance), ..Default::default() };
        let mut app = App::new(&eframe::CreationContext::_new_kittest(ctx.clone()), s, String::new(), launch);
        (app.caps.thermal, app.caps.gpu_engines, app.caps.proc.gpu, app.caps.proc.network) = (true, true, true, true);
        let (mut hist, mut ranked, second) = (History::new(SAMPLES), RankingSampler::default(), Some(Duration::from_secs(1)));
        let rows = vec![ProcessRow { pid: 4242, create_time: 1, name: "busy.exe".into(), cpu_pct: Some(12.0), gpu_pct: Some(5.0), private_working_set: Some(1 << 20), ..Default::default() }];
        for i in 0..SAMPLES {
            let (snap, t) = (sample(i), i as f64);
            let r = ranked.sample(&snap, &rows, t, second);
            hist.push_sample(&snap, t, second, r);
        }
        Self { ctx, app, hist, snap: sample(SAMPLES - 1), rows }
    }

    fn frame(&mut self, events: Vec<Event>) -> Vec<Seen> {
        let time = self.ctx.input(|i| i.time) + 0.1;
        let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1400.0, 2000.0))), time: Some(time), max_texture_side: Some(4096), events, ..Default::default() };
        let smooth = Smooth::default();
        let w = &self.app.settings.window;
        let fd = FrameData { snap: &self.snap, taken: &self.snap, age: Default::default(), hist: &self.hist, rows: &self.rows, smooth: &smooth, pal: tmop::ui::theme::DARK, metric_colors: Default::default(), bloom: 0.0, phase: 0.0, lang: Lang::En, glide: false, time, show_self: true, lasting: Default::default(), gpus_separated: w.gpus_separated, disks_separated: w.disks_separated };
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
        (0..3).for_each(|_| drop(self.frame(Vec::new())));
        self.frame(Vec::new())
    }

    fn show(&mut self, d: Device) -> Vec<Seen> {
        self.app.device = d;
        self.frame(vec![Event::PointerGone]);
        self.settled()
    }

    fn click(&mut self, at: Pos2, button: PointerButton) -> Vec<Seen> {
        self.frame(vec![Event::PointerMoved(at)]);
        for pressed in [true, false] {
            self.frame(vec![Event::PointerButton { pos: at, button, pressed, modifiers: Modifiers::NONE }]);
        }
        self.settled()
    }

    fn esc(&mut self) -> Vec<Seen> {
        for pressed in [true, false] {
            self.frame(vec![Event::Key { key: Key::Escape, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE }]);
        }
        self.settled()
    }
}

fn held(seen: &[Seen]) -> bool {
    seen.iter().any(|s| s.text.contains("Esc lets go"))
}

#[test]
fn a_click_holds_a_sample_and_esc_lets_go() {
    let _home = private_env();
    let mut run = Run::new();
    // On every device, also where the card behind the chart takes the click for its menu.
    for separate in [false, true] {
        (run.app.settings.window.gpus_separated, run.app.settings.window.disks_separated) = (separate, separate);
        for d in [Device::Cpu, Device::Memory, Device::Gpu, Device::Disk, Device::Network, Device::Thermal] {
            let what = format!("{d:?}, separate {separate}");
            assert!(!held(&run.show(d)), "{what}: held from the start");
            assert!(run.frame(vec![Event::PointerMoved(CHART)]).iter().chain(&run.settled()).any(|s| s.text.contains("click to hold")), "{what}: nothing under the pointer");
            assert!(held(&run.click(CHART, PointerButton::Primary)), "{what}: a click holds nothing");
            assert!(held(&run.show(Device::Cpu)) && held(&run.show(d)), "{what}: lost on another device");
            assert!(!held(&run.esc()), "{what}: Esc");
            // The held one again lets go too, and a right-click holds nothing.
            run.click(CHART, PointerButton::Primary);
            assert!(!held(&run.click(CHART, PointerButton::Primary)), "{what}: the second click");
            run.click(CHART, PointerButton::Secondary);
            assert!(!held(&run.esc()), "{what}: a right-click");
        }
    }

    // Esc and a click that close a menu do no more than that.
    run.app.settings.window.gpus_separated = false;
    run.show(Device::Gpu);
    run.click(CHART, PointerButton::Primary);
    let card = CARD + vec2(0.0, 164.0);
    let menu = |seen: &[Seen]| seen.iter().any(|s| s.text == "Show GPUs separately");
    assert!(menu(&run.click(card, PointerButton::Secondary)), "no menu");
    let seen = run.esc();
    assert!(!menu(&seen) && held(&seen), "Esc closes the menu only");
    assert!(!held(&run.esc()), "the next one lets go");
    run.click(card, PointerButton::Secondary);
    let seen = run.click(CHART, PointerButton::Primary);
    assert!(!menu(&seen) && !held(&seen), "the click closes the menu only");

    // A sensor that was read later than the sample has no reading there, never 0.
    run.show(Device::Thermal);
    let drive = |seen: &[Seen]| {
        let name = seen.iter().find(|s| s.text == "Disk 0").expect("the drive's chart").at;
        seen.iter().filter(|s| (s.at.center().y - name.center().y).abs() < 8.0 && s.at.left() > name.right()).min_by(|a, b| a.at.left().total_cmp(&b.at.left())).unwrap().text.clone()
    };
    assert!(drive(&run.settled()).starts_with("41"));
    assert_eq!(drive(&run.click(CHART, PointerButton::Primary)), "\u{2014}");
    // What no process had a reading of is not "nothing".
    let seen = run.show(Device::Disk);
    assert!(seen.iter().any(|s| s.text.starts_with("Not recorded")) && !seen.iter().any(|s| s.text == "Nothing measured"), "{seen:?}");
}
