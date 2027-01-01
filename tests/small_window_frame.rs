//! *Disk Space* and *Services* in the real app, without a window, in the smallest window TMOP
//! allows (rules 242 and 243, #427). The drives, the clean-up figures, the candidates and the
//! services are made up; the scan is one of a small folder of this test. Nothing is pressed but
//! the wheel and the rows of a list, and no file is deleted.
//!
//! One test in a file of its own: it points this process at a scratch folder, a Docker host
//! nobody listens on and a pipe name of its own, before the app reads any of them.

use eframe::egui::{self, pos2, vec2, Event, Rect, Shape};
use std::path::PathBuf;
use std::time::{Duration, Instant};
use tmop::pro::candidates::{Candidate, Group, GroupKind, GroupState, Level};
use tmop::pro::cleanup::{Category, CleanItem, Measured};
use tmop::pro::diskdelete::{Rules, SystemPaths};
use tmop::pro::diskspace::{Tree, Volume};
use tmop::pro::drivers::{control::{Action, Control, Done}, Service};
use tmop::pro::recent::{self, Held, Origin, State, What};
use tmop::pro::Loader;
use tmop::settings::Settings;
use tmop::testenv::TempDir;
use tmop::ui::disk_cleanup::{DiskMode, Fixed};
use tmop::ui::inventory_words::ServiceNote;
use tmop::ui::{App, Launch, Page};

/// The smallest window TMOP allows (`with_min_inner_size` in `main`).
const SMALLEST: (f32, f32) = (900.0, 600.0);

/// Private folders for everything the app reads or writes.
fn private_env() -> TempDir {
    let home = TempDir::new("small-window");
    std::fs::create_dir_all(home.join("docker")).unwrap();
    for name in ["LOCALAPPDATA", "APPDATA", "HOME", "XDG_CONFIG_HOME", "XDG_DATA_HOME", "XDG_CACHE_HOME"] {
        std::env::set_var(name, home.path());
    }
    std::env::set_var("DOCKER_CONFIG", home.join("docker"));
    std::env::set_var("DOCKER_HOST", "tcp://127.0.0.1:1");
    std::env::set_var("TMOP_TASKMGR_PIPE", format!("tmop-small-window-{}", std::process::id()));
    home
}

/// Answers a loader of a page with `what`, so the page does not read this computer.
fn put<T: Send + 'static>(loader: &mut Loader<T>, what: T) {
    loader.start(move || Ok(what));
    while loader.is_loading() {
        loader.poll();
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// What is still seen of `ink` behind a `cover` drawn after it.
fn behind(ink: Rect, cover: Rect) -> Rect {
    let mut left = ink;
    if cover.x_range().contains(ink.left()) && cover.x_range().contains(ink.right()) {
        if cover.top() <= ink.top() {
            left.min.y = ink.top().max(cover.bottom());
        } else {
            left.max.y = ink.bottom().min(cover.top());
        }
    } else if cover.y_range().contains(ink.top()) && cover.y_range().contains(ink.bottom()) {
        if cover.left() <= ink.left() {
            left.min.x = ink.left().max(cover.right());
        } else {
            left.max.x = ink.right().min(cover.left());
        }
    }
    left
}

/// A text of a frame: what it says, and what of its ink can be seen.
#[derive(Debug)]
struct Seen {
    text: String,
    ink: Rect,
    whole: Rect,
}

fn texts(shape: &Shape, clip: Rect, out: &mut Vec<Seen>) {
    match shape {
        Shape::Vec(v) => v.iter().for_each(|s| texts(s, clip, out)),
        Shape::Text(t) if !t.galley.text().trim().is_empty() => {
            let whole = shape.visual_bounding_rect();
            let ink = whole.intersect(clip);
            if ink.width() > 1.0 && ink.height() > 1.0 {
                out.push(Seen { text: t.galley.text().to_string(), ink, whole });
            }
        }
        // The selection bar floats over the page. It is glass that hides all but a trace (95 %).
        Shape::Rect(r) if r.fill.a() >= 240 && r.brush.is_none() && r.blur_width == 0.0 => {
            let cover = r.rect.intersect(clip);
            out.iter_mut().for_each(|s| s.ink = behind(s.ink, cover));
            out.retain(|s| s.ink.width() > 1.0 && s.ink.height() > 1.0);
        }
        _ => {}
    }
}

struct Run {
    ctx: egui::Context,
    app: App,
    size: (f32, f32),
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
        // A screenshot run (none is taken this early) has no tray icon and no shortcut.
        let shot = tmop::shot::Plan::parse(&["--screenshot=unused.png".to_string(), "--wait=3600".to_string()]).unwrap();
        let launch = Launch { shot, start_page: Some(Page::DiskSpace), ..Default::default() };
        let app = App::new(&eframe::CreationContext::_new_kittest(ctx.clone()), s, String::new(), launch);
        Self { ctx, app, size: SMALLEST }
    }

    fn frame(&mut self, events: Vec<Event>) -> Vec<Seen> {
        let time = Some(self.ctx.input(|i| i.time) + 1.0);
        let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), self.size.into())), time, max_texture_side: Some(4096), events, ..Default::default() };
        let app = &mut self.app;
        let mut out = self.ctx.run_ui(input, |ui| eframe::App::ui(app, ui, &mut eframe::Frame::_new_kittest()));
        out.textures_delta.clear();
        let mut seen = Vec::new();
        out.shapes.iter().for_each(|s| texts(&s.shape, s.clip_rect, &mut seen));
        seen
    }

    /// The window at rest.
    fn settled(&mut self) -> Vec<Seen> {
        for _ in 0..4 {
            self.frame(Vec::new());
        }
        self.frame(Vec::new())
    }

    /// Turns the wheel with the pointer at `at`; positive `y` scrolls back towards the top.
    fn wheel(&mut self, at: egui::Pos2, y: f32) -> Vec<Seen> {
        self.frame(vec![Event::PointerMoved(at)]);
        let wheel = Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: vec2(0.0, y), modifiers: egui::Modifiers::NONE, phase: egui::TouchPhase::Move, source: egui::MouseWheelSource::Wheel };
        self.frame(vec![wheel]);
        for _ in 0..30 {
            self.frame(Vec::new());
        }
        self.frame(vec![Event::PointerGone]);
        self.settled()
    }
}

