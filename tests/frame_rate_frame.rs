//! Frames of the real window, drawn without a window: how long after each one `App::ui` asks egui
//! for the next (#419, rule 234).
//!
//! One test in a file of its own: it points this process at a scratch folder, a Docker host
//! nobody listens on and a pipe name of its own, before the app reads any of them.

use eframe::egui::{self, pos2, Rect};
use std::time::{Duration, Instant};
use tmop::settings::Settings;
use tmop::ui::{App, Launch, Page};

const WINDOW: Rect = Rect { min: pos2(0.0, 0.0), max: pos2(1200.0, 800.0) };

/// Private folders for everything the app reads or writes.
fn private_env() -> std::path::PathBuf {
    let home = std::env::temp_dir().join(format!("tmop-frame-rate-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    std::fs::create_dir_all(home.join("docker")).unwrap();
    for name in ["LOCALAPPDATA", "APPDATA", "HOME", "XDG_CONFIG_HOME", "XDG_DATA_HOME", "XDG_CACHE_HOME"] {
        std::env::set_var(name, &home);
    }
    std::env::set_var("DOCKER_CONFIG", home.join("docker"));
    std::env::set_var("DOCKER_HOST", "tcp://127.0.0.1:1");
    std::env::set_var("TMOP_TASKMGR_PIPE", format!("tmop-frame-rate-{}", std::process::id()));
    home
}

fn app(ctx: &egui::Context) -> App {
    let mut s = Settings::default();
    s.general.update_speed = "medium".into();
    s.general.check_for_updates = false;
    s.docker.hide_page = true;
    s.docker.engine_update_check = false;
    s.popout.mode = "off".into();
    // A screenshot run (none is taken this early) has no tray icon and no shortcut.
    let shot = tmop::shot::Plan::parse(&["--screenshot=unused.png".to_string(), "--wait=3600".to_string()]).unwrap();
    let launch = Launch { shot, start_page: Some(Page::Performance), ..Default::default() };
    App::new(&eframe::CreationContext::_new_kittest(ctx.clone()), s, String::new(), launch)
}

/// The next frame's delay and how long the app worked on this one, for 40 frames. Frames egui
/// wants at once (a sample came, a first frame) are left out: they say nothing about the rate.
fn delays(ctx: &egui::Context, app: &mut App) -> Vec<(Duration, Duration)> {
    let start = Instant::now();
    let mut found = Vec::new();
    while found.len() < 40 {
        assert!(start.elapsed() < Duration::from_secs(60), "only {} frames with a delay", found.len());
        let time = Some(ctx.input(|i| i.time) + 0.1);
        let input = egui::RawInput { screen_rect: Some(WINDOW), time, max_texture_side: Some(4096), ..Default::default() };
        let mut worked = Duration::ZERO;
        let mut out = ctx.run_ui(input, |ui| {
            let started = Instant::now();
            eframe::App::ui(app, ui, &mut eframe::Frame::_new_kittest());
            worked = started.elapsed();
        });
        out.textures_delta.clear();
        let delay = out.viewport_output[&egui::ViewportId::ROOT].repaint_delay;
        if !delay.is_zero() {
            found.push((delay, worked));
        }
    }
    found
}

#[test]
fn a_gliding_graph_gets_the_frame_rate_of_the_settings() {
    let home = private_env();
    let ctx = egui::Context::default();
    let mut app = app(&ctx);
    // The first samples, and whatever fades in at the start.
    let ready = Instant::now();
    while ready.elapsed() < Duration::from_secs(2) {
        delays(&ctx, &mut app);
    }

    for fps in [30, 60, 120] {
        app.settings.appearance.high_frequency_visuals = true;
        app.settings.appearance.frame_rate = fps;
        let every = Duration::from_secs(1) / fps;
        for (delay, worked) in delays(&ctx, &mut app) {
            // The app asks near the end of its work, which counts: half of it at the least. A frame
            // slower than the interval is followed by a rest instead.
            let longest = (every.saturating_sub(worked / 2)).max(worked / 2).max(Duration::from_millis(1));
            assert!(delay <= longest, "{fps} a second: the next frame {delay:?} after one that took {worked:?}");
            assert!(delay + worked >= every, "{fps} a second: too soon, {delay:?} after {worked:?}");
        }
    }

    // Nothing moves on its own: the app asks for no frame at the frame rate. What is left is the
    // look of the screenshot run every 50 ms (`src/shot.rs`), sooner than the app's heartbeat
    // (that one is tested in `src/ui/mod.rs`).
    app.settings.appearance.high_frequency_visuals = false;
    delays(&ctx, &mut app);
    let mut still: Vec<Duration> = delays(&ctx, &mut app).into_iter().map(|d| d.0).collect();
    still.sort();
    assert_eq!(still[still.len() / 2], Duration::from_millis(50), "{still:?}");

    drop(app);
    let _ = std::fs::remove_dir_all(home);
}
