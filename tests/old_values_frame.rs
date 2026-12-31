//! What the pages and the popout show when no new sample comes (#426, rule 258), in the real app
//! without a window: old values stay where they are and are marked with their age, then they are
//! dashes, in English and in German. The readings and their age are made up.
//!
//! One test in a file of its own: it points this process at a scratch folder, a Docker host
//! nobody listens on and a pipe name of its own, before the app reads any of them.

use eframe::egui::{self, pos2, vec2, Color32, Pos2, Rect, Shape};
use tmop::i18n::Lang;
use tmop::metrics::age::Age;
use tmop::metrics::cpu_power::CpuPower;
use tmop::metrics::drive_temp::DriveTemp;
use tmop::metrics::{DiskDrive, GpuAdapter, GpuTemp, GpuTempKind, GpuThermal, History, Snapshot};
use tmop::process::ProcessRow;
use tmop::settings::Settings;
use tmop::testenv::TempDir;
use tmop::ui::{popout, App, Device, FrameData, Launch, Page, Smooth};

/// Every made-up measurement prints with one of these figures (the second where the memory is almost
/// full), and nothing else does.
const MARKED: [&str; 2] = ["73", "93"];

/// What the German pages say of now, in the words of [`Run::check`].
const GERMAN_CLAIMS: [&str; 10] = ["gerade nennenswert", "in Ordnung", "fast voll", "Kritisch", " belegt mit ", "ist die aktivste", "Arbeitsspeichers", "Keine Temperaturquelle", "keinen Takt pro Kern", "aktuellen Takt nicht"];

fn private_env() -> TempDir {
    let home = TempDir::new("old-values");
    std::fs::create_dir_all(home.join("docker")).unwrap();
    for name in ["LOCALAPPDATA", "APPDATA", "HOME", "XDG_CONFIG_HOME", "XDG_DATA_HOME", "XDG_CACHE_HOME"] {
        std::env::set_var(name, home.path());
    }
    std::env::set_var("DOCKER_CONFIG", home.join("docker"));
    std::env::set_var("DOCKER_HOST", "tcp://127.0.0.1:1");
    std::env::set_var("TMOP_TASKMGR_PIPE", format!("tmop-old-values-{}", std::process::id()));
    home
}

fn made_up() -> Snapshot {
    const GB: u64 = 1 << 30;
    let mut s = Snapshot { seq: 9, uptime: Some(std::time::Duration::from_secs(73)), process_count: Some(73), thread_count: Some(1073), handle_count: Some(2073), ..Default::default() };
    let c = &mut s.cpu;
    (c.name, c.logical_count) = ("Made-up CPU".into(), 4);
    (c.total_pct, c.kernel_pct, c.current_mhz, c.base_mhz, c.max_mhz) = (Some(73.0), Some(7.3), Some(1730), Some(3000), Some(5000));
    (c.per_core_pct, c.per_core_kernel_pct, c.per_core_mhz) = (vec![Some(73.0); 4], vec![Some(7.3); 4], vec![1730; 4]);
    c.power = Some(CpuPower { watts: 73.0, packages: vec![(0, 73.0)], source: "made up" });
    let m = &mut s.memory;
    (m.total, m.available, m.used_pct, m.cached) = (100 * GB, 27 * GB, Some(73.0), Some(GB * 173 / 100));
    (m.commit_used, m.commit_limit, m.swap_total, m.swap_used, m.hard_faults, m.pages_read) = (Some(GB * 73), Some(200 * GB), Some(9 * GB), Some(GB * 173 / 100), Some(73.0), Some(73.0));
    let d = &mut s.disk;
    (d.active_pct, d.read_bps, d.write_bps, d.space) = (Some(73.0), Some(73.0), Some(173.0), Some((GB, 2 * GB)));
    d.drives = (0..2)
        .map(|i| DiskDrive {
            id: format!("d{i}"),
            name: format!("Disk {i}"),
            title: format!("Disk {i} (Q:)"),
            active_pct: Some(73.0),
            read_bps: Some(73.0),
            write_bps: Some(173.0),
            temperature: Some(DriveTemp { c: 73.0, sensors: Vec::new(), warning_c: None, critical_c: None, source: "made up" }),
            ..Default::default()
        })
        .collect();
    let n = &mut s.network;
    (n.rx_bps, n.tx_bps, n.link_bps, n.utilization_pct) = (Some(73.0), Some(0.0), Some(1e9), Some(0.73));
    let g = &mut s.gpu;
    (g.utilization_pct, g.dedicated_used, g.dedicated_total, g.engines) = (Some(73.0), Some(GB * 173 / 100), Some(8 * GB), vec![("3D".into(), 73.0), ("Copy".into(), 7.3)]);
    g.adapters = (0..2)
        .map(|i| GpuAdapter {
            id: format!("g{i}"),
            name: format!("Made-up GPU {i}"),
            utilization_pct: Some(73.0),
            engines: vec![("3D".into(), 73.0)],
            dedicated_used: Some(GB * 173 / 100),
            dedicated_total: Some(8 * GB),
            temperature_c: Some(73.0),
            temps: vec![GpuTemp { kind: GpuTempKind::Gpu, c: 73.0, source: "made up" }],
            power_w: Some(73.0),
            clock_mhz: Some(1730),
            ..Default::default()
        })
        .collect();
    s.thermal.cpu = Some(("Package".into(), 73.0));
    s.thermal.zones = vec![("Zone".into(), 73.0)];
    s.thermal.gpu = vec![GpuThermal { label: "Made-up GPU".into(), kind: GpuTempKind::Gpu, c: 73.0, source: "made up", held: false }];
    s
}

