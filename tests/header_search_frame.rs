//! The header in the real app, without a window: the search field and the readouts' labels stay
//! where they are while the figures change (rule 257), and the pages below it have even margins
//! (rule 260) and reach the status bar (rule 261). The figures are made up.
//!
//! One test in a file of its own: it points this process at a scratch folder, a Docker host
//! nobody listens on and a pipe name of its own, before the app reads any of them.

use eframe::egui::{self, pos2, vec2, Event, Rect, Shape, Vec2};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tmop::metrics::{DiskDrive, GpuAdapter, Snapshot};
use tmop::settings::Settings;
use tmop::testenv::TempDir;
use tmop::ui::{App, Launch, Page};

const LABELS: [&str; 4] = ["CPU", "RAM", "DISK", "GPU"];
/// The header's height: what lies below belongs to the page.
const HEADER: f32 = 72.0;
/// Where the wheel turns: over the part of a page that scrolls, right of any list beside it.
const WHEEL_X: f32 = 600.0;

/// Private folders for everything the app reads or writes.
fn private_env() -> TempDir {
    let home = TempDir::new("header-search");
    std::fs::create_dir_all(home.join("docker")).unwrap();
    for name in ["LOCALAPPDATA", "APPDATA", "HOME", "XDG_CONFIG_HOME", "XDG_DATA_HOME", "XDG_CACHE_HOME"] {
        std::env::set_var(name, home.path());
    }
    std::env::set_var("DOCKER_CONFIG", home.join("docker"));
    std::env::set_var("DOCKER_HOST", "tcp://127.0.0.1:1");
    std::env::set_var("TMOP_TASKMGR_PIPE", format!("tmop-header-search-{}", std::process::id()));
    home
}

fn texts(shape: &Shape, out: &mut Vec<(String, Rect)>) {
    match shape {
        Shape::Vec(v) => v.iter().for_each(|s| texts(s, out)),
        Shape::Text(t) if t.pos.y < HEADER && !t.galley.text().trim().is_empty() => out.push((t.galley.text().to_string(), Rect::from_min_size(t.pos, t.galley.size()))),
        _ => {}
    }
}

/// What a page of a window of `size` shows: its texts and cards, not the backdrop over the whole page.
/// `under`: the lower end of what is at [`WHEEL_X`].
fn extent(shape: &Shape, clip: Rect, size: Vec2, out: &mut Rect, under: &mut f32) {
    let rect = match shape {
        Shape::Vec(v) => return v.iter().for_each(|s| extent(s, clip, size, out, under)),
        Shape::Text(t) if !t.galley.text().trim().is_empty() => t.galley.rect.translate(t.pos.to_vec2()),
        Shape::Rect(r) if r.fill.a() > 0 && (60.0..size.x - tmop::ui::RAIL_W).contains(&r.rect.width()) => r.rect,
        _ => return,
    };
    let page = Rect::from_min_max(pos2(tmop::ui::RAIL_W, HEADER), pos2(f32::INFINITY, size.y - tmop::ui::STATUS_H));
    let seen = rect.intersect(clip);
    if seen.is_positive() && page.contains(seen.center()) {
        *out = out.union(seen);
        if seen.x_range().contains(WHEEL_X) {
            *under = under.max(seen.bottom());
        }
    }
}

/// One frame of a window of `size`: where the page's texts and cards are, and where those at
/// [`WHEEL_X`] end.
fn page_frame(ctx: &egui::Context, app: &mut App, size: Vec2, events: Vec<Event>) -> (Rect, f32) {
    let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), size)), time: Some(ctx.input(|i| i.time) + 1.0), max_texture_side: Some(4096), events, ..Default::default() };
    let mut out = ctx.run_ui(input, |ui| eframe::App::ui(app, ui, &mut eframe::Frame::_new_kittest()));
    out.textures_delta.clear();
    let (mut seen, mut under) = (Rect::NOTHING, 0.0);
    out.shapes.iter().for_each(|s| extent(&s.shape, s.clip_rect, size, &mut seen, &mut under));
    (seen, under)
}

