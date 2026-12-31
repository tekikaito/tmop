//! The question before a signal that ends a process (rule 240), drawn by the real app without a window: it names
//! the signal and says what it means. Nothing is ever confirmed, so nothing is sent.
//!
//! One test in a file of its own: it points this process at a scratch folder before the app reads anything.

use eframe::egui::{self, pos2, Rect, Shape};
use std::path::PathBuf;
use tmop::process::{Action, ProcessRow, Signal};
use tmop::settings::Settings;
use tmop::ui::{App, Launch, Page};

const WINDOW: Rect = Rect { min: pos2(0.0, 0.0), max: pos2(1400.0, 900.0) };

fn private_env() -> PathBuf {
    let home = std::env::temp_dir().join(format!("tmop-signal-question-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    std::fs::create_dir_all(home.join("docker")).unwrap();
    for name in ["LOCALAPPDATA", "APPDATA", "HOME", "XDG_CONFIG_HOME", "XDG_DATA_HOME", "XDG_CACHE_HOME"] {
        std::env::set_var(name, &home);
    }
    std::env::set_var("DOCKER_CONFIG", home.join("docker"));
    std::env::set_var("DOCKER_HOST", "tcp://127.0.0.1:1");
    std::env::set_var("TMOP_TASKMGR_PIPE", format!("tmop-signal-question-{}", std::process::id()));
    home
}

fn texts(shape: &Shape, out: &mut Vec<String>) {
    match shape {
        Shape::Vec(list) => list.iter().for_each(|s| texts(s, out)),
        Shape::Text(t) => out.push(t.galley.text().to_string()),
        _ => {}
    }
}

/// Two frames (a new window is measured in the first); every text of the second.
fn draw(ctx: &egui::Context, app: &mut App) -> Vec<String> {
    let mut all = Vec::new();
    for _ in 0..2 {
        let input = egui::RawInput { screen_rect: Some(WINDOW), max_texture_side: Some(4096), ..Default::default() };
        let mut out = ctx.run_ui(input, |ui| eframe::App::ui(app, ui, &mut eframe::Frame::_new_kittest()));
        out.textures_delta.clear();
        all.clear();
        out.shapes.iter().for_each(|s| texts(&s.shape, &mut all));
    }
    all
}

#[test]
fn the_question_names_the_signal_and_says_what_it_means() {
    let home = private_env();
    let mut s = Settings::default();
    s.general.update_speed = "paused".into();
    s.general.check_for_updates = false;
    s.docker.hide_page = true;
    s.docker.engine_update_check = false;
    s.popout.mode = "off".into();
    // A screenshot run (none is taken this early) has no tray icon and no shortcut.
    let shot = tmop::shot::Plan::parse(&["--screenshot=unused.png".to_string(), "--wait=3600".to_string()]).unwrap();
    let launch = Launch { shot, start_page: Some(Page::Settings), ..Default::default() };
    let ctx = egui::Context::default();
    let mut app = App::new(&eframe::CreationContext::_new_kittest(ctx.clone()), s, String::new(), launch);
    // No process has this id.
    let row = ProcessRow { pid: 999_999_999, create_time: 1, name: "made-up".into(), ..Default::default() };

    let asked = [Signal::Term, Signal::Kill, Signal::Int, Signal::Hup, Signal::Quit];
    let with_words: Vec<Signal> = Signal::ALL.into_iter().filter(|s| s.meaning().is_some()).collect();
    assert_eq!(asked.to_vec(), with_words);
    // The others have no question: SIGSTOP is undone with SIGCONT, as Suspend, which does not ask either.
    // They are not requested here, because a request without a question is carried out.
    for signal in [Signal::Stop, Signal::Cont, Signal::Usr1, Signal::Usr2] {
        assert_eq!(signal.meaning(), None, "{}", signal.name());
    }
    for signal in asked {
        app.request(Action::Signal(signal), row.clone());
        let drawn = draw(&ctx, &mut app);
        let title = format!("Send {} to made-up (PID 999999999)?", signal.name());
        for want in [title.as_str(), signal.meaning().unwrap(), &format!("Send {}", signal.name()), "Cancel"] {
            assert!(drawn.iter().any(|t| t == want), "{}: {want:?} is not in {drawn:?}", signal.name());
        }
        assert!(!drawn.iter().any(|t| t.starts_with("End ")), "{drawn:?}");
    }

    drop(app);
    let _ = std::fs::remove_dir_all(home);
}