/// A process list; its figures (61) are not those of the sample.
fn rows() -> Vec<ProcessRow> {
    let row = |pid, name: &str, cpu: f32| ProcessRow { pid, create_time: i64::from(pid), name: name.into(), has_window: true, cpu_pct: Some(cpu), private_working_set: Some(61 << 30), ..Default::default() };
    vec![row(100, "busy.made", 61.0), row(200, "calm.made", 6.1)]
}

/// The eased values once they have come to rest at `s`.
fn at_rest(s: &Snapshot) -> Smooth {
    Smooth {
        cpu: s.cpu.total_pct,
        kernel: s.cpu.kernel_pct,
        memory: s.memory.used_pct,
        disk: s.disk.active_pct,
        gpu: s.gpu.utilization_pct,
        thermal: s.thermal.max_c().unwrap_or(0.0),
        clock: s.cpu.current_mhz.map(|m| m as f32),
        net: s.network.utilization_pct,
        per_core: s.cpu.per_core_pct.clone(),
        per_core_mhz: s.cpu.per_core_mhz.iter().map(|m| *m as f32).collect(),
    }
}

#[derive(Clone, Debug)]
struct Seen {
    text: String,
    at: Rect,
    color: Color32,
}

impl Seen {
    fn is_mark(&self) -> bool {
        let text = self.text.to_lowercase();
        text.contains("12 s ago") || text.contains("vor 12 s")
    }
}

fn texts(shape: &Shape, clip: Rect, out: &mut Vec<Seen>) {
    match shape {
        Shape::Vec(v) => v.iter().for_each(|s| texts(s, clip, out)),
        Shape::Text(t) if !t.galley.text().trim().is_empty() => {
            let at = shape.visual_bounding_rect().intersect(clip);
            if at.is_positive() {
                let color = t.galley.job.sections.first().map_or(t.fallback_color, |s| s.format.color);
                let color = t.override_text_color.unwrap_or(if color == Color32::PLACEHOLDER { t.fallback_color } else { color });
                // As drawn: a text cut to its room ends in "…".
                let text = t.galley.rows.iter().map(|r| r.text()).collect::<String>();
                out.push(Seen { text, at, color });
            }
        }
        _ => {}
    }
}

enum View {
    Page(Page, Device, bool),
    Popout(Box<tmop::skin::Skin>),
    /// The compact mode, this high.
    Compact(f32),
}

