//! One frame of the real window, drawn without a window, with the background see-through and
//! opaque (#352): `App::ui` really puts the ground under the page and restyles the dialogs.
//!
//! One test in a file of its own: it points this process at a scratch folder, a Docker host
//! nobody listens on and a pipe name of its own, before the app reads any of them.

use eframe::egui::{self, epaint::ClippedShape, pos2, Color32, Pos2, Rect, Shape};
use tmop::settings::Settings;
use tmop::ui::{kit, theme::NORD, App, Launch, Page};

const WINDOW: Rect = Rect { min: pos2(0.0, 0.0), max: pos2(1200.0, 800.0) };

/// Private folders for everything the app reads or writes.
fn private_env() -> std::path::PathBuf {
    let home = std::env::temp_dir().join(format!("tmop-see-through-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    std::fs::create_dir_all(home.join("docker")).unwrap();
    for name in ["LOCALAPPDATA", "APPDATA", "HOME", "XDG_CONFIG_HOME", "XDG_DATA_HOME", "XDG_CACHE_HOME"] {
        std::env::set_var(name, &home);
    }
    std::env::set_var("DOCKER_CONFIG", home.join("docker"));
    std::env::set_var("DOCKER_HOST", "tcp://127.0.0.1:1");
    std::env::set_var("TMOP_TASKMGR_PIPE", format!("tmop-see-through-{}", std::process::id()));
    home
}

fn app(ctx: &egui::Context) -> App {
    let mut s = Settings::default();
    // Nord: no gradient, so without a ground the header is the first thing drawn.
    s.appearance.theme = "nord".into();
    s.appearance.background_transparency = true;
    s.appearance.background_opacity = 30;
    s.general.update_speed = "paused".into();
    s.general.check_for_updates = false;
    s.docker.hide_page = true;
    s.docker.engine_update_check = false;
    s.popout.mode = "off".into();
    // A screenshot run (none is taken this early) has no tray icon and no shortcut.
    let shot = tmop::shot::Plan::parse(&["--screenshot=unused.png".to_string(), "--wait=3600".to_string()]).unwrap();
    let launch = Launch { shot, transparent_window: true, start_page: Some(Page::Settings), ..Default::default() };
    App::new(&eframe::CreationContext::_new_kittest(ctx.clone()), s, String::new(), launch)
}

/// The shapes of a frame at `opacity` percent with a dialog open, and the fill dialogs get.
fn frame(ctx: &egui::Context, app: &mut App, opacity: u32) -> (Vec<ClippedShape>, Color32) {
    app.settings.appearance.background_opacity = opacity;
    let mut shapes = Vec::new();
    // A dialog is measured on its first frame and then fades in, on the clock given here.
    for _ in 0..4 {
        let time = Some(ctx.input(|i| i.time) + 1.0);
        let input = egui::RawInput { screen_rect: Some(WINDOW), time, max_texture_side: Some(4096), ..Default::default() };
        let mut out = ctx.run_ui(input, |ui| {
            eframe::App::ui(app, ui, &mut eframe::Frame::_new_kittest());
            kit::dialog(ui.ctx(), "see-through", |ui| ui.label("Run new task"));
        });
        out.textures_delta.clear();
        shapes = out.shapes;
    }
    (shapes, ctx.global_style().visuals.window_fill)
}

/// The shapes of the second of two frames with the pointer at `pointer` and no dialog.
fn page_frame(ctx: &egui::Context, app: &mut App, opacity: u32, pointer: Pos2) -> Vec<ClippedShape> {
    app.settings.appearance.background_opacity = opacity;
    let mut shapes = Vec::new();
    for _ in 0..2 {
        let time = Some(ctx.input(|i| i.time) + 1.0);
        let events = vec![egui::Event::PointerMoved(pointer)];
        let input = egui::RawInput { screen_rect: Some(WINDOW), time, events, max_texture_side: Some(4096), ..Default::default() };
        let mut out = ctx.run_ui(input, |ui| eframe::App::ui(app, ui, &mut eframe::Frame::_new_kittest()));
        out.textures_delta.clear();
        shapes = out.shapes;
    }
    shapes
}

/// Where `label` is written.
fn label_rect(shapes: &[ClippedShape], label: &str) -> Rect {
    let found = shapes.iter().find_map(|s| match &s.shape {
        Shape::Text(t) if t.galley.text() == label => Some(s.shape.visual_bounding_rect()),
        _ => None,
    });
    found.unwrap_or_else(|| panic!("{label} is not written"))
}

/// All rectangles in `shape`.
fn rects(shape: &Shape, out: &mut Vec<(Rect, Color32)>) {
    match shape {
        Shape::Vec(list) => list.iter().for_each(|s| rects(s, out)),
        Shape::Rect(r) => out.push((r.rect, r.fill)),
        _ => {}
    }
}

/// The rectangles of the ground's colour behind any of the section `names`.
fn grounds_behind(shapes: &[ClippedShape], names: &[Rect]) -> Vec<Rect> {
    let mut all = Vec::new();
    shapes.iter().for_each(|s| rects(&s.shape, &mut all));
    all.into_iter().filter(|(r, c)| *c == NORD.body && names.iter().any(|n| r.intersects(*n))).map(|(r, _)| r).collect()
}

/// #365: the section list of Settings stands on one rectangle over its whole width and height,
/// with a row hovered or not; at 100 % on none.
fn the_section_list_has_one_ground(ctx: &egui::Context, app: &mut App) {
    let away = WINDOW.center();
    let still = page_frame(ctx, app, 30, away);
    let names: Vec<Rect> = ["Appearance", "Graphs", "General", "About"].iter().map(|n| label_rect(&still, n)).collect();
    let ground = grounds_behind(&still, &names);
    assert_eq!(ground.len(), 1, "{ground:?}");
    // A row is 180 wide and starts 12 left of its name.
    let list = ground[0];
    for n in &names {
        let row = Rect::from_min_size(pos2(n.left() - 12.0, n.center().y - 17.0), egui::vec2(180.0, 34.0));
        assert!(list.expand(1.0).contains_rect(row), "{row:?} on {list:?}");
    }

    let hovered = page_frame(ctx, app, 30, names[2].center());
    let mut all = Vec::new();
    hovered.iter().for_each(|s| rects(&s.shape, &mut all));
    assert!(all.iter().any(|(r, c)| *c == NORD.hover && r.contains(names[2].center())), "the row is hovered");
    assert_eq!(grounds_behind(&hovered, &names), ground);

    let opaque = page_frame(ctx, app, 100, away);
    assert_eq!(grounds_behind(&opaque, &names), []);
}

/// Fills of the rectangles in `shape`.
fn fills(shape: &Shape, out: &mut Vec<Color32>) {
    match shape {
        Shape::Vec(list) => list.iter().for_each(|s| fills(s, out)),
        Shape::Rect(r) => out.push(r.fill),
        _ => {}
    }
}

fn has_fill(shapes: &[ClippedShape], c: Color32) -> bool {
    let mut all = Vec::new();
    shapes.iter().for_each(|s| fills(&s.shape, &mut all));
    all.contains(&c)
}

#[test]
fn the_window_draws_its_ground_only_while_see_through() {
    let home = private_env();
    let ctx = egui::Context::default();
    let mut app = app(&ctx);
    assert!(app.background.created);

    // From see-through to opaque and back, as the slider does.
    let (through, glass) = frame(&ctx, &mut app, 30);
    let (opaque, opaque_glass) = frame(&ctx, &mut app, 100);
    let (again, glass_again) = frame(&ctx, &mut app, 30);

    // The ground comes first, with the header, the status bar and the rail whole.
    for shapes in [&through, &again] {
        let Shape::Vec(ground) = &shapes[0].shape else { panic!("first drawn: {:?}", shapes[0].shape) };
        assert!(shapes[0].clip_rect.contains_rect(WINDOW));
        let Shape::Mesh(bars) = &ground[0] else { panic!("{:?}", ground[0]) };
        assert!(bars.vertices.iter().all(|v| v.color == NORD.body));
        let bars: Vec<Rect> = bars.vertices.chunks(4).map(|q| Rect::from_points(&q.iter().map(|v| v.pos).collect::<Vec<_>>())).collect();
        for (place, at) in [("header", pos2(600.0, 5.0)), ("rail", pos2(5.0, 400.0)), ("status bar", pos2(600.0, 795.0))] {
            assert!(bars.iter().any(|b| b.contains(at)), "{place}: {bars:?}");
        }
        assert!(!bars.iter().any(|b| b.contains(WINDOW.center())), "the page is not a bar: {bars:?}");
        assert!(ground.len() > 1, "the page's title and sections have one too");
    }
    // At 100 % the frame starts with what follows the ground otherwise: nothing was added.
    assert_eq!(opaque[0].shape, through[1].shape);
    assert_ne!(opaque[0].shape, Shape::Noop);

    // The dialog on screen is opaque while see-through and the usual glass at 100 %.
    assert_eq!((glass, glass_again), (NORD.window_fill(30), NORD.window_fill(30)));
    assert_eq!(opaque_glass, NORD.window_fill(100));
    assert!(glass.a() == 255 && opaque_glass.a() < 255);
    assert!(has_fill(&through, glass) && has_fill(&again, glass) && has_fill(&opaque, opaque_glass));
    assert!(!has_fill(&opaque, glass));

    the_section_list_has_one_ground(&ctx, &mut app);

    drop(app);
    let _ = std::fs::remove_dir_all(home);
}
