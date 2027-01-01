//! The themes' drawings in the real app, without a window (#460): at many window sizes no drawing
//! is under a text in English and in German, the switch in the settings and a see-through background take them away, and a
//! theme without drawings has none. The readings and the processes are made up.
//!
//! One test in a file of its own: it points this process at a scratch folder, a Docker host
//! nobody listens on and a pipe name of its own, before the app reads any of them.

use eframe::egui::{self, vec2, Pos2, Rect, Shape, ViewportId};
use std::collections::HashSet;
use std::sync::{Arc, Mutex};
use tmop::metrics::{GpuAdapter, History, Shared, Snapshot};
use tmop::process::ProcessRow;
use tmop::settings::Settings;
use tmop::testenv::TempDir;
use tmop::ui::{App, Launch, Page};

fn private_env() -> TempDir {
    let home = TempDir::new("decor");
    std::fs::create_dir_all(home.join("docker")).unwrap();
    for name in ["LOCALAPPDATA", "APPDATA", "HOME", "XDG_CONFIG_HOME", "XDG_DATA_HOME", "XDG_CACHE_HOME"] {
        std::env::set_var(name, home.path());
    }
    std::env::set_var("TMOP_TITLEBAR", "native");
    std::env::set_var("DOCKER_CONFIG", home.join("docker"));
    std::env::set_var("DOCKER_HOST", "tcp://127.0.0.1:1");
    std::env::set_var("TMOP_TASKMGR_PIPE", format!("tmop-decor-{}", std::process::id()));
    home
}

fn snapshot(cpu: f32) -> Snapshot {
    let mut s = Snapshot { seq: 1, ..Default::default() };
    s.cpu.total_pct = Some(cpu);
    s.cpu.per_core_pct = vec![Some(cpu); 16];
    // A busy processor alone has to last before the page reports it; full memory does not.
    (s.memory.total, s.memory.available, s.memory.used_pct) = if cpu > 90.0 { (32 << 30, 100 << 20, Some(99.7)) } else { (32 << 30, 17 << 30, Some(46.0)) };
    s.disk.active_pct = Some(8.0);
    s.gpu.adapters.push(GpuAdapter { id: "g".into(), name: "Made-up Graphics".into(), utilization_pct: Some(31.0), ..Default::default() });
    s
}

fn row(n: u32, name: &str) -> ProcessRow {
    ProcessRow { pid: 900_000_000 + n, create_time: 1, name: name.into(), description: Some(name.into()), cpu_pct: Some(9.0 - n as f32), private_working_set: Some(400 << 20), ..Default::default() }
}

struct Look<'a> {
    theme: &'a str,
    language: &'a str,
    page: Page,
    size: (f32, f32),
    on: bool,
    opacity: u32,
    cpu: f32,
}

type Triangle = [Pos2; 3];

/// The visible triangles of plain meshes, and the visible texts with their boxes.
fn frame(look: &Look) -> (Vec<Triangle>, Vec<(String, Rect)>) {
    let ctx = egui::Context::default();
    let mut s = Settings::default();
    s.general.update_speed = "paused".into();
    s.general.check_for_updates = false;
    s.docker.hide_page = true;
    s.docker.engine_update_check = false;
    s.popout.mode = "off".into();
    // Its thread makes its folder again, also after the test has removed the scratch folder.
    s.history.enabled = false;
    s.appearance.high_frequency_visuals = false;
    s.appearance.theme = look.theme.into();
    s.appearance.language = look.language.into();
    s.appearance.decorations = look.on;
    s.appearance.background_opacity = look.opacity as _;
    s.appearance.background_transparency = look.opacity < 100;
    let shot = tmop::shot::Plan::parse(&["--screenshot=unused.png".to_string(), "--wait=3600".to_string()]).unwrap();
    let launch = Launch { shot, start_page: Some(look.page), transparent_window: look.opacity < 100, ..Default::default() };
    let mut app = App::new(&eframe::CreationContext::_new_kittest(ctx.clone()), s, String::new(), launch);
    let mut history = History::new(60);
    history.push(&snapshot(look.cpu));
    let rows = ["Image Studio", "Web Browser", "Music Player", "Code Editor", "Chat", "Notes", "Calendar"].iter().enumerate().map(|(i, n)| row(i as u32, n)).collect();
    app.sampler.shared = Arc::new(Mutex::new(Shared { latest: Arc::new(snapshot(look.cpu)), history: Arc::new(history), processes: Arc::new(rows) }));
    let screen = Rect::from_min_size(Pos2::ZERO, vec2(look.size.0, look.size.1));
    let mut shapes = Vec::new();
    for n in 0..8 {
        let mut input = egui::RawInput { screen_rect: Some(screen), time: Some(f64::from(n) * 0.3), max_texture_side: Some(4096), ..Default::default() };
        let info = input.viewports.get_mut(&ViewportId::ROOT).unwrap();
        (info.native_pixels_per_point, info.inner_rect, info.outer_rect) = (Some(1.0), Some(screen), Some(screen));
        (info.maximized, info.minimized, info.fullscreen, info.focused) = (Some(false), Some(false), Some(false), Some(true));
        let mut out = ctx.run_ui(input, |ui| eframe::App::ui(&mut app, ui, &mut eframe::Frame::_new_kittest()));
        out.textures_delta.clear();
        shapes = out.shapes;
    }
    let (mut meshes, mut texts) = (Vec::new(), Vec::new());
    for c in &shapes {
        collect(&c.shape, c.clip_rect, &mut meshes, &mut texts);
    }
    (meshes, texts)
}