fn same(a: &[Seen], b: &[Seen], what: &str) {
    let of = |s: &[Seen]| s.iter().map(|s| (s.text.clone(), s.at, s.color)).collect::<Vec<_>>();
    assert_eq!(of(a), of(b), "{what}");
}

struct Run {
    ctx: egui::Context,
    app: App,
    icons: tmop::ui::icons::IconCache,
    taken: Snapshot,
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
        s.window.performance_cpus_expanded = true;
        s.window.gpu_activity_expanded = true;
        // A screenshot run (none is taken this early) has no tray icon and no shortcut.
        let shot = tmop::shot::Plan::parse(&["--screenshot=unused.png".to_string(), "--wait=3600".to_string()]).unwrap();
        let launch = Launch { shot, start_page: Some(Page::Performance), ..Default::default() };
        let mut app = App::new(&eframe::CreationContext::_new_kittest(ctx.clone()), s, String::new(), launch);
        (app.caps.clocks, app.caps.thermal, app.caps.gpu_engines) = (true, true, true);
        app.perf.figure.on = true;
        Self { icons: tmop::ui::icons::IconCache::new(&ctx), ctx, app, taken: made_up(), lang: Lang::En }
    }

    /// `view` once it has come to rest.
    fn draw(&mut self, view: &View, width: f32, age: Age) -> Vec<Seen> {
        self.frames(5, view, width, age)
    }

    /// The last of `n` frames of `view`, half a second apart.
    fn frames(&mut self, n: usize, view: &View, width: f32, age: Age) -> Vec<Seen> {
        let (taken, rows) = (self.taken.clone(), rows());
        let snap = if age.is_gone() { taken.without_readings() } else { taken.clone() };
        let smooth = at_rest(&snap);
        let mut hist = History::new(60);
        for _ in 0..30 {
            hist.push(&taken);
        }
        let separated = matches!(view, View::Page(_, _, true));
        let height = if let View::Compact(h) = view { *h } else { 2400.0 };
        let mut seen = Vec::new();
        for _ in 0..n {
            let time = self.ctx.input(|i| i.time) + 0.5;
            let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, height))), time: Some(time), max_texture_side: Some(4096), ..Default::default() };
            let fd = FrameData { snap: &snap, taken: &taken, age, hist: &hist, rows: &rows, smooth: &smooth, pal: tmop::ui::theme::DARK, lang: self.lang, metric_colors: Default::default(), bloom: 0.0, phase: 0.0, glide: false, time, show_self: false, lasting: Default::default(), gpus_separated: separated, disks_separated: separated };
            let (app, icons) = (&mut self.app, &mut self.icons);
            let mut out = self.ctx.run_ui(input, |root| {
                egui::CentralPanel::default().show(root, |ui| match view {
                    View::Page(page, device, _) => {
                        (app.page, app.device) = (*page, *device);
                        match page {
                            Page::Summary => app.summary_page(ui, &fd),
                            Page::PowerFreq => app.power_page(ui, &fd),
                            Page::Processes => app.processes_page(ui, &fd),
                            _ => app.performance_page(ui, &fd),
                        }
                    }
                    View::Compact(_) => app.compact_page(ui, &fd),
                    View::Popout(skin) => {
                        popout::draw(ui, Rect::from_min_size(pos2(0.0, 0.0), popout::desired_size(skin)), skin, &fd, 0.9, false, tmop::platform::transparency::Corners::Square, &mut Default::default(), icons);
                    }
                });
            });
            out.textures_delta.clear();
            seen.clear();
            out.shapes.iter().for_each(|s| texts(&s.shape, s.clip_rect, &mut seen));
        }
        seen
    }

    fn check(&mut self, what: &str, view: &View, width: f32) {
        let what = format!("{what} at {width}, {:?}", self.lang);
        let now = self.draw(view, width, Age::Now);
        assert!(!now.iter().any(Seen::is_mark) && !now.is_empty(), "{what}: {now:?}");
        // The power plan is read beside the page: its answer must not come between two frames compared here.
        while self.app.pro.power.is_loading() {
            self.app.pro.power.poll();
            std::thread::sleep(std::time::Duration::from_millis(1));
        }

        // Old: a mark that covers nothing, everything else as it was and where it was.
        // The first frame looks like the next ones: no drawing opens again.
        let first = self.frames(1, view, width, Age::Old(12));
        let old = self.draw(view, width, Age::Old(12));
        same(&first, &old, &format!("{what}, old"));
        let marks: Vec<&Seen> = old.iter().filter(|s| s.is_mark()).collect();
        assert!(!marks.is_empty(), "{what}: no age in {old:?}");
        for m in &marks {
            for o in old.iter().filter(|o| o.at != m.at || o.text != m.text) {
                assert!(!m.at.shrink(1.5).intersects(o.at.shrink(1.5)), "{what}: {m:?} over {o:?}");
            }
        }
        for o in old.iter().filter(|o| !o.is_mark()) {
            assert!(now.iter().any(|n| n.text == o.text && n.at.min.distance(o.at.min) < 0.1), "{what}: {o:?} is new or has moved");
        }
        // The values are drawn differently from the same values of now.
        // A figure that is always faint cannot be fainter; the mark is all that tells.
        let faint = tmop::ui::theme::DARK.text_faint;
        for n in now.iter().filter(|n| ["73", "73%"].contains(&n.text.as_str()) && n.color != faint) {
            for o in old.iter().filter(|o| o.text == n.text && o.at.min.distance(n.at.min) < 0.1) {
                assert_ne!(n.color, o.color, "{what}: {o:?} looks like a value of now");
            }
        }

        // Gone: no old value, none as zero, and what is not a value stays where it was.
        let first = self.frames(1, view, width, Age::Gone(30));
        let gone = self.draw(view, width, Age::Gone(30));
        same(&first, &gone, &format!("{what}, gone"));
        for g in &gone {
            assert!(!MARKED.iter().any(|m| g.text.contains(m)) && !g.text.contains("NaN"), "{what}: {g:?} is an old value");
            assert!(!["0", "0%", "0 B/s", "0 B", "0.00 GHz", "0 \u{b0}C"].contains(&g.text.as_str()) || now.iter().any(|n| n.text == g.text && n.at == g.at), "{what}: {g:?} shows a value as zero");
        }
        let label = |s: &&Seen| s.text.chars().all(|c| c.is_uppercase() || c == ' ' || c == '?') && s.text.len() > 3;
        for n in now.iter().filter(label) {
            assert!(gone.iter().any(|g| g.text == n.text && g.at.min.distance(n.at.min) < 0.1), "{what}: {n:?} has moved or left");
        }

        // Nothing is said of now from what was read before.
        let (claims, said): (&[&str], &str) = match self.lang {
            Lang::De => (&GERMAN_CLAIMS, "Seit 30 s keine neuen Messwerte."),
            _ => (&["right now", "good", "almost full", "Critical", "is holding", "is the busiest", "of memory is in use", "No temperature source", "does not report"], "No new readings for 30 s."),
        };
        for claim in claims {
            assert!(!gone.iter().any(|g| g.text.contains(claim)), "{what}: {claim:?} in {gone:?}");
        }
        if matches!(view, View::Page(Page::Summary, ..) | View::Compact(_)) {
            // The narrow window has no room for the German sentence, which is in the tooltip there.
            let short = matches!(view, View::Compact(_)) && self.lang == Lang::De && gone.iter().any(|g| g.text == "Keine Messwerte");
            assert!(short || gone.iter().any(|g| g.text == said), "{what}: {gone:?}");
        }

        // The next sample: as before.
        let first = self.frames(1, view, width, Age::Now);
        let again = self.draw(view, width, Age::Now);
        same(&first, &again, &format!("{what}, again"));
        assert_eq!(again.iter().map(|s| (&s.text, s.color)).collect::<Vec<_>>(), now.iter().map(|s| (&s.text, s.color)).collect::<Vec<_>>(), "{what}");
    }
}