/// Texts drawn over each other.
fn overlaps(seen: &[Seen]) -> Vec<String> {
    let mut out = Vec::new();
    for (i, a) in seen.iter().enumerate() {
        for b in &seen[i + 1..] {
            if a.text != b.text && a.ink.shrink(1.0).intersects(b.ink.shrink(1.0)) {
                out.push(format!("over each other: {:?} at {:?} and {:?} at {:?}", a.text, a.ink, b.text, b.ink));
            }
        }
    }
    out
}

/// Whether a text starting with `start` can be read whole.
fn readable(seen: &[Seen], start: &str) -> bool {
    seen.iter().any(|s| s.text.starts_with(start) && s.ink.height() >= s.whole.height() - 0.5)
}

/// Looks at a page from its top and then with the wheel turned step by step to its end: nothing
/// is ever over something else, and each text of `wanted` can be read at some point.
fn look(run: &mut Run, what: &str, wanted: &[&str], wrong: &mut Vec<String>) {
    // Where the wheel scrolls the page: near its top, where no list of its own is.
    let margin = pos2(400.0, 215.0);
    run.wheel(margin, 5000.0);
    let mut seen = run.settled();
    let mut missing: Vec<&str> = wanted.to_vec();
    for _ in 0..12 {
        wrong.extend(overlaps(&seen).into_iter().map(|w| format!("{what}: {w}")));
        missing.retain(|w| !readable(&seen, w));
        seen = run.wheel(margin, -120.0);
    }
    wrong.extend(missing.iter().map(|w| format!("{what}: never readable: {w:?}")));
    run.wheel(margin, 5000.0);
}

fn volumes() -> Vec<Volume> {
    let vol = |root: &str, label: &str, kind, free| Volume { root: root.into(), label: label.into(), fs: "NTFS".into(), kind, total: 100 << 30, free };
    vec![vol("Q:\\", "", "Fixed", 50 << 30), vol("R:\\", "drive.made", "Fixed", 1 << 30), vol("S:\\", "", "Removable", 50 << 30), vol("T:\\", "", "Network", 2 << 30)]
}

