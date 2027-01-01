//! A jump to the Processes page in the real app (#370), without a window: after it the selected
//! row is in view, and afterwards the list is the person's again (rules 155 to 158). The process
//! list is made up.
//!
//! One test in a file of its own: it points this process at a scratch folder, a Docker host
//! nobody listens on and a pipe name of its own, before the app reads any of them.

use eframe::egui::{self, pos2, vec2, Event, Rect, Shape};
use tmop::metrics::{History, Snapshot};
use tmop::process::ProcessRow;
use tmop::settings::Settings;
use tmop::testenv::TempDir;
use tmop::ui::{App, FrameData, Launch, Page, Smooth};

const WINDOW: Rect = Rect { min: pos2(0.0, 0.0), max: pos2(1200.0, 800.0) };
/// Where the pointer is for the wheel: in the middle of the list.
const IN_LIST: egui::Pos2 = pos2(600.0, 600.0);

type Key = (u32, i64);

/// Private folders for everything the app reads or writes.
fn private_env() -> TempDir {
    let home = TempDir::new("jump");
    std::fs::create_dir_all(home.join("docker")).unwrap();
    for name in ["LOCALAPPDATA", "APPDATA", "HOME", "XDG_CONFIG_HOME", "XDG_DATA_HOME", "XDG_CACHE_HOME"] {
        std::env::set_var(name, home.path());
    }
    std::env::set_var("DOCKER_CONFIG", home.join("docker"));
    std::env::set_var("DOCKER_HOST", "tcp://127.0.0.1:1");
    std::env::set_var("TMOP_TASKMGR_PIPE", format!("tmop-jump-{}", std::process::id()));
    home
}

fn row(pid: u32, parent: u32, name: &str, cpu: f32) -> ProcessRow {
    ProcessRow { pid, parent_pid: parent, create_time: i64::from(pid), name: name.into(), cpu_pct: Some(cpu), private_working_set: Some(1 << 20), ..Default::default() }
}

/// 60 background processes; an app with a chain of three below it and five more children, all
/// idle, so the app's group lists only a few; a second app.
fn made_up() -> Vec<ProcessRow> {
    let mut rows: Vec<ProcessRow> = (0..60).map(|n| row(1000 + n, 0, &format!("bg-{n:02}.made"), 60.0 - n as f32)).collect();
    let mut app = row(100, 0, "suite.made", 90.0);
    app.has_window = true;
    rows.push(app);
    rows.push(row(101, 100, "outer.made", 9.0));
    rows.push(row(102, 101, "inner.made", 1.0));
    rows.push(row(103, 102, "deep.made", 0.5));
    rows.extend((0..5).map(|n| row(110 + n, 100, &format!("kid-{n}.made"), 5.0 - n as f32 * 0.5)));
    let mut other = row(200, 0, "other.made", 80.0);
    other.has_window = true;
    rows.push(other);
    rows
}

struct Run {
    ctx: egui::Context,
    app: App,
    rows: Vec<ProcessRow>,
    seq: u64,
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
        let launch = Launch { shot, start_page: Some(Page::Summary), ..Default::default() };
        let app = App::new(&eframe::CreationContext::_new_kittest(ctx.clone()), s, String::new(), launch);
        let mut run = Self { ctx, app, rows: made_up(), seq: 1 };
        // The page once before any jump, as after a visit.
        run.app.page = Page::Processes;
        run.frames(3);
        run.app.page = Page::Summary;
        run
    }

    /// One frame of the Processes page; `name`'s top in the list, if its row is fully in view.
    fn frame(&mut self, events: Vec<Event>, name: &str) -> Option<f32> {
        let time = Some(self.ctx.input(|i| i.time) + 0.1);
        let input = egui::RawInput { screen_rect: Some(WINDOW), time, max_texture_side: Some(4096), events, ..Default::default() };
        let (snap, hist, smooth) = (Snapshot { seq: self.seq, ..Default::default() }, History::new(60), Smooth::default());
        let fd = FrameData { snap: &snap, taken: &snap, age: Default::default(), hist: &hist, rows: &self.rows, smooth: &smooth, pal: tmop::ui::theme::DARK, lang: tmop::i18n::Lang::En, metric_colors: Default::default(), bloom: 0.0, phase: 0.0, glide: false, time: 0.0, show_self: false, lasting: Default::default(), gpus_separated: false, disks_separated: false };
        let app = &mut self.app;
        let mut out = self.ctx.run_ui(input, |root| {
            egui::CentralPanel::default().show(root, |ui| app.processes_page(ui, &fd));
        });
        out.textures_delta.clear();
        out.shapes.iter().find_map(|c| place(&c.shape, c.clip_rect, name))
    }

    /// Frames until any scrolling has come to rest.
    fn frames(&mut self, n: usize) {
        for _ in 0..n {
            self.frame(Vec::new(), "");
        }
    }

    /// Where the row of `name` is once the list is at rest.
    fn at(&mut self, name: &str) -> Option<f32> {
        self.frames(15);
        self.frame(Vec::new(), name)
    }

    fn key(&self, name: &str) -> Key {
        self.rows.iter().find(|r| r.name == name).map(|r| (r.pid, r.create_time)).unwrap()
    }

    /// What a click on a process elsewhere does.
    fn jump(&mut self, key: Key) {
        let app = &mut self.app;
        tmop::ui::show_process(key, &mut app.selected, &mut app.page, &mut app.filter, &mut app.proc.jump);
    }

    /// The wheel over the list; positive `y` scrolls back towards the top.
    fn wheel(&mut self, y: f32) {
        self.frame(vec![Event::PointerMoved(IN_LIST)], "");
        let wheel = Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: vec2(0.0, y), modifiers: egui::Modifiers::NONE, phase: egui::TouchPhase::Move, source: egui::MouseWheelSource::Wheel };
        self.frame(vec![wheel], "");
        self.frames(20);
    }
}