#[test]
fn old_values_are_marked_and_then_gone() {
    let _home = private_env();
    let mut run = Run::new();
    for lang in [Lang::En, Lang::De] {
        run.lang = lang;
        the_pages_and_the_popout(&mut run);
    }
}

fn the_pages_and_the_popout(run: &mut Run) {
    run.taken = made_up();
    run.app.perf.core_view = Default::default();
    // From less than the page gets in the smallest window TMOP allows (900 less the rail).
    for width in [780.0, 1000.0, 1300.0, 1800.0] {
        run.check("Summary", &View::Page(Page::Summary, Device::Cpu, false), width);
        run.check("Summary, separate", &View::Page(Page::Summary, Device::Cpu, true), width);
        run.check("Power", &View::Page(Page::PowerFreq, Device::Cpu, false), width);
        run.check("Processes", &View::Page(Page::Processes, Device::Cpu, false), width);
        for d in Device::ALL.into_iter().filter(|d| *d != Device::Docker) {
            run.check(d.title(run.lang), &View::Page(Page::Performance, d, false), width);
            run.check(&format!("{}, separate", d.title(run.lang)), &View::Page(Page::Performance, d, true), width);
        }
    }
    // The GPU page as on a system of the other kind, with or without figures per process.
    run.app.caps.proc.gpu ^= true;
    for width in [780.0, 1000.0, 1300.0, 1800.0] {
        run.check("GPU, other system", &View::Page(Page::Performance, Device::Gpu, false), width);
    }
    run.app.caps.proc.gpu ^= true;
    // The labels of the drawing beside the graph are faint with the values below them.
    let title = |run: &mut Run, age| {
        let label = if run.lang == Lang::De { "Aktivstes Modul" } else { "Busiest engine" };
        run.draw(&View::Page(Page::Performance, Device::Gpu, false), 1300.0, age).into_iter().find(|s| s.text == label).expect("the drawing's label")
    };
    let (now, old) = (title(run, Age::Now), title(run, Age::Old(12)));
    assert!(now.at == old.at && old.color == tmop::ui::theme::DARK.text_faint && now.color != old.color, "{now:?} {old:?}");
    // The panel around the page takes 16 of each: from the smallest window on, with and without a list.
    run.app.own_title_bar = false;
    for (width, height) in [(376.0, 184.0), (396.0, 544.0), (756.0, 544.0)] {
        run.check(&format!("compact mode, {height} high"), &View::Compact(height), width);
    }
    run.app.perf.core_view = tmop::ui::performance::CoreView::Heatmap;
    run.check("CPU, heatmap", &View::Page(Page::Performance, Device::Cpu, false), 1300.0);
    // The explanation opened by hand, then the page under pressure, which shows it by itself.
    run.app.summary.explain = true;
    for width in [780.0, 1000.0, 1300.0, 1800.0] {
        run.check("Summary, explained", &View::Page(Page::Summary, Device::Cpu, false), width);
    }
    run.app.summary.explain = false;
    (run.taken.memory.available, run.taken.memory.used_pct) = (7 << 30, Some(93.0));
    for width in [780.0, 1000.0, 1300.0, 1800.0] {
        run.check("Summary under pressure", &View::Page(Page::Summary, Device::Cpu, false), width);
    }
    // Only a CPU temperature, and no maximum clock.
    run.taken = made_up();
    run.taken.cpu.max_mhz = None;
    (run.taken.thermal.zones, run.taken.thermal.gpu) = (Vec::new(), Vec::new());
    run.taken.disk.drives.iter_mut().for_each(|d| d.temperature = None);
    run.taken.gpu.adapters.clear();
    run.check("only a CPU temperature", &View::Page(Page::Performance, Device::Thermal, false), 1300.0);
    run.check("no maximum clock", &View::Page(Page::PowerFreq, Device::Cpu, false), 1300.0);
    run.taken = made_up();
    let mut skins = tmop::skin::built_in();
    skins.push(popout::classic_skin(&tmop::ui::theme::DARK, &Default::default()));
    for skin in skins {
        run.check(&format!("popout {}", skin.id), &View::Popout(Box::new(skin)), 600.0);
    }
}