fn collect(shape: &Shape, clip: Rect, meshes: &mut Vec<Triangle>, texts: &mut Vec<(String, Rect)>) {
    match shape {
        Shape::Vec(list) => list.iter().for_each(|s| collect(s, clip, meshes, texts)),
        Shape::Mesh(m) => meshes.extend(m.indices.chunks(3).map(|t| [0, 1, 2].map(|i| m.vertices[t[i] as usize])).filter(|t| t.iter().any(|v| v.color.a() > 0)).map(|t| t.map(|v| v.pos)).filter(|t| clip.intersects(Rect::from_points(t)))),
        Shape::Text(t) => {
            let r = t.visual_bounding_rect().intersect(clip);
            if r.is_positive() && !t.galley.text().trim().is_empty() {
                texts.push((t.galley.text().to_string(), r));
            }
        }
        _ => {}
    }
}

/// Whether the triangle and the rectangle share an area: no edge of either separates them.
fn meet(t: &Triangle, r: Rect) -> bool {
    let corners = [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom()];
    let mut axes = vec![vec2(1.0, 0.0), vec2(0.0, 1.0)];
    axes.extend((0..3).map(|i| (t[(i + 1) % 3] - t[i]).rot90()).filter(|a| a.length() > 1e-3));
    axes.iter().all(|a| {
        let span = |points: &[Pos2]| points.iter().map(|p| p.to_vec2().dot(*a)).fold((f32::MAX, f32::MIN), |s, v| (s.0.min(v), s.1.max(v)));
        let (a, b) = (span(t), span(&corners));
        a.0 < b.1 && b.0 < a.1
    })
}

fn key(t: &Triangle) -> [u32; 6] {
    [t[0].x, t[0].y, t[1].x, t[1].y, t[2].x, t[2].y].map(f32::to_bits)
}

/// The triangles that are only there with the drawings on, and the texts of that frame.
fn drawings(look: Look) -> (Vec<Triangle>, Vec<(String, Rect)>) {
    let without: HashSet<_> = frame(&Look { on: false, ..look }).0.iter().map(key).collect();
    let (with, texts) = frame(&Look { on: true, ..look });
    (with.into_iter().filter(|t| !without.contains(&key(t))).collect(), texts)
}

#[test]
fn drawings_keep_away_from_texts_and_can_be_switched_off() {
    let _home = private_env();
    let themes: Vec<String> = tmop::palette::built_in().into_iter().filter(|p| p.palette.decor.is_some()).map(|p| p.id).collect();
    assert_eq!(themes.len(), 9);
    let sizes = [(1280.0, 860.0), (900.0, 560.0), (1040.0, 700.0), (1584.0, 877.0), (1920.0, 1040.0), (2560.0, 1400.0), (1180.0, 1300.0)];
    // One theme after the other at the same time: every app has a context of its own.
    std::thread::scope(|scope| {
        for theme in &themes {
            scope.spawn(move || {
                for (language, page) in ["en", "de"].into_iter().flat_map(|l| [(l, Page::Summary), (l, Page::Performance)]) {
                    for size in sizes {
                        let look = Look { theme, language, page, size, on: true, opacity: 100, cpu: 11.0 };
                        let (shapes, texts) = drawings(look);
                        assert!(texts.len() > 20, "{theme} {language} {page:?} {size:?}: the page is not there");
                        assert_eq!(texts.iter().any(|t| t.0 == "\u{dc}bersicht"), language == "de", "{theme} {page:?} {size:?}: not in {language}");
                        if size == sizes[0] {
                            assert!(!shapes.is_empty(), "{theme} {language} {page:?}: no drawing");
                        }
                        for (text, rect) in &texts {
                            // One unit is the soft edge.
                            assert!(!shapes.iter().any(|t| meet(t, rect.shrink(1.0))), "{theme} {language} {page:?} {size:?}: a drawing is at {text:?} {rect:?}");
                        }
                    }
                }
            });
        }
    });
    // Under pressure the page is for what is wrong.
    let shown = |cpu| drawings(Look { theme: "forest", language: "en", page: Page::Summary, size: sizes[0], on: true, opacity: 100, cpu }).0.len();
    assert!(shown(11.0) > 0);
    assert_eq!(shown(99.0), 0);
    // See-through, the page's ground has no drawings: what is behind the window shows there.
    let through = drawings(Look { theme: "forest", language: "en", page: Page::Performance, size: sizes[0], on: true, opacity: 60, cpu: 11.0 }).0;
    assert!(through.is_empty(), "{}", through.len());
    // The other themes have none, whatever the switch says.
    for theme in ["dark", "light", "classic-dark"] {
        for page in [Page::Summary, Page::Performance] {
            assert!(drawings(Look { theme, language: "en", page, size: sizes[0], on: true, opacity: 100, cpu: 11.0 }).0.is_empty(), "{theme} {page:?}");
        }
    }
}