/// Draws the page until it has what it reads from the computer. Until then it is a short page that says it is reading.
fn loaded(ctx: &egui::Context, app: &mut App, size: Vec2) {
    let began = Instant::now();
    loop {
        // The first frame asks for it, the next ones take it.
        page_frame(ctx, app, size, Vec::new());
        let (pro, inv) = (&app.pro, &app.pro.inv);
        let waiting = match app.page {
            Page::SystemInfo => inv.sysinfo.is_loading(),
            Page::AppHistory => pro.day_history.days.is_loading(),
            Page::StartupApps => inv.startup.is_loading(),
            Page::Services => inv.services.is_loading(),
            Page::Performance | Page::PowerFreq => pro.power.is_loading(),
            Page::Processes | Page::Connections => pro.conns.is_loading(),
            Page::InstalledApps => pro.apps.is_loading(),
            Page::Drivers => pro.drivers.is_loading(),
            Page::DiskSpace => pro.volumes.is_loading(),
            _ => false,
        };
        if !waiting {
            return;
        }
        assert!(began.elapsed() < Duration::from_secs(60), "{:?} is still reading", app.page);
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Turns the wheel over the page, and gives where what lies under the pointer ends once at rest.
fn wheel(ctx: &egui::Context, app: &mut App, size: Vec2, y: f32) -> f32 {
    // The second place is for pages whose tools take two rows.
    for at in [pos2(WHEEL_X, 230.0), pos2(WHEEL_X, 330.0)] {
        let turn = Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: vec2(0.0, y), modifiers: egui::Modifiers::NONE, phase: egui::TouchPhase::Move, source: egui::MouseWheelSource::Wheel };
        page_frame(ctx, app, size, vec![Event::PointerMoved(at)]);
        page_frame(ctx, app, size, vec![turn]);
        for _ in 0..8 {
            page_frame(ctx, app, size, Vec::new());
        }
    }
    page_frame(ctx, app, size, vec![Event::PointerGone]);
    page_frame(ctx, app, size, Vec::new()).1
}

/// The header's texts with CPU, RAM, disk and GPU at `figures` (`None`: no reading).
fn header(ctx: &egui::Context, app: &mut App, width: f32, figures: [Option<f32>; 4]) -> Vec<(String, Rect)> {
    let mut snap = Snapshot { seq: 1, ..Default::default() };
    snap.cpu.total_pct = figures[0];
    snap.memory.used_pct = figures[1];
    snap.disk.active_pct = figures[2];
    snap.disk.drives = vec![DiskDrive { id: "d".into(), name: "Disk 0".into(), ..Default::default() }];
    snap.gpu.utilization_pct = figures[3];
    snap.gpu.adapters = vec![GpuAdapter { id: "g".into(), name: "Made-up Graphics Adapter".into(), ..Default::default() }];
    app.sampler.shared.lock().unwrap().latest = Arc::new(snap);
    let mut seen = Vec::new();
    for _ in 0..3 {
        let time = Some(ctx.input(|i| i.time) + 1.0);
        let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(width, 800.0))), time, max_texture_side: Some(4096), ..Default::default() };
        let mut out = ctx.run_ui(input, |ui| eframe::App::ui(app, ui, &mut eframe::Frame::_new_kittest()));
        out.textures_delta.clear();
        seen.clear();
        out.shapes.iter().for_each(|s| texts(&s.shape, &mut seen));
    }
    seen
}

