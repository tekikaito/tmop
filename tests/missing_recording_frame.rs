//! A right click on a recording whose file is gone (rule 239), in the real app without a window: nothing is asked of the
//! system and the status line names the path. With the file there, the request is made as before.
//!
//! One test in a file of its own: it points this process at a scratch folder before the app reads anything.

use eframe::egui::{self, pos2, Event, PointerButton, Pos2, Rect, Shape};
use std::path::PathBuf;
use tmop::platform::outside::{self, Request};
use tmop::settings::Settings;
use tmop::ui::{App, Launch, Page};

const WINDOW: Rect = Rect { min: pos2(0.0, 0.0), max: pos2(1400.0, 900.0) };

fn private_env() -> PathBuf {
    let home = std::env::temp_dir().join(format!("tmop-missing-recording-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    std::fs::create_dir_all(home.join("docker")).unwrap();
    for name in ["LOCALAPPDATA", "APPDATA", "HOME", "XDG_CONFIG_HOME", "XDG_DATA_HOME", "XDG_CACHE_HOME"] {
        std::env::set_var(name, &home);
    }
    std::env::set_var("DOCKER_CONFIG", home.join("docker"));
    std::env::set_var("DOCKER_HOST", "tcp://127.0.0.1:1");
    std::env::set_var("TMOP_TASKMGR_PIPE", format!("tmop-missing-recording-{}", std::process::id()));
    home
}

/// Where `text` is drawn.
fn place(shape: &Shape, text: &str) -> Option<Pos2> {
    match shape {
        Shape::Vec(list) => list.iter().find_map(|s| place(s, text)),
        Shape::Text(t) if t.galley.text() == text => Some(t.pos),
        _ => None,
    }
}

/// A frame of the app; gives where `text` is drawn.
fn frame(ctx: &egui::Context, app: &mut App, events: Vec<Event>, text: &str) -> Option<Pos2> {
    // Short: a press of more than 0.8 s is no click.
    let time = Some(ctx.input(|i| i.time) + 0.1);
    let input = egui::RawInput { screen_rect: Some(WINDOW), time, max_texture_side: Some(4096), events, ..Default::default() };
    let mut out = ctx.run_ui(input, |ui| eframe::App::ui(app, ui, &mut eframe::Frame::_new_kittest()));
    out.textures_delta.clear();
    out.shapes.iter().find_map(|s| place(&s.shape, text))
}

fn right_click(ctx: &egui::Context, app: &mut App, pos: Pos2) {
    let press = |pressed| Event::PointerButton { pos, button: PointerButton::Secondary, pressed, modifiers: egui::Modifiers::NONE };
    for events in [vec![Event::PointerMoved(pos)], vec![press(true)], vec![press(false)]] {
        frame(ctx, app, events, "");
    }
}

#[test]
fn a_recording_that_is_gone_is_said_and_not_asked_for() {
    let home = private_env();
    let folder = home.join("recordings");
    std::fs::create_dir_all(&folder).unwrap();
    let name = "tmop-20261231-120000.csv";
    let file = folder.join(name);
    std::fs::write(&file, "made up").unwrap();
    let mut s = Settings::default();
    s.general.update_speed = "paused".into();
    s.general.check_for_updates = false;
    s.general.recording_folder = folder.display().to_string();
    s.docker.hide_page = true;
    s.docker.engine_update_check = false;
    s.popout.mode = "off".into();
    // A screenshot run (none is taken this early) has no tray icon and no shortcut.
    let shot = tmop::shot::Plan::parse(&["--screenshot=unused.png".to_string(), "--wait=3600".to_string()]).unwrap();
    let launch = Launch { shot, start_page: Some(Page::FlightRecorder), ..Default::default() };
    let ctx = egui::Context::default();
    let mut app = App::new(&eframe::CreationContext::_new_kittest(ctx.clone()), s, String::new(), launch);

    frame(&ctx, &mut app, vec![], name);
    let row = frame(&ctx, &mut app, vec![], name).expect("the recording is listed") + egui::vec2(4.0, 4.0);
    outside::take();
    right_click(&ctx, &mut app, row);
    assert_eq!(outside::take(), [Request::Reveal(file.clone())]);
    assert_eq!(app.status, "");

    std::fs::remove_file(&file).unwrap();
    right_click(&ctx, &mut app, row);
    assert_eq!(outside::take(), []);
    let words = format!("This recording is no longer at {}", file.display());
    assert_eq!(app.status, words);
    assert!(frame(&ctx, &mut app, vec![], &words).is_some(), "the status line shows it");
    assert!(frame(&ctx, &mut app, vec![], name).is_none(), "the list is read again");

    drop(app);
    let _ = std::fs::remove_dir_all(home);
}
