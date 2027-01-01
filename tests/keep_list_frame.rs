//! The list of clean-up candidates in the real app (rule 115), without a window. The switch: the
//! check at the start, the click in Settings, and what a save does with a switch another TMOP
//! flipped. The page: a scan and a finished delete, up to the file.
//!
//! One test in a file of its own: it points this process at a scratch folder, a Docker host
//! nobody listens on and a pipe name of its own, before the app reads any of them.

use eframe::egui::{self, pos2, Event, Pos2, Rect, Shape};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tmop::pro::candidates::saved::{self, LastScan};
use tmop::pro::diskdelete::{Mode, Report, Target};
use tmop::pro::diskspace::Tree;
use tmop::settings::{self, Settings};
use tmop::ui::disk_cleanup::DiskMode;
use tmop::ui::disk_delete::{apply_report, JobOut};
use tmop::ui::{App, Launch, Page};

/// High enough for the whole Settings page, so nothing has to be scrolled.
const WINDOW: Rect = Rect { min: pos2(0.0, 0.0), max: pos2(1200.0, 9000.0) };

/// Private folders for everything the app reads or writes.
fn private_env() -> PathBuf {
    let home = std::env::temp_dir().join(format!("tmop-keep-list-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    std::fs::create_dir_all(home.join("docker")).unwrap();
    for name in ["LOCALAPPDATA", "APPDATA", "HOME", "XDG_CONFIG_HOME", "XDG_DATA_HOME", "XDG_CACHE_HOME"] {
        std::env::set_var(name, &home);
    }
    std::env::set_var("DOCKER_CONFIG", home.join("docker"));
    std::env::set_var("DOCKER_HOST", "tcp://127.0.0.1:1");
    std::env::set_var("TMOP_TASKMGR_PIPE", format!("tmop-keep-list-{}", std::process::id()));
    home
}

fn app(ctx: &egui::Context) -> App {
    let mut s = Settings::default();
    s.general.update_speed = "paused".into();
    s.general.check_for_updates = false;
    s.docker.hide_page = true;
    s.docker.engine_update_check = false;
    s.popout.mode = "off".into();
    // A screenshot run (none is taken this early) has no tray icon and no shortcut.
    let shot = tmop::shot::Plan::parse(&["--screenshot=unused.png".to_string(), "--wait=3600".to_string()]).unwrap();
    let launch = Launch { shot, start_page: Some(Page::Settings), ..Default::default() };
    App::new(&eframe::CreationContext::_new_kittest(ctx.clone()), s, String::new(), launch)
}

/// Where `text` is drawn.
fn place(shape: &Shape, text: &str) -> Option<Pos2> {
    match shape {
        Shape::Vec(list) => list.iter().find_map(|s| place(s, text)),
        Shape::Text(t) if t.galley.text() == text => Some(t.pos),
        _ => None,
    }
}

/// A frame of the app; gives where the label of the switch is.
fn frame(ctx: &egui::Context, app: &mut App, events: Vec<Event>) -> Option<Pos2> {
    // Short: a press of more than 0.8 s is no click.
    let time = Some(ctx.input(|i| i.time) + 0.1);
    let input = egui::RawInput { screen_rect: Some(WINDOW), time, max_texture_side: Some(4096), events, ..Default::default() };
    let mut out = ctx.run_ui(input, |ui| eframe::App::ui(app, ui, &mut eframe::Frame::_new_kittest()));
    out.textures_delta.clear();
    out.shapes.iter().find_map(|s| place(&s.shape, saved::SWITCH))
}

/// Clicks along the row of the switch until `done`; whether that came.
fn click(ctx: &egui::Context, app: &mut App, done: &dyn Fn(&App) -> bool) -> bool {
    let press = |pos, pressed| Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
    frame(ctx, app, vec![]);
    let label = frame(ctx, app, vec![]).expect("the switch is on the page");
    // At the right end of the row, somewhere below the label's top.
    for dy in (0..80).step_by(8) {
        for x in (600..1200).rev().step_by(12) {
            let pos = pos2(x as f32, label.y + dy as f32);
            for events in [vec![Event::PointerMoved(pos)], vec![press(pos, true)], vec![press(pos, false)]] {
                frame(ctx, app, events);
            }
            if done(app) {
                return true;
            }
        }
    }
    false
}

/// What the settings file says.
fn stored(on: bool) {
    let path = settings::default_path();
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, format!("{{\"version\":1,\"candidates\":{{\"keepList\":{on}}}}}")).unwrap();
}

fn put_a_list(list: &Path) {
    std::fs::create_dir_all(list.parent().unwrap()).unwrap();
    std::fs::write(list, "a list").unwrap();
}

fn wait_until_gone(list: &Path, what: &str) {
    let began = Instant::now();
    while list.exists() {
        assert!(began.elapsed() < Duration::from_secs(30), "{what}: the list is still there");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn the_app_follows_the_switch_for_the_list_of_candidates() {
    let home = private_env();
    let (list, file) = (saved::default_path(), settings::default_path());
    assert!(list.starts_with(&home) && file.starts_with(&home), "the folders of this PC: {list:?} {file:?}");
    let on_disk = || saved::is_on(&settings::default_path());

    // At the start: switched off, a list that is there goes.
    stored(false);
    put_a_list(&list);
    let ctx = egui::Context::default();
    let mut app = app(&ctx);
    wait_until_gone(&list, "at the start");

    // Another TMOP switched it on: a save of something else here does not undo that.
    stored(true);
    put_a_list(&list);
    app.settings.window.always_on_top = !app.settings.window.always_on_top;
    app.settings_dirty = true;
    frame(&ctx, &mut app, vec![]);
    assert!(!app.settings_dirty, "it was saved");
    assert_eq!((on_disk(), app.settings.candidates.keep_list, app.status.as_str()), (Some(true), true, ""));

    // Settings that cannot be saved: the switch shows what is stored, and the list stays.
    app.settings.read_only = true;
    assert!(click(&ctx, &mut app, &|a| !a.status.is_empty()), "the switch was not clicked");
    assert!(app.status.starts_with("Could not save settings"), "{}", app.status);
    assert_eq!((on_disk(), app.settings.candidates.keep_list), (Some(true), true));
    app.settings.read_only = false;
    // That click is not kept for later either: what another TMOP says since counts.
    stored(false);
    app.save_settings();
    assert_eq!((on_disk(), app.settings.candidates.keep_list, list.exists()), (Some(false), false, true));

    // Switched on with a click: saved, and a list that is there stays.
    assert!(click(&ctx, &mut app, &|a| a.settings.candidates.keep_list), "the switch was not clicked");
    assert_eq!((on_disk(), list.exists()), (Some(true), true));
    // Switched off: saved, and the list goes.
    assert!(click(&ctx, &mut app, &|a| !a.settings.candidates.keep_list), "the switch was not clicked");
    assert_eq!(on_disk(), Some(false));
    wait_until_gone(&list, "switched off");

    // A click that cannot be saved, after another TMOP switched it on: what is stored counts, not what was
    // shown here before the click.
    stored(true);
    app.settings.read_only = true;
    app.status.clear();
    assert!(click(&ctx, &mut app, &|a| !a.status.is_empty()), "the switch was not clicked");
    assert_eq!((on_disk(), app.settings.candidates.keep_list), (Some(true), true));

    // Settings of a newer TMOP: what is stored is not known, so the click changes nothing.
    std::fs::write(&file, r#"{"version":99}"#).unwrap();
    app.status.clear();
    assert!(click(&ctx, &mut app, &|a| !a.status.is_empty()), "the switch was not clicked");
    assert_eq!((on_disk(), app.settings.candidates.keep_list), (None, true));
    app.settings.read_only = false;

    stored(true);
    // The page is German, the list is for programs and stays English (rule 226).
    let mut lists = Vec::new();
    for language in ["en", "de"] {
        let _ = std::fs::remove_file(&list);
        app.settings.appearance.language = language.into();
        app.pro.disk_mode = DiskMode::Analyze;
        the_page_writes_what_it_worked_out(&ctx, &mut app, &home.join("films"));
        lists.push(std::fs::read_to_string(&list).unwrap());
    }
    // Only the times differ.
    let words = |t: &str| t.replace(|c: char| c.is_ascii_digit(), "");
    assert_eq!(words(&lists[0]), words(&lists[1]));
    let written = lists.pop().unwrap();
    let c = tmop::i18n::Catalog::read(tmop::i18n::Lang::De.file().unwrap(), tmop::i18n::TABLE, tmop::i18n::Lang::De.forms());
    let german: Vec<&str> = tmop::i18n::TABLE.iter().enumerate().filter(|(_, e)| e.args.is_empty()).filter_map(|(i, e)| c.forms_of(i).map(|t| (t[0].as_str(), e.english[0]))).filter(|(de, en)| de.contains(' ') && de != en).map(|(de, _)| de).collect();
    assert!(german.len() > 500 && !german.iter().any(|t| written.contains(t)) && !written.contains("ge\u{e4}ndert"), "{written}");
    assert!(written.contains("Not changed for"), "{written}");

    drop(app);
    let _ = std::fs::remove_dir_all(home);
}

/// The names in the list, and how many items its totals count.
fn listed() -> (Vec<String>, u64) {
    match saved::read(&saved::default_path()) {
        LastScan::Scan(s) => (s.rows.iter().map(|r| saved::name_of(&r.path).to_string()).collect(), s.categories.iter().flat_map(|c| &c.totals).map(|t| t.count).sum()),
        _ => (Vec::new(), 0),
    }
}

/// Draws the page until the list has `names`.
fn frames_until(ctx: &egui::Context, app: &mut App, names: &[&str]) {
    let began = Instant::now();
    while listed().0 != names {
        assert!(began.elapsed() < Duration::from_secs(60), "not {names:?} but {:?}; {:?}", listed(), app.pro.cand.groups.ok());
        frame(ctx, app, vec![]);
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// A scan, the Candidates view, and a delete job that ended (nothing is really deleted by TMOP here).
fn the_page_writes_what_it_worked_out(ctx: &egui::Context, app: &mut App, films: &Path) {
    std::fs::create_dir_all(films).unwrap();
    for name in ["a.mkv", "b.mkv"] {
        std::fs::write(films.join(name), "x").unwrap();
    }
    app.page = Page::DiskSpace;
    app.pro.scanner.start(films.to_path_buf());
    let began = Instant::now();
    while app.pro.scanner.progress().running || app.pro.disk_tree.is_none() {
        assert!(began.elapsed() < Duration::from_secs(60), "the scan did not finish");
        frame(ctx, app, vec![]);
        std::thread::sleep(Duration::from_millis(5));
    }
    frame(ctx, app, vec![]);
    // The two files as large ones that nobody changed for years, in a made-up folder: where the tests run
    // is often one the rules leave out.
    let root = PathBuf::from(if cfg!(windows) { r"Q:\films" } else { "/films" });
    let (tree, gen) = app.pro.disk_tree.take().unwrap();
    let mut big = Tree { root: root.clone(), ..Tree::clone(&tree) };
    for f in &mut big.files {
        (f.size, f.atime) = ((1 << 30) + u64::from(tree.file_name(f) == "a.mkv"), 0);
        f.mtime = 130_000_000_000_000_000; // in 2012
    }
    app.pro.disk_tree = Some((Arc::new(big), gen));
    app.pro.disk_mode = DiskMode::Candidates;
    frames_until(ctx, app, &["a.mkv", "b.mkv"]);
    assert_eq!(listed().1, 2);

    // A delete job ends: the page works the groups out again, and the list follows.
    let tree = app.pro.disk_tree.as_ref().unwrap().0.clone();
    let gone = Target { path: root.join("a.mkv"), size: (1 << 30) + 1, is_dir: false, node: None, file: None };
    let report = Report { deleted: vec![gone], skipped: vec![], freed: 0, mode: Mode::Recycle };
    let out = JobOut { tree: Some(Arc::new(apply_report(&tree, &report))), report, epoch: app.pro.disk_epoch(), clean: None };
    app.pro.del.job.start(move || Ok(out));
    frames_until(ctx, app, &["b.mkv"]);
    assert_eq!(listed().1, 1, "the totals are those of now");
}
