//! A name in another script in the real app (#397), without a window: first boxes, then the
//! characters, from a font in this test's own fonts folder.
//!
//! One test in a file of its own: it points this process at a scratch folder, a Docker host
//! nobody listens on and a pipe name of its own, before the app reads any of them. Windows only:
//! elsewhere the search also looks in fixed folders, and no test reads the fonts of the machine.
#![cfg(windows)]

use eframe::egui::{self, FontId};
use std::time::{Duration, Instant};
use tmop::settings::Settings;
use tmop::testenv::TempDir;
use tmop::ui::{theme, App, Launch, Page};

/// Inter with a `cmap` that has only 中, shown as Inter's glyph 5: the new table is put behind
/// the file and the directory points to it.
fn font() -> Vec<u8> {
    let mut b = theme::INTER.to_vec();
    let at = b.len() as u32;
    let record = (0..b[5] as usize).map(|i| 12 + 16 * i).find(|r| &b[*r..r + 4] == b"cmap").unwrap();
    let cmap = [1u32, 3 << 16 | 10, 12, 12 << 16, 28, 0, 1, 0x4E2D, 0x4E2D, 5].map(u32::to_be_bytes).concat();
    b[record + 8..record + 12].copy_from_slice(&at.to_be_bytes());
    b[record + 12..record + 16].copy_from_slice(&(cmap.len() as u32).to_be_bytes());
    b.extend(cmap);
    b
}

/// One frame as eframe runs it; whether 中 is shown in it, in the text and the number font.
fn frame(ctx: &egui::Context, app: &mut App) -> [bool; 2] {
    let mut input = egui::RawInput::default();
    eframe::App::raw_input_hook(app, ctx, &mut input);
    let mut shown = [false; 2];
    ctx.run_ui(input, |ui| {
        shown = [theme::ui(14.0), theme::mono(14.0)].map(|font: FontId| ui.ctx().fonts_mut(|f| f.has_glyph(&font, '中')));
    })
    .drop_without_applying_deltas();
    shown
}

#[test]
fn a_missing_character_is_shown_once_its_font_is_found() {
    let home = TempDir::new("glyph");
    std::fs::create_dir_all(home.join("docker")).unwrap();
    std::fs::create_dir_all(home.join("Fonts")).unwrap();
    std::fs::write(home.join("Fonts").join("made-up.ttf"), font()).unwrap();
    for name in ["LOCALAPPDATA", "APPDATA", "WINDIR"] {
        std::env::set_var(name, home.path());
    }
    std::env::set_var("DOCKER_CONFIG", home.join("docker"));
    std::env::set_var("DOCKER_HOST", "tcp://127.0.0.1:1");
    std::env::set_var("TMOP_TASKMGR_PIPE", format!("tmop-glyph-{}", std::process::id()));

    let ctx = egui::Context::default();
    let mut s = Settings::default();
    s.general.update_speed = "paused".into();
    s.general.check_for_updates = false;
    s.docker.hide_page = true;
    s.docker.engine_update_check = false;
    s.popout.mode = "off".into();
    // A screenshot run (none is taken this early) has no tray icon and no shortcut.
    let shot = tmop::shot::Plan::parse(&["--screenshot=unused.png".to_string(), "--wait=3600".to_string()]).unwrap();
    let launch = Launch { shot, start_page: Some(Page::Summary), ..Default::default() };
    let mut app = App::new(&eframe::CreationContext::_new_kittest(ctx.clone()), s, String::new(), launch);

    assert_eq!(frame(&ctx, &mut app), [false; 2], "the first frame does not wait for a font");
    let end = Instant::now() + Duration::from_secs(60);
    while frame(&ctx, &mut app) != [true; 2] {
        assert!(Instant::now() < end, "the font is not found");
        std::thread::sleep(Duration::from_millis(10));
    }
}
