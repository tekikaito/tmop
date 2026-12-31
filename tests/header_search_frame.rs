//! The header in the real app, without a window: the search field and the readouts' labels stay
//! where they are while the figures change (rule 257), and the pages below it have even margins
//! (rule 260). The figures are made up.
//!
//! One test in a file of its own: it points this process at a scratch folder, a Docker host
//! nobody listens on and a pipe name of its own, before the app reads any of them.

use eframe::egui::{self, pos2, vec2, Rect, Shape};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tmop::metrics::{DiskDrive, GpuAdapter, Snapshot};
use tmop::settings::Settings;
use tmop::testenv::TempDir;
use tmop::ui::{App, Launch, Page};

const LABELS: [&str; 4] = ["CPU", "RAM", "DISK", "GPU"];
/// The header's height: what lies below belongs to the page.
const HEADER: f32 = 72.0;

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

/// What a page of a 1320 x 800 window shows: its texts and cards, not the backdrop over the whole page.
fn extent(shape: &Shape, clip: Rect, out: &mut Rect) {
    let rect = match shape {
        Shape::Vec(v) => return v.iter().for_each(|s| extent(s, clip, out)),
        Shape::Text(t) if !t.galley.text().trim().is_empty() => Rect::from_min_size(t.pos, t.galley.size()),
        Shape::Rect(r) if r.fill.a() > 0 && (60.0..1320.0 - tmop::ui::RAIL_W).contains(&r.rect.width()) => r.rect,
        _ => return,
    };
    let page = Rect::from_min_max(pos2(tmop::ui::RAIL_W, HEADER), pos2(f32::INFINITY, 800.0 - 60.0));
    let seen = rect.intersect(clip);
    if seen.is_positive() && page.contains(seen.center()) {
        *out = out.union(seen);
    }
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
        header(&ctx, &mut app, 1320.0, [Some(9.0); 4]);
        let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1320.0, 800.0))), time: Some(ctx.input(|i| i.time) + 1.0), max_texture_side: Some(4096), ..Default::default() };
        let mut out = ctx.run_ui(input, |ui| eframe::App::ui(&mut app, ui, &mut eframe::Frame::_new_kittest()));
        out.textures_delta.clear();
        let mut seen = Rect::NOTHING;
        out.shapes.iter().for_each(|s| extent(&s.shape, s.clip_rect, &mut seen));
        let (left, right) = (seen.left() - tmop::ui::RAIL_W, 1320.0 - seen.right());
        if (left - tmop::ui::PAGE_PAD).abs() > 1.5 || (right - tmop::ui::PAGE_PAD).abs() > 1.5 {
            uneven.push(format!("{page:?}: {left} left, {right} right"));
        }
    }
    assert!(uneven.is_empty(), "{uneven:#?}");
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