#[test]
fn the_search_field_stays_while_the_figures_change() {
    let _home = private_env();
    let ctx = egui::Context::default();
    let mut s = Settings::default();
    s.general.update_speed = "paused".into();
    s.general.check_for_updates = false;
    s.docker.hide_page = true;
    s.docker.engine_update_check = false;
    s.popout.mode = "off".into();
    // The figures are shown at once instead of gliding.
    s.appearance.high_frequency_visuals = false;
    // A screenshot run (none is taken this early) has no tray icon and no shortcut.
    let shot = tmop::shot::Plan::parse(&["--screenshot=unused.png".to_string(), "--wait=3600".to_string()]).unwrap();
    let launch = Launch { shot, start_page: Some(Page::Summary), ..Default::default() };
    let mut app = App::new(&eframe::CreationContext::_new_kittest(ctx.clone()), s, String::new(), launch);
    // Paused, the sampler takes one sample; after it nothing replaces the made-up ones.
    let began = Instant::now();
    while app.sampler.shared.lock().unwrap().latest.seq == 0 {
        assert!(began.elapsed() < Duration::from_secs(60), "no first sample");
        std::thread::sleep(Duration::from_millis(5));
    }

    let find = |seen: &[(String, Rect)], start: &str| {
        let hits: Vec<Rect> = seen.iter().filter(|s| s.0.starts_with(start)).map(|s| s.1).collect();
        assert_eq!(hits.len(), 1, "{start:?} once in {seen:?}");
        hits[0]
    };
    // Rule 259: the rail reaches the top, so the header's texts lie right of it, and none is the name.
    for own_title_bar in [true, false] {
        app.own_title_bar = own_title_bar;
        let seen = header(&ctx, &mut app, 1320.0, [Some(9.0); 4]);
        assert!(seen.iter().all(|(text, at)| text != "TMOP" && at.left() >= tmop::ui::RAIL_W), "{own_title_bar}: {seen:?}");
    }

    // Rule 260: every page begins and ends at the same distance from the rail and the window's edge.
    let mut uneven = Vec::new();
    let caps = app.caps;
    for page in Page::NAV.into_iter().chain([Page::Settings]).filter(|p| p.supported(&caps)) {
        app.page = page;
        loaded(&ctx, &mut app, vec2(1320.0, 800.0));
        header(&ctx, &mut app, 1320.0, [Some(9.0); 4]);
        let (seen, _) = page_frame(&ctx, &mut app, vec2(1320.0, 800.0), Vec::new());
        let (left, right) = (seen.left() - tmop::ui::RAIL_W, 1320.0 - seen.right());
        if (left - tmop::ui::PAGE_PAD).abs() > 1.5 || (right - tmop::ui::PAGE_PAD).abs() > 1.5 {
            uneven.push(format!("{page:?}: {left} left, {right} right"));
        }
    }
    assert!(uneven.is_empty(), "{uneven:#?}");

    // Rule 261: below, a page ends at that distance from the status bar, and one that scrolls is cut
    // off by the bar itself, not above it.
    // Without clocks Power has too few cards to fill the page.
    app.caps.clocks = true;
    let mut short = Vec::new();
    let scrolls = [Page::Summary, Page::Performance, Page::SystemInfo, Page::PowerFreq, Page::FlightRecorder, Page::DiskSpace, Page::Benchmarks, Page::Settings];
    let size = vec2(900.0, 600.0);
    let bar = size.y - tmop::ui::STATUS_H;
    // Docker is hidden here, and Summary stands in for it.
    for page in Page::NAV.into_iter().chain([Page::Settings]).filter(|p| p.supported(&caps) && *p != Page::Docker) {
        app.page = page;
        loaded(&ctx, &mut app, size);
        let mut nearest = f32::INFINITY;
        for turn in [20_000.0, -45.0, -45.0] {
            nearest = nearest.min(bar - wheel(&ctx, &mut app, size, turn));
        }
        let mut end = bar - wheel(&ctx, &mut app, size, -20_000.0);
        // System Info's cards lie in two columns, and the computer's rows decide which one is longer:
        // the page ends with the longer one, which need not be the one under the wheel.
        if page == Page::SystemInfo {
            end = bar - page_frame(&ctx, &mut app, size, Vec::new()).0.bottom();
        }
        // Back to the top, for what follows.
        wheel(&ctx, &mut app, size, 20_000.0);
        if (end - tmop::ui::PAGE_PAD).abs() > 1.5 || scrolls.contains(&page) && nearest > 1.0 {
            short.push(format!("{page:?}: {end} at its end, {nearest} while scrolling"));
        }
    }
    assert!(short.is_empty(), "{short:#?}");
    app.page = Page::Summary;

    let mut wrong = Vec::new();
    // From the narrowest window with readouts to one where the search has its full width.
    for width in [1100.0, 1200.0, 1366.0, 1600.0, 1920.0, 2560.0] {
        let first = header(&ctx, &mut app, width, [Some(9.0); 4]);
        let mut cases = vec![[Some(10.0); 4], [Some(100.0); 4], [None; 4], [Some(1048576.0); 4]];
        for i in 0..4 {
            // The last one stands for any text much wider than its room.
            for figure in [Some(10.0), Some(100.0), None, Some(1048576.0)] {
                let mut one = [Some(9.0); 4];
                one[i] = figure;
                cases.push(one);
            }
        }
        for figures in cases {
            let seen = header(&ctx, &mut app, width, figures);
            for text in ["Search processes", "Ctrl K"].into_iter().chain(LABELS) {
                let (was, is) = (find(&first, text), find(&seen, text));
                if was != is {
                    wrong.push(format!("{width} {figures:?}: {text:?} from {was:?} to {is:?}"));
                }
            }
            // Each figure is there, beside its label and clear of the next one.
            let mut values: Vec<&(String, Rect)> = seen.iter().filter(|s| s.0.ends_with('%') || s.0 == "\u{2014}").collect();
            values.sort_by(|a, b| a.1.left().total_cmp(&b.1.left()));
            assert_eq!(values.len(), 4, "{width} {figures:?}: {seen:?}");
            for (i, (text, at)) in values.iter().enumerate() {
                assert_eq!(*text, figures[i].map_or("\u{2014}".to_string(), |f| format!("{f:.0}%")));
                assert!(at.left() >= find(&seen, LABELS[i]).right(), "{width} {figures:?}: {text} over its label");
                assert!(i == 3 || at.right() < find(&seen, LABELS[i + 1]).left(), "{width} {figures:?}: {text} over the next label");
            }
        }
    }
    assert!(wrong.is_empty(), "{} moved, such as\n{}", wrong.len(), wrong[..wrong.len().min(8)].join("\n"));
}