fn disk_space(run: &mut Run, home: &TempDir, wrong: &mut Vec<String>) {
    let root = home.join("root.made");
    for (folder, files) in [("one.made", 3), ("two.made", 1), ("three.made", 2)] {
        std::fs::create_dir_all(root.join(folder)).unwrap();
        for i in 0..files {
            std::fs::write(root.join(folder).join(format!("file{i}.made")), vec![1u8; 9000 * (i + 1)]).unwrap();
        }
    }
    run.app.page = Page::DiskSpace;
    (run.app.pro.scanner, run.app.pro.disk_tree) = (Default::default(), None);
    // Not elevated, so the line about administrator rights is there too.
    (run.app.pro.del.elevated, run.app.pro.del.delete_safe) = (Some(false), true);
    run.app.caps.elevate_relaunch = true;
    run.app.pro.disk_root = r"Q:\path.made".into();
    put(&mut run.app.pro.volumes, volumes());
    put(&mut run.app.pro.del.rules, std::sync::Arc::new(Rules::default()));

    look(run, "no scan", &["Pick a drive above"], wrong);

    run.app.pro.scanner.start(root);
    let began = Instant::now();
    while run.app.pro.scanner.progress().running || run.app.pro.disk_tree.is_none() {
        assert!(began.elapsed() < Duration::from_secs(60), "the scan did not finish");
        run.frame(Vec::new());
        std::thread::sleep(Duration::from_millis(5));
    }
    run.settled();
    // The folder is listed where it is, but the page calls it by a short name.
    let (tree, gen) = run.app.pro.disk_tree.take().unwrap();
    let mut short = Tree::clone(&tree);
    short.nodes[0].name = "root.made".into();
    short.root = "root.made".into();
    run.app.pro.disk_tree = Some((std::sync::Arc::new(short), gen));
    look(run, "folders", &["one.made", "two.made", "three.made"], wrong);
    let (tree, gen) = run.app.pro.disk_tree.take().unwrap();
    let mut long = Tree::clone(&tree);
    long.nodes[0].name = format!("Q:\\{}root.made", "a-long-folder.made\\".repeat(6));
    run.app.pro.disk_tree = Some((std::sync::Arc::new(long), gen));
    look(run, "folders, a long path", &["one.made"], wrong);
    run.app.pro.disk_tree = Some((tree, gen));
    run.app.pro.del.sel.rows = [0].into();
    look(run, "folders, one selected", &["one.made", "three.made", "1 selected"], wrong);
    run.app.pro.del.sel.rows.clear();
    (run.app.pro.disk_tab, run.app.pro.disk_files_sub) = (2, false);
    look(run, "largest files", &["Up to the 100 largest files"], wrong);
    run.app.pro.disk_tab = 0;

    let item = |i: u64| CleanItem { path: PathBuf::from(format!(r"Q:\item{i}.made")), size: (9 - i) << 20, is_dir: false, needs_admin: false, node: None, file: None };
    let measured: Vec<Measured> = Category::all().iter().map(|&cat| Measured { cat, bytes: 7 << 20, count: 2, items: vec![item(1), item(2)], error: None }).collect();
    run.app.pro.clean.started = true;
    run.app.pro.clean.vols_dirty = false;
    put(&mut run.app.pro.clean.fixed, Fixed { sys: SystemPaths::default(), measured: measured.clone() });
    let epoch = run.app.pro.disk_epoch();
    put(&mut run.app.pro.clean.tree_m, (epoch, measured));
    run.app.pro.clean.tree_for = Some(epoch);
    // Windows' own clean-up has answered with an error, so that every category of TMOP is there.
    run.app.pro.clean.vols.start(|| Err("made up".into()));
    while run.app.pro.clean.vols.is_loading() {
        run.app.pro.clean.vols.poll();
    }
    run.app.pro.disk_mode = DiskMode::Cleanup;
    look(run, "clean up", &["SELECTED", "FOUND IN TOTAL", "Clean up selected"], wrong);

    let cand = |i: usize, level| Candidate { path: PathBuf::from(format!(r"Q:\cand{i}.made")), size: 5 << 20, is_dir: false, level, reason: "made up".into(), files: 1, newest: None, node: None, file: None, warned: false, kept: None };
    let group = |kind, items: Vec<Candidate>| Group { kind, state: GroupState::Ready, bytes: items.iter().map(|c| c.size).sum(), items, blocked: 0, note: String::new() };
    let groups = vec![group(GroupKind::Leftovers, vec![cand(0, Level::CheckFirst)]), group(GroupKind::OldInstallers, vec![cand(1, Level::SafeToRemove)]), group(GroupKind::LargeUntouched, vec![cand(2, Level::YourDecision)])];
    run.app.pro.cand.groups_for = Some(epoch);
    put(&mut run.app.pro.cand.groups, (epoch, groups));
    run.app.pro.disk_mode = DiskMode::Candidates;
    look(run, "candidates", &["SELECTED", "FOUND", GroupKind::Leftovers.title(), "Move selected to"], wrong);

    let gone = |i: usize, state| recent::Item { what: What::Path(PathBuf::from(format!(r"Q:\gone{i}.made"))), size: 5 << 20, count: 1, state };
    let held = |i: usize| State::InBin(Held { original: format!(r"Q:\gone{i}.made").into(), deleted: 0, item: "made".into(), record: "made".into() });
    let now = recent::now_secs();
    let runs = (0..9).map(|d| recent::Run { started: now - d * 86_400, origin: Some(Origin::Candidates), items: vec![gone(1, held(1)), gone(2, State::Gone)] }).collect();
    run.app.pro.recent.expanded.insert((now, Some(Origin::Candidates)));
    put(&mut run.app.pro.recent.list, runs);
    run.app.pro.disk_mode = DiskMode::Recent;
    look(run, "recent", &["CAN BE RESTORED", "NOT RECOVERABLE", "Restore", "Everything goes back to its old place"], wrong);
    run.app.pro.disk_mode = DiskMode::Analyze;
}