/// The top of `text` where it is drawn whole inside its clip rectangle (the visible part of the
/// list) and the window.
fn place(shape: &Shape, clip: Rect, text: &str) -> Option<f32> {
    match shape {
        Shape::Vec(list) => list.iter().find_map(|s| place(s, clip, text)),
        Shape::Text(t) if t.galley.text() == text => {
            let r = Rect::from_min_size(t.pos, t.galley.size());
            (clip.contains_rect(r) && WINDOW.contains_rect(r)).then_some(r.top())
        }
        _ => None,
    }
}

#[test]
fn after_a_jump_the_selected_row_is_in_view() {
    let _home = private_env();

    // Far down the list: scrolled to, once.
    let mut run = Run::new();
    run.jump(run.key("bg-50.made"));
    assert!(run.at("bg-50.made").is_some(), "a row far down is scrolled to");
    run.wheel(2000.0);
    assert!(run.at("bg-50.made").is_none(), "a later scroll by hand is not undone");
    assert!(run.at("suite.made").is_some(), "the top of the list");
    // A new sample that re-sorts the list scrolls nothing.
    run.rows.iter_mut().find(|r| r.name == "bg-50.made").unwrap().cpu_pct = Some(59.5);
    run.seq += 1;
    let top = run.at("suite.made").expect("the list stayed");
    run.rows.iter_mut().find(|r| r.name == "bg-50.made").unwrap().cpu_pct = Some(10.0);
    run.seq += 1;
    assert_eq!(run.at("suite.made"), Some(top));
    assert!(run.at("bg-50.made").is_none());
    // Neither does another selection that no jump made (a click or a key on the page).
    run.app.selected = Some(run.key("bg-55.made"));
    assert_eq!(run.at("suite.made"), Some(top));

    // A row already in view does not move the list.
    let mut run = Run::new();
    run.app.page = Page::Processes;
    run.wheel(-90.0);
    let before = run.at("bg-02.made").expect("in view after a small scroll");
    run.jump(run.key("bg-02.made"));
    assert_eq!(run.at("bg-02.made"), Some(before));

    // Inside closed groups, three deep, and behind "+ n more processes".
    for name in ["outer.made", "deep.made", "kid-4.made"] {
        let mut run = Run::new();
        run.jump(run.key(name));
        assert!(run.at(name).is_some(), "{name}: inside a closed group");
    }

    // Behind another tab: All. A tab that has it stays.
    for (view, name, after) in [(5, "bg-03.made", 0), (1, "bg-50.made", 0), (2, "deep.made", 0), (1, "deep.made", 1), (2, "bg-50.made", 2)] {
        let mut run = Run::new();
        run.app.proc.view = view;
        run.jump(run.key(name));
        assert!(run.at(name).is_some(), "{name} on tab {view}");
        assert_eq!(run.app.proc.view, after, "{name} on tab {view}");
    }

    // The tree view with closed nodes: only those on the way are opened.
    let mut run = Run::new();
    run.app.settings.window.process_tree_view = true;
    let closed = [run.key("suite.made"), run.key("inner.made"), run.key("other.made")];
    run.app.proc.collapsed.extend(closed);
    run.jump(run.key("deep.made"));
    assert!(run.at("deep.made").is_some(), "inside closed tree nodes");
    assert_eq!(run.app.proc.collapsed.iter().copied().collect::<Vec<_>>(), [closed[2]]);

    // Gone by the time the page opens: nothing is switched, opened or scrolled.
    let mut run = Run::new();
    run.app.proc.view = 5;
    run.jump((4242, 1));
    run.frames(10);
    assert_eq!(run.app.proc.view, 5);
    assert!(run.app.proc.expanded.is_empty() && run.app.proc.show_all.is_empty() && run.app.proc.jump.is_none());

    // Exited, and still listed in red for a moment: the list does not go to it.
    let mut run = Run::new();
    // Highlights work only while updates run; their longest time, far beyond these few frames.
    run.app.settings.general.update_speed = "normal".into();
    run.app.settings.general.highlight_seconds = 10;
    run.app.page = Page::Processes;
    // The first sample after updates start is the baseline, the next one has the exit.
    run.frames(1);
    run.seq += 1;
    run.frames(1);
    let gone = run.key("bg-50.made");
    run.rows.retain(|r| r.name != "bg-50.made");
    run.seq += 1;
    let top = run.at("suite.made").unwrap();
    run.jump(gone);
    assert_eq!(run.at("suite.made"), Some(top), "nothing scrolled");
    run.wheel(-9000.0);
    assert!(run.at("bg-50.made").is_some(), "it was listed");

    let mut run = Run::new();
    run.app.proc.details = true;
    run.jump(run.key("bg-50.made"));
    assert!(run.at("bg-50.made").is_some() && !run.app.proc.details);
}