fn services(run: &mut Run, wrong: &mut Vec<String>) {
    let service = |i: usize, state: &'static str| Service {
        name: format!("svc{i}.made"),
        display: format!("A made-up service with a long name, number {i}"),
        state,
        running: state == "Running",
        start: "On demand".into(),
        kind: "Shared process".into(),
        pid: if state == "Running" { 900_001 } else { 0 },
        path: "/usr/lib/made-up/a-long-path/to/the-program-of-the-service.made".into(),
        description: "Made up. ".repeat(12),
        control: Control::Systemd { unit: format!("svc{i}.made"), user: i % 2 == 0, can_start: true, can_stop: true },
        ..Default::default()
    };
    let list: Vec<Service> = (0..12).map(|i| service(i, ["Running", "Maintenance", "Not loaded"][i % 3])).collect();
    run.app.page = Page::Services;
    run.app.caps.inventory = true;
    run.app.pro.inv.services_pid = Some(900_001);
    run.app.pro.inv.svc_note = Some(ServiceNote::of(list[0].clone(), Action::Start, Done { note: None }, &list));
    for (what, selected) in [("services", None), ("services, one selected", Some(list[0].key()))] {
        run.app.pro.inv.services_table.selected = selected;
        put(&mut run.app.pro.inv.services, list.clone());
        look(run, what, &["Refresh", "A made-up service"], wrong);
    }
}

/// Where the headers of the Services table are.
fn headers(seen: &[Seen]) -> Vec<(String, i32)> {
    seen.iter().filter(|s| ["NAME", "UNIT", "LABEL", "STATUS", "PID"].iter().any(|h| s.text.starts_with(h))).map(|s| (s.text.clone(), s.ink.min.x as i32)).collect()
}

/// Rule 243: beside its side panel the Services table has all its columns in view, with those of
/// the system the test runs on (Linux has one more than the others). A window of its own, as
/// columns keep the widths they got first.
fn no_sideways_scrolling(wrong: &mut Vec<String>) {
    let mut run = Run::new();
    run.size = (1366.0, 768.0);
    run.app.page = Page::Services;
    run.app.caps.inventory = true;
    let service = Service { name: "svc.made".into(), display: "A made-up service".into(), state: "Running", start: "Manual".into(), ..Default::default() };
    put(&mut run.app.pro.inv.services, vec![service]);
    let before = headers(&run.settled());
    assert!(before.len() >= 3, "the table was not drawn: {before:?}");
    // The wheel sideways over the table.
    run.frame(vec![Event::PointerMoved(pos2(400.0, 340.0))]);
    run.frame(vec![Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: vec2(-3000.0, 0.0), modifiers: egui::Modifiers::NONE, phase: egui::TouchPhase::Move, source: egui::MouseWheelSource::Wheel }]);
    for _ in 0..30 {
        run.frame(Vec::new());
    }
    let after = headers(&run.settled());
    if before != after {
        wrong.push(format!("services at 1366 scrolls sideways: {before:?} became {after:?}"));
    }
}

#[test]
fn disk_space_and_services_hold_together_in_the_smallest_window() {
    let home = private_env();
    let mut run = Run::new();
    let mut wrong = Vec::new();
    no_sideways_scrolling(&mut wrong);
    for size in [SMALLEST, (1366.0, 768.0)] {
        run.size = size;
        let mut here = Vec::new();
        disk_space(&mut run, &home, &mut here);
        services(&mut run, &mut here);
        wrong.extend(here.into_iter().map(|w| format!("{}x{} {w}", size.0, size.1)));
    }
    let wrong: std::collections::BTreeSet<String> = wrong.into_iter().collect();
    assert!(wrong.is_empty(), "{}", wrong.into_iter().collect::<Vec<_>>().join("\n"));
}
