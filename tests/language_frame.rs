//! The pages in German (#398), drawn by the real app without a window: the sidebar, Settings, Appearance and the Summary say
//! German and nothing English, and no text runs into another one, into an icon or out of its card (rules 228 and 229). A made-up
//! language that puts marks around each text finds what the pages say without the table, in menus and tooltips too (rule 265).
//! The readings and the programs are made up.
//!
//! One test in a file of its own, which starts itself once for each part of the pages: each process points itself at a scratch
//! folder, a Docker host nobody listens on and a pipe name of its own, before the app reads any of them.

use eframe::egui::{self, epaint::ClippedShape, pos2, Event, Rect, Shape};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::Duration;
use tmop::assistant::config::{Assistant, Mode, Probe, SavedAddress};
use tmop::assistant::provider::OutputMode;
use tmop::metrics::age::Age;
use tmop::i18n::Lang;
use tmop::metrics::cpu_limit::CpuLimit;
use tmop::metrics::{DiskDrive, GpuAdapter, History, Snapshot};
use tmop::pro::bench::{BenchResult, Test};
use tmop::pro::recorder::{Event as Recorded, EventKind};
use tmop::pro::connections::{Conn, Proto};
use tmop::platform::outside::{self, Request};
use tmop::pro::inuse::{CheckError, Holder};
use tmop::process::{Action, ActionError, Column, Priority, ProcessRow, Signal, Status};
use tmop::settings::Settings;
use tmop::taskmgr::{AdminFlag, State};
use tmop::testenv::TempDir;
use tmop::ui::health::Lasting;
use tmop::update::Release;
use tmop::ui::{App, FrameData, Launch, Page, Smooth};

/// The smallest window TMOP allows, the size it starts with, and larger ones; then the widths again in a window high enough for
/// the whole page, as what is scrolled out of view cannot be judged.
const SIZES: [(f32, f32); 9] = [(900.0, 600.0), (1200.0, 800.0), (1366.0, 768.0), (1920.0, 1080.0), (900.0, 2000.0), (1000.0, 2000.0), (1200.0, 2000.0), (1366.0, 2000.0), (1920.0, 2000.0)];
/// The widths of [`SIZES`] and the ones between them where a row of *Settings* has just no room, high enough for the whole section.
const SETTINGS_SIZES: [(f32, f32); 7] = [(900.0, 2600.0), (1000.0, 2600.0), (1060.0, 2600.0), (1130.0, 2600.0), (1200.0, 2600.0), (1366.0, 2600.0), (1920.0, 2600.0)];
/// At least so many places of the Summary and of *Settings, Appearance* answer the pointer with a tooltip or a menu.
const SPOKEN: (usize, usize) = (8, 2);
const GB: u64 = 1 << 30;

/// Private folders for everything the app reads or writes.
fn private_env() -> TempDir {
    let home = TempDir::new("language");
    std::fs::create_dir_all(home.join("docker")).unwrap();
    for name in ["LOCALAPPDATA", "APPDATA", "HOME", "XDG_CONFIG_HOME", "XDG_DATA_HOME", "XDG_CACHE_HOME"] {
        std::env::set_var(name, home.path());
    }
    std::env::set_var("DOCKER_CONFIG", home.join("docker"));
    std::env::set_var("DOCKER_HOST", "tcp://127.0.0.1:1");
    std::env::set_var("TMOP_TASKMGR_PIPE", format!("tmop-language-{}", std::process::id()));
    home
}

fn new_settings() -> Settings {
    let mut s = Settings::default();
    s.general.update_speed = "paused".into();
    s.general.check_for_updates = false;
    s.docker.hide_page = false;
    s.docker.show_page = true;
    s.docker.engine_update_check = false;
    s.popout.mode = "off".into();
    s
}

fn new_app(ctx: &egui::Context) -> App {
    // A screenshot run (none is taken this early) has no tray icon and no shortcut.
    let shot = tmop::shot::Plan::parse(&["--screenshot=unused.png".to_string(), "--wait=3600".to_string()]).unwrap();
    let launch = Launch { shot, start_page: Some(Page::Settings), ..Default::default() };
    App::new(&eframe::CreationContext::_new_kittest(ctx.clone()), new_settings(), String::new(), launch)
}

/// A text as it is drawn: what of it is ink, and what of the window it may be drawn in.
#[derive(Clone, Debug)]
struct Drawn {
    text: String,
    ink: Rect,
    clip: Rect,
    /// It ends in an ellipsis for want of room; `text` is whole all the same.
    short: bool,
}

/// The icons, dots and arrows of a frame: shapes of the size of an icon, as (what of it is ink, what it may be drawn in).
fn icons(shapes: &[ClippedShape]) -> Vec<(Rect, Rect)> {
    fn walk(shape: &Shape, clip: Rect, out: &mut Vec<(Rect, Rect)>) {
        match shape {
            Shape::Vec(v) => v.iter().for_each(|s| walk(s, clip, out)),
            Shape::Text(_) | Shape::Noop => {}
            _ => {
                let r = shape.visual_bounding_rect();
                if r.is_finite() && r.width() <= 24.0 && r.height() <= 24.0 && r.width() >= 3.0 && r.height() >= 3.0 {
                    out.push((r, clip));
                }
            }
        }
    }
    let mut out = Vec::new();
    shapes.iter().for_each(|s| walk(&s.shape, s.clip_rect, &mut out));
    out
}

/// The texts of `drawn` with an icon over them. A letter on a round ground is not one: the ground holds the whole letter.
fn under_an_icon(drawn: &[Drawn], icons: &[(Rect, Rect)]) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for d in drawn {
        for (icon, clip) in icons {
            let both = icon.intersect(*clip).shrink(1.0).intersect(d.ink.intersect(d.clip).shrink(1.0));
            if both.is_positive() && !icon.expand(2.0).contains_rect(d.ink) {
                out.insert(format!("an icon over: {:?} at {:?}, {icon:?}", d.text, d.ink));
            }
        }
    }
    out
}

fn texts(shapes: &[ClippedShape]) -> Vec<Drawn> {
    fn walk(shape: &Shape, clip: Rect, out: &mut Vec<Drawn>) {
        match shape {
            Shape::Vec(v) => v.iter().for_each(|s| walk(s, clip, out)),
            Shape::Text(t) if !t.galley.text().trim().is_empty() => out.push(Drawn { text: t.galley.text().to_string(), ink: shape.visual_bounding_rect(), clip, short: t.galley.elided }),
            _ => {}
        }
    }
    let mut out = Vec::new();
    shapes.iter().for_each(|s| walk(&s.shape, s.clip_rect, &mut out));
    out
}

/// The margin of a page.
const PAD: i8 = tmop::ui::PAGE_PAD as i8;
/// The sidebar, the header, the status bar and the margins of the window.
const MARGIN: egui::Margin = egui::Margin { left: 84 + PAD, right: PAD, top: 64 + 12, bottom: 30 + PAD };

struct Run {
    ctx: egui::Context,
    app: App,
    /// The icons of the last frame.
    icons: Vec<(Rect, Rect)>,
    /// What was copied since the last look.
    copied: Vec<String>,
    /// The language of the frame that is drawn, and the page it is of.
    lang: Lang,
    page: String,
    /// How old the readings of the frames are.
    age: Age,
    /// What is around the page that is drawn.
    margin: egui::Margin,
    /// The English of each page, see [`english_is_unchanged`].
    english: BTreeMap<String, BTreeSet<String>>,
}

impl Run {
    fn input(&self, size: (f32, f32), events: Vec<Event>) -> egui::RawInput {
        // A press and its release close together, else it is no click; frames without either far apart, so what fades in is there.
        let time = Some(self.ctx.input(|i| i.time) + if events.is_empty() { 1.0 } else { 0.05 });
        egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), size.into())), time, max_texture_side: Some(4096), events, ..Default::default() }
    }

    /// The whole window, after `events`.
    fn window(&mut self, size: (f32, f32), events: Vec<Event>) -> Vec<Drawn> {
        let input = self.input(size, events);
        self.lang = self.app.lang();
        let app = &mut self.app;
        let mut out = self.ctx.run_ui(input, |ui| eframe::App::ui(app, ui, &mut eframe::Frame::_new_kittest()));
        out.textures_delta.clear();
        if self.app.lang() != self.lang {
            // The language was changed in this frame: its texts are of both.
            self.lang = Lang::De;
        }
        self.take(out)
    }

    fn take(&mut self, out: egui::FullOutput) -> Vec<Drawn> {
        self.icons = icons(&out.shapes);
        if !matches!(self.lang, Lang::De | Lang::ZhCn) && !self.page.is_empty() {
            let texts = texts(&out.shapes).into_iter().map(|d| as_in_the_file(&d.text));
            self.english.entry(self.page.clone()).or_default().extend(texts.filter(|t| t.chars().any(char::is_alphabetic)));
        }
        self.copied.extend(out.platform_output.commands.into_iter().filter_map(|c| if let egui::OutputCommand::CopyText(t) = c { Some(t) } else { None }));
        texts(&out.shapes)
    }

    /// The window at rest.
    fn settled(&mut self, size: (f32, f32)) -> Vec<Drawn> {
        (0..3).for_each(|_| drop(self.window(size, Vec::new())));
        self.window(size, Vec::new())
    }

    fn click(&mut self, size: (f32, f32), at: egui::Pos2) {
        for events in clicking(egui::PointerButton::Primary, at) {
            self.window(size, events);
        }
    }

    /// All that `frame` draws with the pointer on each of its texts and icons, long enough for a tooltip, and after a right click
    /// there. Also how many of the places had something to say.
    fn everywhere(&mut self, mut frame: impl FnMut(&mut Run, Vec<Event>) -> Vec<Drawn>, only: Rect) -> (Vec<Drawn>, usize) {
        (0..3).for_each(|_| drop(frame(self, Vec::new())));
        let first = frame(self, Vec::new());
        let mut at: Vec<egui::Pos2> = first.iter().map(|d| d.ink.intersect(d.clip)).chain(self.icons.iter().map(|(r, clip)| r.intersect(*clip))).filter(|r| r.is_positive()).map(|r| r.center()).filter(|p| only.contains(*p)).collect();
        // Texts of one row or tile lead to the same tooltip; one place per 12 points is enough.
        at.sort_by_key(|p| ((p.y / 12.0) as i32, (p.x / 12.0) as i32));
        at.dedup_by_key(|p| ((p.y / 12.0) as i32, (p.x / 12.0) as i32));
        let still: BTreeSet<String> = first.iter().map(|d| d.text.clone()).collect();
        let (mut all, mut spoke) = (first, 0);
        for p in at {
            let mut new = Vec::new();
            frame(self, vec![Event::PointerMoved(p)]);
            (0..2).for_each(|_| new.extend(frame(self, Vec::new())));
            for events in clicking(egui::PointerButton::Secondary, p) {
                frame(self, events);
            }
            (0..2).for_each(|_| new.extend(frame(self, Vec::new())));
            spoke += usize::from(new.iter().any(|d| !still.contains(&d.text)));
            all.extend(new);
            egui::Popup::close_all(&self.ctx);
            frame(self, vec![Event::PointerGone]);
        }
        (all, spoke)
    }

    /// The Summary page alone, where the window has it, with made-up readings.
    fn summary(&mut self, lang: Lang, size: (f32, f32), case: &Case) -> Vec<Drawn> {
        self.app.summary = Default::default();
        self.summary_frame(lang, size, case, Vec::new());
        self.summary_frame(lang, size, case, Vec::new())
    }

    fn summary_frame(&mut self, lang: Lang, size: (f32, f32), case: &Case, events: Vec<Event>) -> Vec<Drawn> {
        let (taken, rows, lasting) = (&case.snap, &case.rows, case.lasting);
        let mut hist = History::new(60);
        (0..3).for_each(|_| hist.push(taken));
        let gone = self.age.is_gone().then(|| taken.without_readings());
        let snap = gone.as_ref().unwrap_or(taken);
        let smooth = Smooth { cpu: snap.cpu.total_pct, memory: snap.memory.used_pct, disk: snap.disk.active_pct, gpu: snap.gpu.utilization_pct, net: Some(3.0), per_core: snap.cpu.per_core_pct.clone(), ..Default::default() };
        self.app.summary.explain = case.explain;
        self.app.recorder.events = case.events.clone();
        let fd = FrameData { snap, taken, age: self.age, hist: &hist, rows, smooth: &smooth, pal: tmop::ui::theme::DARK, lang, metric_colors: Default::default(), bloom: 0.0, phase: 0.0, glide: false, time: 0.0, show_self: false, lasting, gpus_separated: case.separate, disks_separated: case.separate };
        self.lang = lang;
        self.page(size, events, |app, ui| app.summary_page(ui, &fd))
    }

    /// One page alone, where the window has it.
    fn page(&mut self, size: (f32, f32), events: Vec<Event>, draw: impl FnMut(&mut App, &mut egui::Ui)) -> Vec<Drawn> {
        let mut draw = draw;
        let input = self.input(size, events);
        let (app, margin) = (&mut self.app, self.margin);
        let mut frame = self.ctx.run_ui(input, |root| {
            egui::CentralPanel::default().frame(egui::Frame::new().inner_margin(margin)).show(root, |ui| draw(app, ui));
        });
        frame.textures_delta.clear();
        self.take(frame)
    }
}

impl Run {
    /// The Processes page alone, with made-up processes.
    fn processes(&mut self, lang: Lang, size: (f32, f32), rows: &[ProcessRow], events: Vec<Event>) -> Vec<Drawn> {
        let snap = cases().remove(2).snap;
        let mut hist = History::new(60);
        (0..3).for_each(|_| hist.push(&snap));
        let smooth = Smooth { cpu: snap.cpu.total_pct, memory: snap.memory.used_pct, ..Default::default() };
        let long = Duration::from_secs(200);
        let lasting = Lasting { cpu: long, disk: long, at_level: [long; 4] };
        let fd = FrameData { snap: &snap, taken: &snap, age: Age::Now, hist: &hist, rows, smooth: &smooth, pal: tmop::ui::theme::DARK, lang, metric_colors: Default::default(), bloom: 0.0, phase: 0.0, glide: false, time: 0.0, show_self: false, lasting, gpus_separated: false, disks_separated: false };
        self.lang = lang;
        self.page(size, events, |app, ui| app.processes_page(ui, &fd))
    }

    fn processes_settled(&mut self, lang: Lang, size: (f32, f32), rows: &[ProcessRow]) -> Vec<Drawn> {
        (0..3).for_each(|_| drop(self.processes(lang, size, rows, Vec::new())));
        self.processes(lang, size, rows, Vec::new())
    }
}

/// Processes in every state, none with the number of a real one: two apps, one of them not responding and with a child, a
/// suspended one, one in efficiency mode and one of which TMOP may read little.
fn programs() -> Vec<ProcessRow> {
    let mut rows: Vec<ProcessRow> = ["studio.made", "mail.made", "helper.made", "idle.made", "secret.made", "saver.made"].iter().enumerate().map(|(i, name)| row(900_001 + i as u32, name, 9.0 - i as f32, GB)).collect();
    for r in &mut rows {
        (r.user, r.path, r.command_line, r.description) = (Some("user.made".into()), Some(r"C:\made\up.made".into()), Some("up.made --quiet".into()), Some("up.made".into()));
        (r.threads, r.handles, r.base_priority, r.arch) = (Some(12), Some(340), 8, "x64");
        (r.working_set, r.peak_working_set, r.commit, r.page_faults, r.cpu_time) = (Some(GB), Some(2 * GB), Some(GB), Some(77), Some(36_000_000_000));
        (r.gpu_pct, r.power_w, r.read_bps, r.write_bps) = (Some(1.0), Some(2.0), Some(1e6), Some(2e6));
    }
    rows[0].has_window = true;
    rows[1].has_window = true;
    rows[1].status = Status::NotResponding;
    rows[2].parent_pid = rows[0].pid;
    rows[3].status = Status::Suspended;
    (rows[4].user, rows[4].path, rows[4].command_line, rows[4].description, rows[4].threads) = (None, None, None, None, None);
    rows[5].efficiency = true;
    rows
}

/// Connections of the first program: each kind of state and place that has words.
fn connections() -> Vec<Conn> {
    let conn = |proto, state, remote: Option<&str>, local: &str| Conn { proto, local: local.parse().unwrap(), local_port: 5000, remote: remote.map(|r| r.parse().unwrap()), remote_port: 443, state, pid: 900_001 };
    vec![
        conn(Proto::Tcp, 5, Some("93.184.216.34"), "192.168.1.2"),
        conn(Proto::Tcp, 2, None, "0.0.0.0"),
        conn(Proto::Tcp, 1, Some("192.168.1.9"), "192.168.1.2"),
        conn(Proto::Tcp, 8, Some("fe80::1"), "fe80::2"),
        conn(Proto::Udp, 0, None, "127.0.0.1"),
    ]
}

/// Names and figures of the made-up processes, and what a connection has from its protocol.
fn of_a_process(t: &str) -> bool {
    t.split('\u{b7}').all(|part| {
        let t = part.trim().trim_end_matches(['\u{2193}', '\u{2191}', '\u{2026}']).trim();
        // Words that German has too: titles of columns and of facts, and what a protocol gives a connection.
        let word = ["Name", "Status", "Disk", "Threads", "Handles", "App", "Apps", "Port", "Remote", "eco", "PID", "TCP", "TCPv6", "UDP", "UDPv6", "LAN", "Internet", "Loopback", "Close wait", "x64"].iter().any(|w| w.eq_ignore_ascii_case(t));
        let address = ["192.168.1.", "93.184.216.34", "fe80::", "127.0.0.1", "0.0.0.0"].iter().any(|a| t.contains(a));
        let more = t.contains(".made") || t.starts_with(r"C:\");
        word || address || more || t.split(|c: char| !c.is_alphabetic()).all(|w| matches!(w, "" | "W" | "GB" | "MB" | "KB" | "B" | "s" | "S" | "CPU" | "PID" | "h" | "m" | "d"))
    })
}

/// Rules 228 and 232 on the Processes page: the list in each width, all columns, the details with both tabs, and the menus.
fn the_processes(run: &mut Run) {
    run.page = "processes".into();
    let rows = programs();
    let mut wrong = Vec::new();
    let mut all = BTreeSet::new();
    (run.app.sort, run.app.proc.power_known) = ((Column::Cpu, true), true);
    let mut look = |run: &mut Run, what: &str, size: (f32, f32), all: &mut BTreeSet<String>| {
        let en = run.processes_settled(Lang::En, size, &rows);
        let known = collisions(&en, size);
        let de = run.processes_settled(Lang::De, size, &rows);
        // A column that goes on past the edge of the table is reached by scrolling sideways, in every language.
        let inside: Vec<Drawn> = de.iter().filter(|d| d.ink.right() <= d.clip.right() || d.clip.right() < size.0 - 34.0).cloned().collect();
        wrong.extend(under_an_icon(&de, &run.icons).into_iter().map(|t| format!("{what} at {size:?}: {t}")));
        wrong.extend(left_english(&de, &en).into_iter().filter(|t| !of_a_process(t)).map(|t| format!("{what} at {size:?}: still English: {t:?}")));
        // What the figures of the English page do, those of the German one may do as well.
        wrong.extend(collisions(&inside, size).into_iter().filter(|t| !known.contains(t)).map(|t| format!("{what} at {size:?}: {t}")));
        wrong.extend(shortened(&de, &en).into_iter().filter(|t| !of_a_process(t) && !t.contains(".made") && !(size.0 <= 1000.0 && t.contains("(max. "))).map(|t| format!("{what} at {size:?}: shortened: {t:?}")));
        wrong.extend(unmarked(&run.processes_settled(Lang::Marked, size, &rows)).into_iter().filter(|t| !of_a_process(&outside(t))).map(|t| format!("{what} at {size:?}: not from the table: {t:?}")));
        all.extend(de.into_iter().map(|d| d.text));
    };
    let load_connections = |run: &mut Run| {
        run.app.pro.conns.start(|| Ok(connections()));
        while run.app.pro.conns.is_loading() {
            run.app.pro.conns.poll();
            std::thread::sleep(Duration::from_millis(2));
        }
    };
    run.app.selected = None;
    for size in SIZES {
        look(run, "list", size, &mut all);
    }
    run.app.selected = Some((900_002, 900_002));
    for size in SIZES {
        look(run, "list with a selected process", size, &mut all);
    }
    let shown: Vec<Column> = Column::ALL.into_iter().filter(|c| run.app.column_visible(*c)).collect();
    for c in Column::ALL {
        run.app.set_column_visible(c, true);
    }
    run.app.settings.window.process_tree = false;
    look(run, "every column", (5000.0, 900.0), &mut all);
    run.app.settings.window.process_tree = true;
    for c in Column::ALL {
        run.app.set_column_visible(c, shown.contains(&c));
    }
    run.app.proc.details = true;
    for (key, tab) in [(900_001, 0), (900_001, 1), (900_002, 0), (900_002, 1), (900_005, 0)] {
        run.app.selected = Some((key, i64::from(key)));
        run.app.proc.details_tab = tab;
        for size in SIZES {
            load_connections(run);
            look(run, &format!("details of {key}, tab {tab}"), size, &mut all);
        }
    }
    let size = (1366.0, 2000.0);
    for (details, least) in [(false, 8), (true, 1)] {
        load_connections(run);
        run.app.selected = Some((900_001, 900_001));
        (run.app.proc.details, run.app.proc.details_tab) = (details, 0);
        let (seen, spoke) = run.everywhere(|run, events| run.processes(Lang::Marked, size, &rows, events), Rect::EVERYTHING);
        assert!(spoke >= least, "only {spoke} places had a tooltip or a menu");
        wrong.extend(unmarked(&seen).into_iter().filter(|t| !of_a_process(&outside(t))).map(|t| format!("pointer, details {details}: not from the table: {t:?}")));
        if !details {
            let said: BTreeSet<&str> = seen.iter().map(|d| d.text.as_str()).collect();
            assert!(said.contains("\u{ab}Search online\u{bb}"), "the menu of a row did not open: {said:#?}");
        }
    }
    // Rule 226: both tables of the page copy what an English page would.
    for (details, title, want) in [(false, "STATUS", ["Not responding", "Suspended", "Access denied"]), (true, "STATUS", ["Established", "Listening", "Link-local"])] {
        load_connections(run);
        (run.app.proc.details, run.app.proc.details_tab) = (details, 1);
        for c in [Column::User, Column::Status] {
            run.app.set_column_visible(c, true);
        }
        let drawn = run.processes_settled(Lang::De, size, &rows);
        for events in clicking(egui::PointerButton::Secondary, find(&drawn, title).ink.center()) {
            run.processes(Lang::De, size, &rows, events);
        }
        let menu = run.processes_settled(Lang::De, size, &rows);
        run.copied.clear();
        for events in clicking(egui::PointerButton::Primary, find(&menu, "Tabelle als CSV kopieren").ink.center()) {
            run.processes(Lang::De, size, &rows, events);
        }
        run.processes_settled(Lang::De, size, &rows);
        let csv = run.copied.pop().expect("the table was copied");
        assert!(want.iter().all(|w| csv.contains(w)), "{csv}");
        let german = ["Keine R\u{fc}ckmeldung", "Angehalten", "Zugriff", "Hergestellt", "Abh\u{f6}ren", "Link-lokal", "Protokoll", "Benutzername"];
        assert!(!german.iter().any(|w| csv.contains(w)), "{csv}");
    }
    run.app.proc.details = false;
    assert_eq!(wrong, Vec::<String>::new());
    for want in ["Prozesse", "HINTERGRUNDPROZESSE \u{b7} 3", "Keine R\u{fc}ckmeldung", "Angehalten", "Zugriff verweigert", "\u{dc}BERGEORDNETE PID", "Wird ausgef\u{fc}hrt", "Task beenden", "NETZWERKVERBINDUNGEN", "Hergestellt", "Abh\u{f6}ren", "Geschlossen", "Offen", "Link-lokal", "LOKALE ADRESSE", "\u{dc}bergeordneter Prozess", "App \u{b7} ausgef\u{fc}hrt als user.made"] {
        assert!(all.contains(want), "{want:?} was never drawn: {all:#?}");
    }
}

/// Rules 228 and 232 on the dialogs of the Processes page. Nothing is confirmed: Escape closes each.
fn the_process_dialogs(run: &mut Run) {
    run.page = "processes, dialogs".into();
    run.app.page = Page::Settings;
    let rows = programs();
    let mut wrong = Vec::new();
    let mut titles = BTreeSet::new();
    let me = ProcessRow { pid: std::process::id(), create_time: 0, name: "up.made".into(), ..Default::default() };
    // One that runs and one that has ended.
    let holders = [(900_001, "studio.made"), (900_099, "gone.made")].map(|(pid, name)| Holder { pid, name: name.into(), start: None }).to_vec();
    let release = Release { tag: "v99.0.0".into(), version: "99.0.0".into(), notes: "notes.made".into(), page: "https://example.invalid/up.made".into(), assets: Vec::new(), repo: "someone/up.made".into() };
    let command = tmop::update::method(&release.repo).command(&release.repo);
    let ask = |run: &mut Run, dialog: &str| match dialog {
        "end task" => run.app.request(Action::EndTask, rows[0].clone()),
        "SIGTERM" | "SIGKILL" | "SIGINT" | "SIGHUP" | "SIGQUIT" => run.app.request(Action::Signal(Signal::ALL.into_iter().find(|s| s.name() == dialog).unwrap()), rows[0].clone()),
        "end tree" => run.app.request(Action::EndTree, rows[0].clone()),
        "efficiency" => run.app.request(Action::Efficiency(true), rows[0].clone()),
        "realtime" => run.app.request(Action::SetPriority(Priority::Realtime), rows[0].clone()),
        "run task" => run.app.open_run_task(),
        "file in use" => run.app.open_file_in_use(),
        "file in use by" => run.app.show_holders(r"C:\made\up.made".into(), Ok(holders.clone()), &rows),
        "file in use by none" => run.app.show_holders(r"C:\made\up.made".into(), Ok(Vec::new()), &rows),
        "file use denied" => run.app.show_holders(r"C:\made\up.made".into(), Err(CheckError::Denied), &rows),
        "file use failed" => run.app.show_holders(r"C:\made\up.made".into(), Err(CheckError::Code(29)), &rows),
        "dump done" => run.app.show_dump_done("up.made".into(), r"C:\made\up.made.dmp".into()),
        "more rights" => run.app.show_elevation(Action::EndTask, rows[0].clone(), ActionError::Denied),
        "update" => run.app.show_offer(release.clone(), None),
        "update without notes" => run.app.show_offer(Release { notes: String::new(), ..release.clone() }, None),
        "update failed" => run.app.show_offer(release.clone(), Some("up.made".into())),
        "replace" => run.app.show_replacement(State::Default, None, true),
        "replace another program" => run.app.show_replacement(State::Foreign("other.made".into()), None, true),
        "replace another copy" => run.app.show_replacement(State::OtherTmop { path: r"C:\made\TMOP.exe".into(), exists: true }, None, true),
        "banner: copy gone" => run.app.show_replacement(State::OtherTmop { path: r"C:\made\TMOP.exe".into(), exists: false }, None, false),
        "banner: as administrator" => run.app.show_replacement(State::Default, Some(AdminFlag::User), false),
        _ => run.app.open_affinity(me.clone()),
    };
    for dialog in ["end task", "SIGTERM", "SIGKILL", "SIGINT", "SIGHUP", "SIGQUIT", "end tree", "efficiency", "realtime", "run task", "file in use", "affinity"].into_iter().chain(OTHER_DIALOGS) {
        let replacing = dialog.starts_with("replace") || dialog.starts_with("banner");
        if (dialog == "run task" && !run.app.caps.run_task) || (dialog == "affinity" && !cfg!(windows)) || (replacing && !run.app.caps.taskmgr_replace) {
            continue;
        }
        for size in [(900.0, 600.0), (1366.0, 768.0)] {
            let frame = |run: &mut Run, language: &str, system: Lang| -> Vec<Drawn> {
                (run.app.settings.appearance.language, run.app.system_lang) = (language.into(), system);
                let behind: BTreeSet<String> = run.settled(size).into_iter().map(|d| d.text).collect();
                ask(run, dialog);
                let drawn: Vec<Drawn> = run.settled(size).into_iter().filter(|d| !behind.contains(&d.text) || !bar(d, size) && d.clip.width() < 700.0 && d.text.len() < 12 && ["Cancel", "Abbrechen"].contains(&d.text.as_str())).collect();
                assert!(!drawn.is_empty(), "{dialog} did not open");
                for pressed in [true, false] {
                    run.window(size, vec![Event::Key { key: egui::Key::Escape, physical_key: None, pressed, repeat: false, modifiers: egui::Modifiers::NONE }]);
                }
                if replacing {
                    run.app.show_replacement(State::Default, None, false);
                }
                drawn
            };
            let (en, de, marked) = (frame(run, "en", Lang::En), frame(run, "de", Lang::En), frame(run, "system", Lang::Marked));
            assert_eq!(en.len(), de.len(), "{dialog}: {en:?} {de:?}");
            wrong.extend(left_english(&de, &en).into_iter().filter(|t| !of_a_process(t) && t != "OK" && Some(t.as_str()) != command.as_deref()).map(|t| format!("{dialog} at {size:?}: still English: {t:?}")));
            wrong.extend(collisions(&de, size).into_iter().map(|t| format!("{dialog} at {size:?}: {t}")));
            wrong.extend(unmarked(&marked).into_iter().filter(|t| !of_a_process(&outside(t))).map(|t| format!("{dialog} at {size:?}: not from the table: {t:?}")));
            if dialog == "end tree" {
                // The buttons say what they do in the same places in both languages: nothing, one process, all of them.
                for (drawn, words) in [(&en, ["Cancel", "End only studio.made (900001)", "End all 1 process"]), (&de, ["Abbrechen", "Nur studio.made (900001) beenden", "1 Prozess beenden"])] {
                    let x = words.map(|w| find(drawn, w).ink.left());
                    assert!(x.is_sorted(), "{words:?}: {x:?}");
                }
            }
            titles.extend(de.into_iter().map(|d| d.text));
        }
    }
    (run.app.settings.appearance.language, run.app.system_lang) = ("de".into(), Lang::En);
    assert_eq!(wrong, Vec::<String>::new());
    for want in ["studio.made beenden?", "up.made beenden (1 Prozess)?", "1 Prozess beenden", "Die Priorit\u{e4}t \u{201e}Echtzeit\u{201c} kann dazu f\u{fc}hren, dass das System nicht mehr reagiert. Fortfahren?", "Dateinutzung ermitteln"] {
        assert!(titles.contains(want), "{want:?} was never drawn: {titles:#?}");
    }
    // What a dump holds is said below its path.
    assert!(titles.iter().any(|t| t.contains("vertraulich zu behandeln")), "{titles:#?}");
}

/// The dialogs and banners that something else than a click opens.
const OTHER_DIALOGS: [&str; 14] = ["file in use by", "file in use by none", "file use denied", "file use failed", "dump done", "more rights", "update", "update without notes", "update failed", "replace", "replace another program", "replace another copy", "banner: copy gone", "banner: as administrator"];

/// The frames of a click: the pointer there, the press, the release.
fn clicking(button: egui::PointerButton, at: egui::Pos2) -> [Vec<Event>; 3] {
    let press = |pressed| Event::PointerButton { pos: at, button, pressed, modifiers: egui::Modifiers::NONE };
    [vec![Event::PointerMoved(at)], vec![press(true)], vec![press(false)]]
}

/// The texts of a frame in [`Lang::Marked`] that are not, or not wholly, from the table. Marks go around each text, so what is
/// left without them has to be a figure or a name.
fn unmarked(drawn: &[Drawn]) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for d in drawn {
        // What is outside the outermost marks. A text cut off at the end has lost its closing one.
        let (mut depth, mut rest) = (0, String::new());
        for c in d.text.chars() {
            match c {
                '\u{ab}' => depth += 1,
                '\u{bb}' => depth -= 1,
                c if depth <= 0 => rest.push(c),
                _ => {}
            }
        }
        if rest.split(['\n', '\u{b7}']).any(|part| !same_in_both(part.trim())) {
            out.insert(d.text.clone());
        }
    }
    out
}

/// One state of the Summary page.
#[derive(Clone)]
struct Case {
    name: &'static str,
    snap: Snapshot,
    rows: Vec<ProcessRow>,
    lasting: Lasting,
    explain: bool,
    separate: bool,
    events: std::collections::VecDeque<Recorded>,
}

fn row(pid: u32, name: &str, cpu: f32, memory: u64) -> ProcessRow {
    ProcessRow { pid, create_time: i64::from(pid), name: name.into(), cpu_pct: Some(cpu), private_working_set: Some(memory), io_bps: Some(f64::from(cpu) * 4e6), has_window: pid < 20, ..Default::default() }
}

fn cases() -> Vec<Case> {
    let adapter = |i: u32, name: &str| GpuAdapter { id: format!("gpu{i}"), name: name.into(), utilization_pct: Some(12.0), dedicated_used: Some(2 * GB), dedicated_total: Some(12 * GB), ..Default::default() };
    let drive = |i: u32| DiskDrive { id: i.to_string(), name: format!("Disk {i}"), active_pct: Some(7.0), read_bps: Some(1e6), write_bps: Some(2e6), ..Default::default() };
    let made = |name, cpu: f32, memory: f32, disk: f32| {
        let mut snap = Snapshot { seq: 9, ..Default::default() };
        snap.cpu.total_pct = Some(cpu);
        snap.cpu.base_mhz = Some(3400);
        snap.memory.used_pct = Some(memory);
        snap.memory.total = 32 * GB;
        snap.memory.available = (32.0 * (1.0 - memory / 100.0) * GB as f32) as u64;
        snap.memory.cached = Some(GB / 2);
        snap.disk.active_pct = Some(disk);
        snap.disk.read_bps = Some(123e6);
        snap.disk.write_bps = Some(456e6);
        snap.disk.drives = vec![drive(0), drive(1)];
        snap.gpu.utilization_pct = Some(12.0);
        snap.gpu.adapters = vec![adapter(0, "Made Up GPU 4000"), adapter(1, "Other GPU 100")];
        snap.network.rx_bps = Some(5e6);
        snap.network.tx_bps = Some(6e6);
        let rows = vec![row(1, "studio.made", 40.0, 9 * GB), row(2, "mail.made", 9.0, GB), row(30, "helper.made", 1.0, GB / 4), ProcessRow { parent_pid: 1, ..row(31, "studio.made", 2.0, GB) }];
        let event = |kind, text: &str| Recorded { time: "2025-12-25 14:03:09".into(), kind, text: text.into() };
        let events = [event(EventKind::Started, "mail.made (2)"), event(EventKind::Exited, "old.made (77)")].into_iter().collect();
        let long = Duration::from_secs(200);
        Case { name, snap, rows, lasting: Lasting { cpu: long, disk: long, at_level: [long; 4] }, explain: false, separate: false, events }
    };
    let mut first = made("first", 0.0, 0.0, 0.0);
    first.snap = Snapshot::default();
    first.rows.clear();
    first.events.clear();
    let mut parts = made("no reading of the CPU and the disk", 10.0, 40.0, 3.0);
    (parts.snap.cpu.total_pct, parts.snap.disk.active_pct, parts.explain) = (None, None, true);
    vec![
        first,
        parts,
        made("calm", 12.0, 40.0, 3.0),
        Case { separate: true, ..made("calm, separate", 12.0, 40.0, 3.0) },
        Case { explain: true, ..made("calm, explained", 12.0, 40.0, 3.0) },
        Case { explain: true, ..made("elevated", 12.0, 80.0, 70.0) },
        made("memory", 12.0, 95.0, 97.0),
        made("CPU", 99.0, 40.0, 3.0),
        made("disk", 12.0, 40.0, 97.0),
    ]
}

/// Texts drawn over each other, and texts cut off at the edge of what they are drawn in or of the window.
fn collisions(drawn: &[Drawn], size: (f32, f32)) -> BTreeSet<String> {
    let window = Rect::from_min_size(pos2(0.0, 0.0), size.into());
    // What is scrolled out of view is not there.
    let seen: Vec<&Drawn> = drawn.iter().filter(|d| d.clip.intersects(d.ink)).collect();
    let mut out = BTreeSet::new();
    for (i, a) in seen.iter().enumerate() {
        if a.ink.right() > a.clip.right().min(window.right()) + 0.5 || a.ink.left() < a.clip.left() - 0.5 {
            out.insert(format!("cut: {:?}", a.text));
        }
        for b in &seen[i + 1..] {
            // Only what is seen: a page that scrolls goes on behind the status bar's edge, cut off by its clip (rule 261).
            // The same text twice is one: a link is drawn again while the pointer is on it.
            if a.ink.intersect(a.clip).shrink(1.0).intersects(b.ink.intersect(b.clip).shrink(1.0)) && a.text != b.text {
                out.insert(format!("over each other: {:?} and {:?}", a.text, b.text));
            }
        }
    }
    out
}

/// Whether a text is the same in both languages by right: a figure, a name, or a word German has too.
fn same_in_both(text: &str) -> bool {
    const SAME: &[&str] = &[
        "CPU", "GPU", "RAM", "Test", "GPU 0", "GPU 1", "DISK 0", "DISK 1", "APP", "Cache", "Normal", "Windows", "System", "Docker", "Recorder", "Apps", "Kexts", "Popout", "POPOUT", "Flight Recorder", "Benchmarks", "Task Manager", "Inter", "Desktop",
    ];
    // Figures: no word of more than three letters that is not a unit.
    let figure = text.split(|c: char| !c.is_alphabetic()).all(|w| matches!(w, "" | "B" | "KB" | "MB" | "GB" | "GHz" | "MHz" | "s" | "min" | "W" | "C" | "F" | "CPU" | "GPU" | "VRAM"));
    // A program without an icon shows its first letter.
    figure || text.chars().count() == 1 || SAME.contains(&text) || text.contains(".made") || text.contains("Made Up GPU") || text.contains("Other GPU")
}

/// The texts of the German frame that are also in the English one, without those that may be.
fn left_english(de: &[Drawn], en: &[Drawn]) -> BTreeSet<String> {
    let en: BTreeSet<&str> = en.iter().map(|d| d.text.as_str()).collect();
    de.iter().map(|d| d.text.clone()).filter(|t| en.contains(t.as_str()) && !same_in_both(t)).collect()
}

fn has(drawn: &[Drawn], text: &str) -> bool {
    drawn.iter().any(|d| d.text == text)
}

fn find<'a>(drawn: &'a [Drawn], text: &str) -> &'a Drawn {
    drawn.iter().find(|d| d.text == text).unwrap_or_else(|| panic!("{text:?} is not drawn: {:?}", drawn.iter().map(|d| d.text.as_str()).collect::<Vec<_>>()))
}

/// Rule 228 on the Summary: each state in each window size.
fn the_summary(run: &mut Run) {
    run.page = "summary".into();
    let mut all = BTreeSet::new();
    let mut wrong = Vec::new();
    for case in cases() {
        for size in SIZES {
            let en = run.summary(Lang::En, size, &case);
            let de = run.summary(Lang::De, size, &case);
            let what = format!("{} at {size:?}", case.name);
            wrong.extend(left_english(&de, &en).into_iter().map(|t| format!("{what}: still English: {t:?}")));
            wrong.extend(under_an_icon(&de, &run.icons).into_iter().map(|t| format!("{what}: {t}")));
            wrong.extend(unmarked(&run.summary(Lang::Marked, size, &case)).into_iter().map(|t| format!("{what}: not from the table: {t:?}")));
            wrong.extend(collisions(&en, size).into_iter().map(|t| format!("{what}, English: {t}")));
            wrong.extend(collisions(&de, size).into_iter().map(|t| format!("{what}: {t}")));
            // Names, rates and the line under a card give way in both languages, sooner or later.
            let gives_way = |t: &String| t.contains(".made") || t.contains("B/s") || t.contains("VRAM") || (size.0 < 1000.0 && t == "Kritisch \u{b7} 1.6 GB frei");
            wrong.extend(shortened(&de, &en).into_iter().filter(|t| !gives_way(t)).map(|t| format!("{what}: shortened: {t:?}")));
            all.extend(de.into_iter().map(|d| d.text));
        }
    }
    assert_eq!(wrong, Vec::<String>::new());
    for want in ["SYSTEMZUSTAND", "Alles in Ordnung.", "Der Arbeitsspeicher ist fast voll.", "GR\u{d6}SSTE VERBRAUCHER", "ZEITACHSE", "mail.made gestartet", "old.made beendet", "WAS MACHT DER PC GERADE?", "studio.made beenden\u{2026}", "Alle Prozesse \u{2192}", "2 Prozesse", "studio.made belegt mit 2 Prozessen 10.0 GB Arbeitsspeicher.", "Kritisch \u{b7} 3 min"] {
        assert!(all.contains(want), "{want:?} was never drawn: {all:#?}");
    }
}

/// Rule 265 on the Summary: the tooltips and the menus of a right click, in the states that differ in what they offer.
fn the_summary_everywhere(run: &mut Run) {
    run.page = "summary".into();
    let size = (1366.0, 2000.0);
    let mut wrong = BTreeSet::new();
    for case in cases().iter().filter(|c| ["calm", "calm, separate", "elevated", "memory"].contains(&c.name)) {
        run.app.summary = Default::default();
        let (all, spoke) = run.everywhere(|run, events| run.summary_frame(Lang::Marked, size, case, events), Rect::EVERYTHING);
        assert!(spoke >= SPOKEN.0, "{}: only {spoke} places had a tooltip or a menu", case.name);
        wrong.extend(unmarked(&all));
    }
    assert_eq!(wrong, BTreeSet::new(), "not from the table");
}

/// Rule 228 on Settings, Appearance: everything between its heading and the next one.
fn the_appearance_section(run: &mut Run) {
    run.page = "settings, appearance".into();
    run.app.page = Page::Settings;
    let mut custom = None;
    let mut wrong = Vec::new();
    // A plain theme, one with drawings, which has a switch for them, and the user's own with the editor.
    for (theme, editor) in [("dark", false), ("forest", false), ("nord", true)] {
        run.app.settings.appearance.theme = theme.into();
        if editor {
            let id = run.app.palettes.duplicate(theme).expect("a copy in the scratch folder");
            run.app.settings.appearance.theme = id.clone();
            custom = Some(id);
        }
        for size in SETTINGS_SIZES {
            let what = format!("{size:?}, {theme}, custom palette: {editor}");
            let mut section = |run: &mut Run, language: &str, heading: &str, next: &str| -> Vec<Drawn> {
                run.app.settings.appearance.language = language.into();
                let drawn = run.settled(size);
                let (top, bottom) = (find(&drawn, heading).ink.top(), find(&drawn, next).ink.top());
                let left = find(&drawn, heading).ink.left() - 1.0;
                wrong.extend(collisions(&drawn, size).into_iter().map(|t| format!("{language}, {what}: {t}")));
                let of: Vec<Drawn> = drawn.into_iter().filter(|d| d.ink.left() >= left && d.ink.top() >= top && d.ink.top() < bottom).collect();
                wrong.extend(under_an_icon(&of, &run.icons).into_iter().map(|t| format!("{language}, {what}: {t}")));
                of
            };
            let en = section(run, "en", "APPEARANCE", "GRAPHS");
            let de = section(run, "de", "DARSTELLUNG", "DIAGRAMME");
            assert!(de.len() > 20 && de.len() == en.len(), "{what}: {} and {} texts", de.len(), en.len());
            wrong.extend(left_english(&de, &en).into_iter().filter(|t| !a_name(run, t)).map(|t| format!("{what}: still English: {t:?}")));
            assert!(has(&de, "Sprache") && has(&de, "Deutsch") && has(&de, "Farbpalette"));
            assert_eq!(has(&de, "Umbenennen"), editor);
            assert_eq!(has(&de, "Dekoration"), theme == "forest");
        }
        // Rule 265, with the tooltips and menus.
        let size = SETTINGS_SIZES[4];
        run.app.settings.appearance.language = "system".into();
        run.app.system_lang = Lang::Marked;
        let drawn = run.settled(size);
        let (top, bottom) = (find(&drawn, "\u{ab}APPEARANCE\u{bb}").ink, find(&drawn, "\u{ab}GRAPHS\u{bb}").ink);
        let section = Rect::from_min_max(pos2(top.left() - 1.0, top.top()), pos2(size.0, bottom.top()));
        let outside: BTreeSet<String> = drawn.iter().filter(|d| !section.contains(d.ink.center())).map(|d| d.text.clone()).collect();
        let (all, spoke) = run.everywhere(|run, events| run.window(size, events), section);
        assert!(spoke >= SPOKEN.1, "only {spoke} places had a tooltip or a menu");
        wrong.extend(unmarked(&all).into_iter().filter(|t| !outside.contains(t) && !a_name(run, t)).map(|t| format!("{theme}, custom palette: {editor}: not from the table: {t:?}")));
        run.app.system_lang = Lang::En;
    }
    // The open list of palettes, with the one of the user.
    for (language, lang) in [("en", Lang::En), ("de", Lang::De), ("system", Lang::Marked)] {
        run.app.settings.appearance.language = language.into();
        run.app.system_lang = lang;
        let size = SETTINGS_SIZES[4];
        let closed = run.settled(size);
        let picker = find(&closed, "Nord copy").ink.center();
        run.click(size, picker);
        let list: Vec<Drawn> = run.settled(size).into_iter().filter(|d| !closed.iter().any(|c| c.text == d.text && c.ink == d.ink)).collect();
        wrong.extend(collisions(&list, size).into_iter().map(|t| format!("{language}, open list: {t}")));
        assert!(run.app.palettes.palettes.iter().all(|p| has(&list, &p.name)), "{language}: {:?}", list.iter().map(|d| &d.text).collect::<Vec<_>>());
        match lang {
            Lang::Marked => wrong.extend(unmarked(&list).into_iter().filter(|t| !a_name(run, t)).map(|t| format!("open list: not from the table: {t:?}"))),
            _ => assert!((if lang == Lang::De { ["Schlicht", "Mit Zeichnungen", "Eigene Farbpaletten"] } else { ["Plain", "With drawings", "Your palettes"] }).iter().all(|t| has(&list, t)), "{language}"),
        }
        run.click(size, picker);
        assert_eq!(run.settled(size).len(), closed.len(), "{language}: the list is still open");
    }
    run.app.system_lang = Lang::En;
    // The step before a palette is deleted, the way back and the deletion itself.
    let id = custom.unwrap();
    run.app.settings.appearance.language = "de".into();
    let size = SETTINGS_SIZES[4];
    let button = find(&run.settled(size), "L\u{f6}schen").ink.center();
    run.click(size, button);
    let asked = run.settled(size);
    let line = find(&asked, "Nord copy l\u{f6}schen?").ink;
    let beside = |t: &str| asked.iter().find(|d| d.text == t && d.ink.center().y > line.top() && d.ink.center().y < line.bottom()).map(|d| d.ink.center()).unwrap_or_else(|| panic!("no {t} beside the question"));
    let (back, delete) = (beside("Abbrechen"), beside("L\u{f6}schen"));
    run.click(size, back);
    assert!(!has(&run.settled(size), "Nord copy l\u{f6}schen?") && run.app.palettes.get(&id).is_some());
    run.click(size, button);
    run.click(size, delete);
    assert!(run.app.palettes.get(&id).is_none(), "the palette is still there");
    run.app.settings.appearance.theme = "dark".into();
    assert_eq!(wrong, Vec::<String>::new());
}

/// Rules 228 and 232 on all sections of the Settings below Appearance.
fn the_other_sections(run: &mut Run) {
    run.page = "settings, other sections".into();
    run.app.page = Page::Settings;
    let mut wrong = Vec::new();
    // What is in the cards from `first` on.
    let below = |d: &Drawn, drawn: &[Drawn], first: &str| {
        let left = find(drawn, first).ink.left() - 1.0;
        d.clip.intersects(d.ink) && d.ink.left() >= left && d.ink.top() >= find(drawn, first).ink.top()
    };
    for state in 0..3 {
        let s = &mut run.app.settings;
        s.general.low_power_on_battery = state == 1;
        s.graphs.color_keyed = state != 1;
        s.graphs.metric_colors = if state == 2 { [("cpu".to_string(), "#112233".to_string())].into() } else { Default::default() };
        s.general.temperature_unit = if state == 1 { "fahrenheit" } else { "celsius" }.into();
        s.general.update_repo = ["", "someone/fork", "no repository"][state].into();
        s.general.update_speed = ["paused", "normal", "high"][state].into();
        // The assistant: off, a model on this PC that was tested, and one in the network with a key. The keys of this app are
        // in memory only, as in each screenshot run.
        let a = &mut s.assistant;
        a.mode = [Mode::Off, Mode::Local, Mode::Remote][state];
        a.base_url = SavedAddress::from_text(["", "http://localhost:11434/v1", "http://192.168.1.20:8080/v1"][state]);
        a.model = ["", "qwen3:8b", "qwen3:8b"][state].into();
        a.probe = if state == 1 { tested(a) } else { Default::default() };
        let set = a.clone();
        for has in [&[][..], &[false], &[false, true]][state] {
            for _ in 0..500 {
                run.settled((1366.0, 7600.0));
                // The app asks what the key store said in its logic, which has no frame here.
                run.app.assistant_ui.tick(&mut run.app.settings, true, false, tmop::settings::default_path, &mut false);
                if run.app.assistant_ui.keys.has() == Some(Ok(*has)) {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            assert_eq!(run.app.assistant_ui.keys.has(), Some(Ok(*has)), "state {state}");
            // With a new key it took over what the settings file says, as from another TMOP.
            run.app.settings.assistant = set.clone();
            if state == 2 && !has {
                run.app.assistant_ui.keys.draft.text().push_str("made-up-key");
                run.app.assistant_ui.store_key(&run.app.settings.assistant);
            }
        }
        for (width, _) in SETTINGS_SIZES {
            let size = (width, 7600.0);
            let what = format!("{width}, state {state}");
            let mut frame = |run: &mut Run, language: &str, first: &str| -> Vec<Drawn> {
                run.app.settings.appearance.language = language.into();
                let drawn = run.settled(size);
                let of: Vec<Drawn> = drawn.iter().filter(|d| below(d, &drawn, first) && !bar(d, size)).cloned().collect();
                wrong.extend(collisions(&of, size).into_iter().map(|t| format!("{language}, {what}: {t}")));
                wrong.extend(under_an_icon(&of, &run.icons).into_iter().map(|t| format!("{language}, {what}: {t}")));
                of
            };
            let en = frame(run, "en", "GRAPHS");
            let de = frame(run, "de", "DIAGRAMME");
            assert!(de.len() > 100 && de.len() == en.len(), "{what}: {} and {} texts", de.len(), en.len());
            wrong.extend(left_english(&de, &en).into_iter().filter(|t| !a_setting(t)).map(|t| format!("{what}: still English: {t:?}")));
            let of_the_assistant = [&["Aus"][..], &["Testen", "F\u{fc}r diese Adresse ist kein Schl\u{fc}ssel gespeichert. Viele Modelle auf einem PC brauchen keinen."], &["Entfernen", "Speichern", "Was gesendet werden darf"]][state];
            for want in of_the_assistant {
                assert!(has(&de, want), "{want} in state {state}: {:?}", de.iter().map(|d| &d.text).collect::<Vec<_>>());
            }
            for want in ["Energiesparmodus", "Verlauf l\u{f6}schen", "Einstellungsordner \u{f6}ffnen", "Release Notes"] {
                assert!(has(&de, want), "{want}");
            }
        }
        // Rule 265, with the tooltips and menus.
        let size = (SETTINGS_SIZES[4].0, 7600.0);
        run.app.settings.appearance.language = "system".into();
        run.app.system_lang = Lang::Marked;
        let drawn = run.settled(size);
        let top = find(&drawn, "\u{ab}GRAPHS\u{bb}").ink;
        let area = Rect::from_min_max(pos2(top.left() - 1.0, top.top()), pos2(size.0, size.1 - 30.0));
        let outside: BTreeSet<String> = drawn.iter().filter(|d| !area.contains(d.ink.center())).map(|d| d.text.clone()).collect();
        let (all, spoke) = run.everywhere(|run, events| run.window(size, events), area);
        assert!(state != 2 || spoke >= 2, "only {spoke} places had a tooltip or a menu");
        wrong.extend(unmarked(&all).into_iter().filter(|t| !outside.contains(t) && !a_setting(t)).map(|t| format!("state {state}: not from the table: {t:?}")));
        run.app.system_lang = Lang::En;
    }
    // The step before the history is deleted, and the way back.
    run.app.settings.appearance.language = "de".into();
    let size = (1000.0, 7600.0);
    let button = find(&run.settled(size), "Verlauf l\u{f6}schen").ink.center();
    run.click(size, button);
    let asked = run.settled(size);
    assert!(["Den gesamten Verlauf l\u{f6}schen?", "Abbrechen", "L\u{f6}schen"].iter().all(|t| has(&asked, t)), "{asked:?}");
    wrong.extend(collisions(&asked, size));
    run.click(size, find(&asked, "Abbrechen").ink.center());
    assert!(has(&run.settled(size), "Verlauf l\u{f6}schen"));
    let s = &mut run.app.settings;
    (s.general, s.graphs, s.assistant) = (new_settings().general, new_settings().graphs, new_settings().assistant);
    assert_eq!(wrong, Vec::<String>::new());
}

/// What a test found of the model that is set.
fn tested(a: &Assistant) -> Probe {
    Probe { base_url: a.base_url.clone(), model: a.model.clone(), answers: true, tools: Some(true), structured: Some(OutputMode::Schema), at: 1_000_000, ..Default::default() }
}

/// What is a name or an address in the sections below Appearance.
fn a_setting(t: &str) -> bool {
    let of_the_program = [tmop::update::RELEASE_REPO, "someone/fork", "no repository", "TMOP \u{2014} Task Manager OverPowered"].contains(&t) || t.starts_with(env!("CARGO_PKG_VERSION"));
    // The colours of the graphs, too.
    let color = t.len() == 7 && t.starts_with('#') && t[1..].chars().all(|c| c.is_ascii_hexdigit());
    let of_the_assistant = ["Ollama", "LM Studio", "llama.cpp server", "qwen3:8b", "http://localhost:11434/v1", "http://192.168.1.20:8080/v1"].contains(&t);
    // The header names the PC once that is known, which can be in the middle of the test.
    of_the_program || t == tmop::shot::MACHINE || color || of_the_assistant || t.starts_with("https://github.com/") || t == "Kernel"
}

/// The palette, the font and the skin are names; the clock face of the popout is one too.
fn a_name(run: &Run, t: &str) -> bool {
    ["Dark", "Light", "Nord", "Nord copy", "Classic", "Deutsch", "English"].contains(&t) || run.app.catalog.skins.iter().any(|s| s.name == t) || run.app.palettes.palettes.iter().any(|p| p.name == t)
}

/// Rules 226 and 231: a table with German titles writes its CSV file with the English names, and a column order saved before
/// there were languages is still followed.
fn the_first_table(run: &mut Run) {
    run.page = "benchmarks".into();
    let size = (1366.0, 1200.0);
    run.app.page = Page::Benchmarks;
    run.app.settings.appearance.language = "de".into();
    run.app.settings.window.table_column_order.insert("bench-table".into(), ["Finished", "Result", "Test", "Details"].map(String::from).to_vec());
    run.settled(size);
    run.app.bench.history = vec![BenchResult { test: Test::ALL[0], value: 12.5, when: "2025-12-25 14:03:09".into(), detail: "made up".into(), buffered: false }];
    let drawn = run.settled(size);
    let x = ["BEENDET \u{2193}", "ERGEBNIS", "TEST", "DETAILS"].map(|t| find(&drawn, t).ink.left());
    assert!(x.is_sorted(), "{x:?}");
    for events in clicking(egui::PointerButton::Secondary, find(&drawn, "TEST").ink.center()) {
        run.window(size, events);
    }
    let menu = run.settled(size);
    run.copied.clear();
    run.click(size, find(&menu, "Tabelle als CSV kopieren").ink.center());
    run.settled(size);
    let csv = run.copied.pop().expect("the table was copied");
    assert_eq!(csv.lines().next(), Some("Finished,Result,Test,Details"), "{csv}");
    assert!(csv.lines().nth(1).is_some_and(|l| l.contains(",CPU single thread,")), "{csv}");
    run.app.settings.window.table_column_order.clear();
    run.app.page = Page::Settings;
}

/// Rules 228 and 232 on the header and the status bar, in each width: with low-power mode and the notice of the assistant.
fn the_bars(run: &mut Run) {
    run.page = "settings, bars".into();
    run.app.page = Page::Settings;
    run.app.settings.general.low_power = true;
    let mut wrong = Vec::new();
    let mut all = BTreeSet::new();
    // With the buttons of TMOP's own title bar and without them.
    let own_title_bar = run.app.own_title_bar;
    for (remote, buttons) in [(false, false), (false, true), (true, false), (true, true)] {
        run.app.own_title_bar = buttons;
        let a = &mut run.app.settings.assistant;
        (a.mode, a.base_url) = if remote { (Mode::Remote, SavedAddress::from_text("https://models.example.com/v1")) } else { (Mode::Off, SavedAddress::None) };
        for (width, _) in SETTINGS_SIZES {
            let size = (width, 700.0);
            let mut frame = |run: &mut Run, language: &str| -> Vec<Drawn> {
                run.app.settings.appearance.language = language.into();
                let mut drawn = run.settled(size);
                drawn.retain(|d| bar(d, size) && d.ink.right() >= 84.0);
                wrong.extend(collisions(&drawn, size).into_iter().map(|t| format!("{language}, {width}, {remote}: {t}")));
                wrong.extend(under_an_icon(&drawn, &run.icons).into_iter().map(|t| format!("{language}, {width}, {remote}: {t}")));
                drawn
            };
            let (en, de) = (frame(run, "en"), frame(run, "de"));
            wrong.extend(left_english(&de, &en).into_iter().filter(|t| !NAMES.contains(&t.as_str())).map(|t| format!("{width}, {remote}: still English: {t:?}")));
            all.extend(de.into_iter().map(|d| d.text));
        }
    }
    assert_eq!(wrong, Vec::<String>::new());
    for want in ["Energiesparmodus", "Datenquellen OK", "Strg K", "im Internet", "Daten verlassen diesen PC: models.example.com"] {
        assert!(all.contains(want), "{want:?} was never drawn: {all:#?}");
    }
    // Tooltips and menus, and the menu behind the dots.
    run.app.own_title_bar = true;
    run.app.settings.appearance.language = "system".into();
    run.app.system_lang = Lang::Marked;
    let size = (1366.0, 700.0);
    let mut seen = Vec::new();
    for strip in [Rect::from_min_max(pos2(0.0, 0.0), pos2(size.0, 64.0)), Rect::from_min_max(pos2(0.0, size.1 - 30.0), pos2(size.0, size.1)), Rect::from_min_max(pos2(0.0, 64.0), pos2(84.0, size.1 - 30.0))] {
        let page: BTreeSet<String> = run.settled(size).into_iter().filter(|d| !bar(d, size)).map(|d| d.text).collect();
        let (texts, spoke) = run.everywhere(|run, events| run.window(size, events), strip);
        assert!(spoke >= 3, "only {spoke} places of {strip:?} had a tooltip or a menu");
        seen.extend(texts.into_iter().filter(|d| !page.contains(&d.text)));
    }
    let dots = pos2(size.0 - 28.0 - 20.0 - if run.app.own_title_bar { 137.0 } else { 0.0 }, 36.0);
    let before: BTreeSet<String> = run.settled(size).into_iter().filter(|d| !bar(d, size)).map(|d| d.text).collect();
    run.click(size, dots);
    let menu: Vec<Drawn> = run.settled(size).into_iter().filter(|d| !before.contains(&d.text)).collect();
    assert!(menu.iter().any(|d| d.text == "\u{ab}Refresh now\u{bb}"), "the menu did not open: {menu:?}");
    seen.extend(menu);
    egui::Popup::close_all(&run.ctx);
    let left: BTreeSet<String> = unmarked(&seen).into_iter().filter(|t| !NAMES.contains(&outside(t).as_str())).collect();
    assert_eq!(left, BTreeSet::new(), "not from the table");
    // The window buttons, each pointed at.
    for i in 0..3 {
        run.window(size, vec![Event::PointerMoved(pos2(size.0 - 12.0 - 20.0 - 44.0 * i as f32, 36.0))]);
        seen.extend(run.settled(size));
    }
    for want in ["\u{ab}Minimize\u{bb}", "\u{ab}Maximize\u{bb}", "\u{ab}Close\u{bb}"] {
        assert!(seen.iter().any(|d| d.text == want), "no tooltip {want}");
    }
    run.app.own_title_bar = own_title_bar;
    run.app.system_lang = Lang::En;
    run.app.settings.general.low_power = false;
    run.app.settings.assistant.mode = Mode::Off;
}

/// Names in the header and the status bar: the program, the made-up PC, the made-up address.
const NAMES: &[&str] = &["TMOP", "DESKTOP \u{b7} user", "TMOP (Task Manager OverPowered)", "models.example.com", "DISK", "\u{21e7}"];

/// `text` without its marked parts.
fn outside(text: &str) -> String {
    let rest: String = text.split('\u{ab}').enumerate().map(|(i, part)| if i == 0 { part } else { part.split_once('\u{bb}').map_or("", |p| p.1) }).collect();
    rest.trim_matches([' ', ',', '.']).to_string()
}

fn bar(d: &Drawn, size: (f32, f32)) -> bool {
    d.clip.intersects(d.ink) && (d.ink.bottom() < 64.0 || d.ink.top() > size.1 - 30.0 || d.ink.right() < 84.0)
}

/// Rules 228 and 232 on the popout, with every skin TMOP brings: German fits where the skin has room for the English.
fn the_popout(run: &mut Run) {
    run.page = "popout".into();
    let mut wrong = Vec::new();
    let mut skins = run.app.catalog.skins.clone();
    skins.push(run.app.current_skin());
    for (case, age) in cases().into_iter().flat_map(|c| [Age::Now, Age::Old(12), Age::Old(200), Age::Gone(200)].map(|a| (c.clone(), a))) {
        let snap = if age.is_gone() { case.snap.without_readings() } else { case.snap.clone() };
        for skin in &skins {
            let mut frame = |lang: Lang| -> Vec<Drawn> {
                let size = tmop::ui::popout::desired_size(skin);
                let size = (size.x, size.y);
                let mut hist = History::new(60);
                (0..3).for_each(|_| hist.push(&case.snap));
                let smooth = Smooth { cpu: snap.cpu.total_pct, ..Default::default() };
                let fd = FrameData { snap: &snap, taken: &case.snap, age, hist: &hist, rows: &case.rows, smooth: &smooth, pal: tmop::ui::theme::DARK, lang, metric_colors: Default::default(), bloom: 0.0, phase: 0.0, glide: false, time: 0.0, show_self: false, lasting: case.lasting, gpus_separated: case.separate, disks_separated: case.separate };
                let input = run.input(size, Vec::new());
                let app = &mut run.app;
                let mut out = run.ctx.run_ui(input, |root| {
                    egui::CentralPanel::default().frame(egui::Frame::new()).show(root, |ui| {
                        tmop::ui::popout::draw(ui, ui.max_rect(), skin, &fd, 1.0, false, tmop::platform::transparency::Corners::Square, &mut app.popout_textures, &mut app.icons);
                    });
                });
                out.textures_delta.clear();
                run.lang = lang;
                run.take(out)
            };
            let size = tmop::ui::popout::desired_size(skin);
            let (en, de, marked) = (frame(Lang::En), frame(Lang::De), frame(Lang::Marked));
            let what = format!("{}, {}, {age:?}", skin.name, case.name);
            let known = collisions(&en, (size.x, size.y)).len();
            let german = collisions(&de, (size.x, size.y));
            if german.len() > known {
                wrong.push(format!("{what}: {german:?}"));
            }
            let names = [skin.name.clone(), skin.header.as_ref().and_then(|h| h.title.clone()).unwrap_or_default(), "TMOP".into()];
            let name = |t: &String| names.iter().any(|n| n.eq_ignore_ascii_case(t)) || ["DISK", "TEMP", "TMOP Popout"].contains(&t.as_str());
            // The word of the health line that is set apart in its colour, cut out of the text without its marks.
            let level = |t: &String| ["good", "elevated", "critical"].contains(&t.as_str());
            wrong.extend(left_english(&de, &en).into_iter().filter(|t| !name(t)).map(|t| format!("{what}: still English: {t:?}")));
            wrong.extend(unmarked(&marked).into_iter().filter(|t| !name(t) && !level(t)).map(|t| format!("{what}: not from the table: {t:?}")));
        }
    }
    assert_eq!(wrong, Vec::<String>::new());
}

/// Rule 229: the sidebar in German, and every label within its entry.
fn the_sidebar(run: &mut Run) {
    run.page = "settings".into();
    for language in ["en", "de"] {
        run.app.settings.appearance.language = language.into();
        let lang = run.app.lang();
        for size in [(900.0, 600.0), (1200.0, 1200.0)] {
            run.app.page = Page::Settings;
            let drawn = run.settled(size);
            let rail: Vec<&Drawn> = drawn.iter().filter(|d| d.ink.right() < 84.0 && d.ink.top() > 64.0 && d.ink.bottom() < size.1 - 30.0).collect();
            assert!(rail.len() > 8, "{rail:?}");
            for d in &rail {
                assert!(d.ink.left() >= 11.0 && d.ink.right() <= 72.0, "{:?} leaves its entry: {:?}", d.text, d.ink);
            }
            if size.1 > 1000.0 {
                let labels: Vec<&str> = rail.iter().map(|d| d.text.as_str()).collect();
                for p in Page::NAV.iter().filter(|p| p.supported(&run.app.caps)).chain([&Page::Settings]) {
                    assert!(labels.contains(&p.rail_label(lang)), "{p:?} in {language}: {labels:?}");
                }
            }
        }
    }
}

/// Rule 227: the setting decides from the next frame on; an unknown value is English and stays; picking a language writes it.
fn the_setting(run: &mut Run) {
    run.page = "settings".into();
    let size = (1200.0, 2400.0);
    run.app.page = Page::Settings;
    for (value, system, want) in [("en", Lang::De, "Settings"), ("de", Lang::En, "Einstellungen"), ("system", Lang::De, "Einstellungen"), ("system", Lang::En, "Settings"), ("tlh", Lang::De, "Settings")] {
        run.app.settings.appearance.language = value.into();
        run.app.system_lang = system;
        assert!(has(&run.settled(size), want), "{value}, system {system:?}");
        assert_eq!(run.app.settings.appearance.language, value);
    }
    // Chinese, and English on a machine without a font for it, which is known only after a moment.
    for (value, system) in [("zh-CN", Lang::De), ("system", Lang::ZhCn)] {
        run.app.settings.appearance.language = value.into();
        run.app.system_lang = system;
        let drawn = run.settled(size);
        assert!(has(&drawn, "\u{8bbe}\u{7f6e}") || run.app.lang() == Lang::En && has(&drawn, "Settings"), "{value}, system {system:?}");
        assert_eq!(run.app.settings.appearance.language, value);
        // The way back for who cannot read it, in the words of the language it leads to: in every size, inside the window.
        for (to, text) in Lang::ZhCn.ways_out() {
            for size in [size, (720.0, 480.0)] {
                run.app.settings.appearance.language = value.into();
                let drawn = run.settled(size);
                if run.app.lang() == Lang::ZhCn {
                    let button = find(&drawn, text).ink;
                    assert!(button.right() < size.0 && button.bottom() < size.1, "{text} at {size:?}: {button:?}");
                    run.click(size, button.center());
                    assert_eq!(run.app.settings.appearance.language, to.id());
                    assert!(!has(&run.settled(size), text), "{text}: there is nothing to go back from");
                }
            }
        }
    }
    assert!(Lang::En.ways_out().is_empty() && Lang::De.ways_out().is_empty());
    run.app.settings.appearance.language = "en".into();
    // The choice itself: opened, then Deutsch picked.
    run.app.system_lang = Lang::En;
    let drawn = run.settled(size);
    let row = find(&drawn, "Language").ink.center().y;
    let shown = drawn.iter().find(|d| d.text == "English" && (d.ink.center().y - row).abs() < 40.0).expect("the language in use").ink.center();
    run.click(size, shown);
    let open = run.settled(size);
    for choice in ["System (English)", "Deutsch", Lang::ZhCn.listed()] {
        find(&open, choice);
    }
    run.click(size, find(&open, "Deutsch").ink.center());
    assert_eq!(run.app.settings.appearance.language, "de");
    let saved = Settings::load(&tmop::settings::default_path());
    assert_eq!(saved.settings.appearance.language, "de", "in the file in the scratch folder");
    assert!(has(&run.settled(size), "Darstellung"));
}

/// A page alone, drawn after `events`.
type Page1<'a> = dyn FnMut(&mut Run, Lang, (f32, f32), Vec<Event>) -> Vec<Drawn> + 'a;

/// Rules 228 and 232 on one page that `frame` draws: German at rest in each of `sizes`, and the pointer everywhere at `pointer`,
/// where at least so many places have something to say. `own` knows the names and figures of the page. Adds what is wrong to
/// `wrong` and what was drawn in German to `all`.
struct Look<'a> {
    what: &'a str,
    own: &'a dyn Fn(&str) -> bool,
    /// The page has a table that scrolls sideways where it has no room: what goes on past the right edge is reached that way.
    table: bool,
    wrong: &'a mut Vec<String>,
    all: &'a mut BTreeSet<String>,
}

impl Look<'_> {
    fn at_rest(&mut self, run: &mut Run, sizes: &[(f32, f32)], frame: &mut Page1<'_>) {
        run.page = self.what.split(',').next().unwrap().into();
        for &size in sizes {
            let mut settled = |run: &mut Run, lang: Lang| {
                (0..3).for_each(|_| drop(frame(run, lang, size, Vec::new())));
                frame(run, lang, size, Vec::new())
            };
            let (what, own) = (format!("{} at {size:?}", self.what), self.own);
            let en = settled(run, Lang::En);
            let known = collisions(&en, size);
            let marked = settled(run, Lang::Marked);
            let de = settled(run, Lang::De);
            self.wrong.extend(under_an_icon(&de, &run.icons).into_iter().map(|t| format!("{what}: {t}")));
            self.wrong.extend(left_english(&de, &en).into_iter().filter(|t| !own(t)).map(|t| format!("{what}: still English: {t:?}")));
            // Beside a panel a table ends before the window does: there its last column holds names.
            let inside: Vec<Drawn> = de.iter().filter(|d| !self.table || d.ink.right() <= d.clip.right() || (d.clip.right() < size.0 - 34.0 && !own(&d.text))).cloned().collect();
            self.wrong.extend(collisions(&inside, size).into_iter().filter(|t| !known.contains(t)).map(|t| format!("{what}: {t}")));
            // A name gives way to the title of the column beside it.
            self.wrong.extend(shortened(&de, &en).into_iter().filter(|t| !own(t)).map(|t| format!("{what}: shortened: {t:?}")));
            self.wrong.extend(unmarked(&marked).into_iter().filter(|t| !own(&outside(t))).map(|t| format!("{what}: not from the table: {t:?}")));
            self.all.extend(de.into_iter().map(|d| d.text));
        }
    }

    fn with_the_pointer(&mut self, run: &mut Run, size: (f32, f32), least: usize, frame: &mut Page1<'_>) {
        run.page = self.what.split(',').next().unwrap().into();
        let (seen, spoke) = run.everywhere(|run, events| frame(run, Lang::Marked, size, events), Rect::EVERYTHING);
        assert!(spoke >= least, "{}: only {spoke} places had a tooltip or a menu", self.what);
        // A right click on a recording shows its file, which the test only writes down (`tmop::platform::outside`).
        let shown = |r: &Request| matches!(r, Request::Reveal(p) if p.to_string_lossy().ends_with(".made"));
        let asked = outside::take();
        let recordings = self.what.starts_with("recorder") && self.what != "recorder, empty";
        assert!(recordings != asked.is_empty() && asked.iter().all(shown), "{}: {asked:?}", self.what);
        let own = self.own;
        self.wrong.extend(unmarked(&seen).into_iter().filter(|t| !own(&outside(t))).map(|t| format!("{}, pointer: not from the table: {t:?}", self.what)));
    }
}

/// The German texts cut short with an ellipsis for want of room, where the English page shows a whole text in the same place.
fn shortened(de: &[Drawn], en: &[Drawn]) -> BTreeSet<String> {
    let short = |d: &&Drawn| d.short && d.clip.intersects(d.ink);
    let there = |a: &Drawn, b: &Drawn| (a.ink.center().y - b.ink.center().y).abs() < 3.0 && ((a.ink.left() - b.ink.left()).abs() < 3.0 || (a.ink.right() - b.ink.right()).abs() < 3.0);
    // Lower or higher, as the texts above take more or fewer lines, but in the same column and with the same figures.
    let figures = |d: &Drawn| d.text.chars().filter(char::is_ascii_digit).collect::<String>();
    let moved = |a: &Drawn, b: &Drawn| (a.ink.left() - b.ink.left()).abs() < 3.0 && (a.ink.center().y - b.ink.center().y).abs() < 100.0 && !figures(a).is_empty() && figures(a) == figures(b);
    de.iter().filter(short).filter(|d| !en.iter().any(|e| short(&e) && (there(d, e) || moved(d, e)))).map(|d| d.text.clone()).collect()
}

/// A snapshot with every reading the Performance page shows.
fn full_snapshot() -> Snapshot {
    use tmop::metrics::{drive_temp::DriveTemp, GpuProcessUsage, GpuTemp, GpuTempKind, GpuThermal};
    let mut s = cases().remove(2).snap;
    s.cpu.name = "Made Up GPU maker's CPU".into();
    (s.cpu.kernel_pct, s.cpu.current_mhz, s.cpu.boost_mhz, s.cpu.logical_count) = (Some(3.0), Some(4200), Some(5000), 8);
    (s.cpu.per_core_pct, s.cpu.per_core_mhz) = (vec![Some(12.0); 8], vec![4200; 8]);
    (s.cpu.limit, s.cpu.mhz_limit, s.cpu.max_mhz) = (Some(CpuLimit::Performance { pct: 80.0, flags: Some(1) }), Some(3400), Some(5000));
    (s.memory.commit_used, s.memory.commit_limit, s.memory.swap_total, s.memory.swap_used) = (Some(20 * GB), Some(40 * GB), Some(8 * GB), Some(GB));
    (s.memory.hard_faults, s.memory.pages_read) = (Some(12.0), Some(40.0));
    s.memory.cached = Some(30 * GB);
    (s.process_count, s.thread_count, s.handle_count, s.uptime) = (Some(200), Some(3000), Some(90_000), Some(Duration::from_secs(9000)));
    let engines = || vec![("3D".to_string(), 12.0), ("Copy".to_string(), 1.0)];
    let kinds = [GpuTempKind::Gpu, GpuTempKind::HotSpot, GpuTempKind::Memory, GpuTempKind::MemoryJunction];
    (s.gpu.engines, s.gpu.dedicated_used, s.gpu.dedicated_total, s.gpu.shared_used, s.gpu.shared_total) = (engines(), Some(3 * GB), Some(12 * GB), Some(GB), Some(16 * GB));
    for a in &mut s.gpu.adapters {
        (a.engines, a.shared_used, a.shared_total, a.power_w, a.clock_mhz, a.temperature_c) = (engines(), Some(GB), Some(16 * GB), Some(120.0), Some(1800), Some(52.0));
        a.temps = kinds.map(|kind| GpuTemp { kind, c: 52.0, source: "HWiNFO" }).to_vec();
        s.thermal.gpu.extend(kinds.map(|kind| GpuThermal { label: format!("{} \u{b7} {} (HWiNFO)", a.name, kind.label()), kind, c: 52.0, source: "HWiNFO", held: true }));
    }
    s.gpu.processes = vec![GpuProcessUsage { pid: 1, gpu_id: "gpu0".into(), utilization_pct: 9.0, engines: engines(), dedicated: Some(GB), shared: Some(GB) }, GpuProcessUsage { pid: 77, gpu_id: "gpu1".into(), utilization_pct: 0.0, ..Default::default() }];
    for d in &mut s.disk.drives {
        d.title = format!("{} (C: D:)", d.name);
        (d.volumes, d.model, d.firmware, d.space) = ("C: D:".into(), "Made Up GPU disk".into(), "1.0".into(), Some((GB, 4 * GB)));
        d.temperature = Some(DriveTemp { c: 41.0, sensors: Vec::new(), warning_c: Some(80.0), critical_c: Some(90.0), source: "IOCTL" });
    }
    s.disk.drives[1].model.clear();
    s.disk.space = Some((2 * GB, 8 * GB));
    (s.network.link_bps, s.network.utilization_pct) = (Some(1e9), Some(4.4));
    (s.thermal.zones, s.thermal.sources) = (vec![("TZ00".into(), 30.0), ("TZ01".into(), 60.0)], "ACPI: 2".into());
    (s.thermal.cpu, s.thermal.cpu_source) = (Some(("Tctl/Tdie".into(), 44.0)), Some("PawnIO".into()));
    s
}

/// The Performance page's own names: the engines of a GPU, the sources of a temperature, words German has too.
fn of_performance(t: &str) -> bool {
    const NAMES: &[&str] = &[
        "3D", "Copy", "PawnIO", "hwmon", "HWiNFO", "HWINFO", "Tctl/Tdie", "TCTL/TDIE", "TZ00", "TZ01", "ACPI", "WDDM", "Page-ins", "Temp", "TEMP", "Threads", "THREADS", "Handles", "HANDLES", "Swap", "SWAP", "Firmware", "FIRMWARE", "Container", "CONTAINER", "CONTAINERS", "Engine", "Host", "Heatmap", "heatmap", "PID", "Gb", "K", "T",
        "WINDOWS", "SYSTEM", "Up", "hours", "local", "KERNEL", "Kernel", "Boost", "Docker", "DOCKER", "Watt", "L3", "C", "D", "max",
    ];
    t.split('\u{b7}').all(|part| {
        let part = part.trim().trim_end_matches('\u{2026}');
        let part = if part.starts_with("MADE UP GPU") || part.starts_with("OTHER GPU") { "" } else { part };
        NAMES.contains(&part) || same_in_both(part) || part.trim_end_matches("(HWINFO)").trim().split(|c: char| !c.is_alphanumeric() && c != '/').filter(|w| w.chars().any(char::is_alphabetic)).all(|w| NAMES.contains(&w) || same_in_both(w) || matches!(w, "GB/s" | "MB/s" | "KB/s" | "B/s" | "W" | "8C" | "16T" | "Gb/s" | "/s" | "MT/s"))
    })
}

fn the_performance_page(run: &mut Run) {
    use tmop::docker::model::{Container, ContainerState, EngineStatus, StatsSample, Totals};
    use tmop::metrics::GpuRead;
    use tmop::ui::{performance::CoreView, Device};
    let rows = programs();
    let (full, bare) = (full_snapshot(), Snapshot::default());
    let mut asleep = full.clone();
    for (a, read) in asleep.gpu.adapters.iter_mut().zip([GpuRead::Asleep, GpuRead::Held]) {
        a.read = read;
    }
    // No temperature, no figure of the GPU, one core, one zone.
    let mut poor = full.clone();
    (poor.gpu.utilization_pct, poor.thermal) = (None, Default::default());
    poor.disk.drives.clear();
    (poor.cpu.logical_count, poor.gpu.engines) = (1, Vec::new());
    poor.cpu.limit = Some(CpuLimit::Throttle { core: Some(12_345), package: Some(67_890), rose: Some(true) });
    poor.gpu.adapters.iter_mut().for_each(|a| (a.utilization_pct, a.unified, a.temps, a.temperature_c) = (None, true, Vec::new(), None));
    poor.gpu.processes.clear();
    let mut partial = full.clone();
    (partial.gpu.note, partial.gpu.adapters[0].partial) = (Some("the note".into()), true);
    partial.thermal.zones.truncate(1);
    partial.thermal.cpu = None;
    run.app.caps.thermal = true;
    let details = tmop::pro::inventory::CpuDetails { sockets: 1, cores: 8, logical: 16, virtualization: Some(true), fast_startup: Some(false), ..Default::default() };
    run.app.pro.cpu_details = Some(details);
    run.app.perf.thermal_peak = Some((71.0, "14:03".into()));
    // A Docker engine with two containers.
    run.app.docker.last_status = EngineStatus::Connected;
    let container = |id: &str, state| Container { id: id.into(), name: format!("{id}.made"), state, status: "Up 2 hours".into(), ..Default::default() };
    let snap = &mut run.app.docker.ui.snap;
    snap.active = "local".into();
    snap.totals = Totals { containers: 2, running: 1, cpu_pct: Some(4.0), mem_used: Some(GB), net_rx_bps: Some(1e6), net_tx_bps: Some(1e6), blk_read_bps: Some(1e6), blk_write_bps: Some(1e6), ..Default::default() };
    let states = [ContainerState::Running, ContainerState::Exited, ContainerState::Paused, ContainerState::Restarting, ContainerState::Created, ContainerState::Removing, ContainerState::Dead, ContainerState::Unknown];
    snap.containers = states.into_iter().enumerate().map(|(i, s)| container(&format!("c{i}"), s)).collect();
    snap.stats_last = [("c0".to_string(), StatsSample { cpu_pct: Some(4.0), mem_used: Some(GB), ..Default::default() })].into_iter().collect();

    let (mut wrong, mut all) = (Vec::new(), BTreeSet::new());
    let mut one = |run: &mut Run, name: &str, snap: &Snapshot, device: Device, separate: bool, sizes: &[(f32, f32)], least: Option<usize>| {
        let mut hist = History::new(60);
        (0..3).for_each(|_| hist.push(snap));
        let activity = run.app.settings.window.gpu_activity_expanded;
        let long = Duration::from_secs(200);
        let lasting = Lasting { cpu: long, disk: long, at_level: [long; 4] };
        let smooth = Smooth { cpu: snap.cpu.total_pct, memory: snap.memory.used_pct, disk: snap.disk.active_pct, gpu: snap.gpu.utilization_pct, net: Some(3.0), per_core: snap.cpu.per_core_pct.clone(), ..Default::default() };
        let mut frame = |run: &mut Run, lang: Lang, size: (f32, f32), events: Vec<Event>| {
            // What was clicked does not matter here: each frame shows the same.
            run.app.device = device;
            run.app.settings.window.gpu_activity_expanded = activity;
            // Kept fresh: after a minute the page would read the power plan of this computer.
            load(&mut run.app.pro.power, &Err("made up".to_string()));
            let fd = FrameData { snap, taken: snap, age: Age::Now, hist: &hist, rows: &rows, smooth: &smooth, pal: tmop::ui::theme::DARK, lang, metric_colors: Default::default(), bloom: 0.0, phase: 0.0, glide: false, time: 0.0, show_self: false, lasting, gpus_separated: separate, disks_separated: separate };
            run.lang = lang;
            run.page(size, events, |app, ui| app.performance_page(ui, &fd))
        };
        let what = format!("performance {device:?}, {name}, separate {separate}");
        let mut look = Look { what: &what, own: &of_performance, table: false, wrong: &mut wrong, all: &mut all };
        look.at_rest(run, sizes, &mut frame);
        if let Some(least) = least {
            look.with_the_pointer(run, (1366.0, 2000.0), least, &mut frame);
        }
        if name == "full" && device == Device::Gpu && !separate {
            same_csv(run, ("GPU", "GPU"), &mut frame);
            if run.app.caps.proc.gpu {
                let csv = same_csv(run, ("PROCESS", "PROZESS"), &mut frame);
                assert!(csv.contains("Process 77"), "{csv}");
            }
        }
    };
    const HIGH: [(f32, f32); 6] = [(900.0, 600.0), (900.0, 2600.0), (1000.0, 2600.0), (1200.0, 2600.0), (1366.0, 2600.0), (1920.0, 2600.0)];
    run.app.settings.window.performance_cpus_expanded = true;
    one(run, "activity folded", &full, Device::Gpu, false, &HIGH, None);
    run.app.settings.window.gpu_activity_expanded = true;
    for device in Device::ALL {
        run.app.perf.core_view = CoreView::Graphs;
        one(run, "full", &full, device, false, &HIGH, Some(1));
        run.app.perf.core_view = CoreView::Heatmap;
        one(run, "full", &full, device, true, &HIGH, None);
        run.app.settings.window.performance_cpus_expanded = false;
        one(run, "poor", &poor, device, false, &HIGH, None);
        run.app.settings.window.performance_cpus_expanded = true;
    }
    one(run, "poor", &poor, Device::Gpu, true, &HIGH[1..], None);
    for separate in [false, true] {
        one(run, "asleep", &asleep, Device::Gpu, separate, &HIGH, None);
        one(run, "partial", &partial, Device::Gpu, separate, &HIGH, None);
        one(run, "partial", &partial, Device::Thermal, separate, &HIGH, None);
    }
    for device in [Device::Cpu, Device::Memory, Device::Disk, Device::Network] {
        one(run, "before the first sample", &bare, device, false, &HIGH, None);
    }
    run.app.docker.last_status = EngineStatus::Unknown;
    run.app.docker.ui.snap = Default::default();
    run.app.settings.window.gpu_activity_expanded = false;
    assert_eq!(wrong, Vec::<String>::new());
    // Where the system does not tell the GPU load of a process, the page says that.
    let gpu_process = if run.app.caps.proc.gpu { "Prozess 77" } else { "Dieses System meldet keine GPU-Auslastung einzelner Prozesse" };
    for want in ["Arbeitsspeicher", "Datentr\u{e4}ger", "Temperaturen", "8 Kerne \u{b7} 16 Threads \u{b7} Basis 3.40 GHz", "LOGISCHE PROZESSOREN \u{b7} GESAMT", "CPU-DETAILS", "Leistungslimit", "80% \u{b7} Flags 0x1", "Hitzedrosselungen (Kern)", "12345", "Hitzedrosselungen (Paket)", "67890", "Taktlimit", "Basisgeschwindigkeit", "In Verwendung", "Dedizierter Speicher", "GPU-AKTIVIT\u{c4}T", gpu_process, "Aktive Zeit", "Datentr\u{e4}ger 0 (C: D:)", "Verbindungsgeschwindigkeit", "2 Temperaturzonen", "1 / 2 aktiv", "wird neu gestartet", "AUSLASTUNG", "gruppiert", "einzeln"] {
        assert!(all.contains(want), "{want:?} was never drawn: {all:#?}");
    }
}

/// The frame a page without a selected device is drawn in: made-up readings, calm.
fn plain(run: &mut Run, lang: Lang, size: (f32, f32), events: Vec<Event>, taken: &Snapshot, rows: &[ProcessRow], draw: impl FnMut(&mut App, &mut egui::Ui, &FrameData<'_>)) -> Vec<Drawn> {
    let mut draw = draw;
    let mut hist = History::new(60);
    (0..3).for_each(|_| hist.push(taken));
    let gone = run.age.is_gone().then(|| taken.without_readings());
    let snap = gone.as_ref().unwrap_or(taken);
    let long = Duration::from_secs(200);
    let lasting = Lasting { cpu: long, disk: long, at_level: [long; 4] };
    let smooth = Smooth { cpu: snap.cpu.total_pct, memory: snap.memory.used_pct, disk: snap.disk.active_pct, gpu: snap.gpu.utilization_pct, net: Some(3.0), clock: snap.cpu.current_mhz.map(|m| m as f32), per_core_mhz: snap.cpu.per_core_mhz.iter().map(|m| *m as f32).collect(), ..Default::default() };
    let fd = FrameData { snap, taken, age: run.age, hist: &hist, rows, smooth: &smooth, pal: tmop::ui::theme::DARK, lang, metric_colors: Default::default(), bloom: 0.0, phase: 0.0, glide: false, time: 0.0, show_self: false, lasting, gpus_separated: false, disks_separated: false };
    run.lang = lang;
    run.page(size, events, |app, ui| draw(app, ui, &fd))
}

/// Puts `what` into a loader of a page, unless it is there already and not old, so the page does not read this computer.
fn load<T: Send + Clone + PartialEq + 'static>(loader: &mut tmop::pro::Loader<T>, what: &Result<T, String>) {
    let there = match what {
        Ok(what) => loader.ok() == Some(what),
        Err(what) => loader.error() == Some(what),
    };
    if !there || loader.stale(Duration::from_secs(1)) {
        let what = what.clone();
        loader.start(move || what);
        while loader.is_loading() {
            loader.poll();
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}

/// What a worker answered, if it has.
type Answer<T> = Option<Result<T, String>>;
/// Dialogs by name, and what opens each.
type Openers = Vec<(String, Box<dyn Fn(&mut Run)>)>;

/// The widths of the window for a page, high enough for all of it, and the smallest window.
const PAGE_SIZES: [(f32, f32); 6] = [(900.0, 600.0), (900.0, 2000.0), (1000.0, 2000.0), (1200.0, 2000.0), (1366.0, 2000.0), (1920.0, 2000.0)];

/// The title of the first column of *Services* and *Drivers* on this system, in both languages.
const FIRST_OF_SERVICES: (&str, &str) = if cfg!(target_os = "linux") { ("UNIT", "UNIT") } else if cfg!(target_os = "macos") { ("LABEL", "LABEL") } else { ("NAME", "NAME") };
const FIRST_OF_DRIVERS: (&str, &str) = if cfg!(target_os = "macos") { ("BUNDLE ID", "BUNDLE-ID") } else { ("NAME", "NAME") };

/// Rule 226: the table with a first column of these titles, English and German, is copied as the same CSV in both languages.
fn same_csv(run: &mut Run, titles: (&str, &str), frame: &mut Page1<'_>) -> String {
    let size = (1920.0, 2000.0);
    let mut copy = |run: &mut Run, lang: Lang, title: &str, item: &str| {
        let mut settled = |run: &mut Run| {
            (0..3).for_each(|_| drop(frame(run, lang, size, Vec::new())));
            frame(run, lang, size, Vec::new())
        };
        let drawn = settled(run);
        // The last one: a tile above the table may have the same title. The column that sorts has an arrow behind it.
        let head = drawn.iter().rev().find(|d| d.text.trim_end_matches([' ', '\u{2193}', '\u{2191}']) == title && d.clip.intersects(d.ink)).unwrap_or_else(|| panic!("no column {title}: {drawn:?}")).ink.center();
        for events in clicking(egui::PointerButton::Secondary, head) {
            frame(run, lang, size, events);
        }
        (0..3).for_each(|_| drop(frame(run, lang, size, Vec::new())));
        let menu = frame(run, lang, size, Vec::new());
        run.copied.clear();
        for events in clicking(egui::PointerButton::Primary, find(&menu, item).ink.center()) {
            frame(run, lang, size, events);
        }
        frame(run, lang, size, Vec::new());
        run.copied.pop().expect("the table was copied")
    };
    let en = copy(run, Lang::En, titles.0, "Copy table as CSV");
    let de = copy(run, Lang::De, titles.1, "Tabelle als CSV kopieren");
    assert_eq!(en, de, "the CSV of {}", run.page);
    assert!(en.lines().count() > 1, "{en}");
    en
}

/// Two weeks of made-up hours, up to Thursday, 31 December 2026, 21:42.
fn two_weeks() -> tmop::history::days::Days {
    use tmop::history::days::{Days, Hour, Local, Minute, Top};
    let today = tmop::history::day_from_civil(2026, 12, 31).unwrap();
    let hour = |day: i64, hour: u8| -> Option<Hour> {
        let back = today - day;
        let game = hour >= 19 && back % 3 != 1;
        if back > 11 || (back == 0 && hour > 21) || hour < 8 || (hour < 15 && day % 7 == 2) || (hour > 21 && back % 2 == 1) {
            return None;
        }
        // No program reads the temperatures on the first days.
        let warm = back < 8;
        let load = if game { 62.0 } else { 6.0 + ((day * 7 + i64::from(hour) * 5) % 31) as f32 };
        let last = if back == 0 && hour == 21 { 42 } else { 60 };
        let wave = |m: u16, by: f32| (f32::from(m) * by + f32::from(hour)).sin();
        let minutes: Vec<Minute> = (0..last).filter(|m| !(23..27).contains(m) || back != 2).map(|at| Minute { at, cpu_pct: Some((load + 14.0 * wave(at, 0.4) + 6.0 * wave(at, 1.7)).clamp(1.0, 99.0)), cpu_c: warm.then(|| 42.0 + load * 0.5 + 4.0 * wave(at, 0.2)), gpu_c: warm.then(|| if game { 72.0 } else { 44.0 } + 3.0 * wave(at, 0.13)) }).collect();
        let top = |of: fn(&Minute) -> Option<f32>| minutes.iter().filter_map(of).reduce(f32::max);
        let all = minutes.len() as u32;
        let used = if game { 21 * GB } else { 11 * GB + u64::from(hour) * GB / 4 };
        Some(Hour {
            cpu_avg_pct: Some(load),
            cpu_max_pct: Some((load + 30.0).min(100.0)),
            cpu_busiest_pct: top(|m| m.cpu_pct),
            mem_max: Some(used),
            mem_total: Some(32 * GB),
            mem_max_pct: Some(used as f32 * 100.0 / (32 * GB) as f32),
            cpu_max_c: top(|m| m.cpu_c),
            gpu_max_c: top(|m| m.gpu_c),
            gpu_avg_pct: warm.then_some(if game { 88.0 } else { 4.0 }),
            held: warm.then_some((if game { 12 } else { 0 }, all)),
            top_cpu: Some(Top { name: if game { "game.made" } else { "browser.made" }.into(), minutes: all - 9 }),
            top_mem: Some(Top { name: if game { "game.made" } else { "editor.made" }.into(), minutes: all }),
            minutes,
        })
    };
    Days { now: Local { day: today, hour: 21, minute: 42 }, days: (today - 13..=today).map(|d| (d, (0..24).map(|h| hour(d, h)).collect())).collect(), skipped: Vec::new(), in_part: false }
}

/// The day history of *History*: the grid, each figure it can show, an hour with and without rows, and what is said instead.
fn the_day_history(run: &mut Run, _: &Path) {
    use tmop::ui::day_history::{HistoryView, Metric};
    let (snap, rows) = (full_snapshot(), programs());
    let full = two_weeks();
    let today = full.now.day;
    let mut none = full.clone();
    none.days.iter_mut().for_each(|(_, hours)| hours.iter_mut().for_each(|h| *h = None));
    let mut partly = full.clone();
    partly.in_part = true;
    let own = |t: &str| t.contains(".made") || t == "made up" || t.split(|c: char| !c.is_alphanumeric()).all(|w| w.chars().all(|c| c.is_ascii_digit()) || matches!(w, "CPU" | "GPU" | "GB" | "min" | "C" | "Ctrl"));
    let (mut wrong, mut all) = (Vec::new(), BTreeSet::new());
    let states = [
        ("newest hour", Ok(full.clone()), Metric::Cpu, None),
        ("an evening", Ok(full.clone()), Metric::Memory, Some((today - 2, 20))),
        ("no temperatures", Ok(partly.clone()), Metric::Temperature, Some((today - 10, 16))),
        ("an hour without rows", Ok(full), Metric::Temperature, Some((today - 1, 3))),
        ("an unread hour", Ok(partly), Metric::Cpu, Some((today - 1, 3))),
        ("nothing yet", Ok(none), Metric::Cpu, None),
        ("failed", Err("made up".to_string()), Metric::Cpu, None),
    ];
    assert_eq!(run.app.pro.day_history.view, HistoryView::Days, "what the page opens with");
    for (name, data, metric, selected) in states {
        let state = &mut run.app.pro.day_history;
        (state.metric, state.selected) = (metric, selected);
        let mut frame = |run: &mut Run, lang: Lang, size: (f32, f32), events: Vec<Event>| {
            load(&mut run.app.pro.day_history.days, &data);
            plain(run, lang, size, events, &snap, &rows, |app, ui, fd| app.history_page(ui, fd))
        };
        let what = format!("day history, {name}");
        let mut look = Look { what: &what, own: &own, table: false, wrong: &mut wrong, all: &mut all };
        look.at_rest(run, &PAGE_SIZES, &mut frame);
        look.with_the_pointer(run, (1366.0, 1000.0), 0, &mut frame);
        if name == "newest hour" {
            // A click on a cell shows its hour; one on the other view of the page shows that.
            let size = (1366.0, 1000.0);
            let drawn = frame(run, Lang::En, size, Vec::new());
            let (at, column) = (find(&drawn, "Yesterday").ink.center(), find(&drawn, "15").ink.center());
            for events in clicking(egui::PointerButton::Primary, pos2(column.x, at.y)) {
                frame(run, Lang::En, size, events);
            }
            assert_eq!(run.app.pro.day_history.selected, Some((today - 1, 15)));
            let drawn = frame(run, Lang::En, size, Vec::new());
            find(&drawn, "15:00 to 16:00");
            // The other view has programs of this computer: neither drawn nor written down.
            run.app.pro.inv.history.apps.clear();
            for events in clicking(egui::PointerButton::Primary, find(&drawn, "Apps").ink.center()) {
                frame(run, Lang::En, size, events);
            }
            assert_eq!(run.app.pro.day_history.view, HistoryView::Apps);
            find(&frame(run, Lang::En, size, Vec::new()), "App history");
            run.app.pro.day_history.view = HistoryView::Days;
        }
    }
    run.app.pro.day_history = Default::default();
    finished(wrong, all, &["Tagesverlauf", "CPU \u{b7} ST\u{c4}RKSTE MINUTE JE STUNDE", "DO, 31. DEZ", "21 bis 22 Uhr", "Gestern", "TMOP lief nicht", "Kein Messwert", "\u{d8} 62% \u{b7} Spitze 92%", "CPU begrenzt", "12 von 56 min"]);
}

fn finished(wrong: Vec<String>, all: BTreeSet<String>, wanted: &[&str]) {
    assert_eq!(wrong, Vec::<String>::new());
    for want in wanted {
        assert!(all.contains(*want), "{want:?} was never drawn: {all:#?}");
    }
}

fn the_connections_page(run: &mut Run) {
    let snap = full_snapshot();
    let rows = programs();
    let mut many = connections();
    // One process with more connections than most have.
    many.extend((0..14u8).map(|i| Conn { proto: Proto::Tcp, local: "192.168.1.2".parse().unwrap(), local_port: 6000 + u16::from(i), remote: Some([93, 184, 216, i + 1].into()), remote_port: 443, state: 5, pid: 900_002 }));
    let own = |t: &str| of_a_process(t) || t.contains("93.184.216.") || matches!(t, "UDP" | "Internet" | "*:*" | "made up" | "System");
    let (mut wrong, mut all) = (Vec::new(), BTreeSet::new());
    for (name, data) in [("many", Ok(many)), ("few", Ok(connections())), ("none", Ok(Vec::new())), ("failed", Err("made up".to_string()))] {
        for view in 0..5 {
            run.app.pro.conns_view = view;
            let mut frame = |run: &mut Run, lang: Lang, size: (f32, f32), events: Vec<Event>| {
                load(&mut run.app.pro.conns, &data);
                run.app.pro.conns_view = view;
                plain(run, lang, size, events, &snap, &rows, |app, ui, fd| app.connections_page(ui, fd))
            };
            let what = format!("connections, {name}, view {view}");
            let mut look = Look { what: &what, own: &own, table: true, wrong: &mut wrong, all: &mut all };
            look.at_rest(run, &PAGE_SIZES, &mut frame);
            if view == 0 {
                look.with_the_pointer(run, (1366.0, 1000.0), usize::from(name == "many"), &mut frame);
            }
            if data.as_ref().is_ok_and(|l| !l.is_empty()) && view == 0 {
                same_csv(run, ("PROCESS", "PROZESS"), &mut frame);
            }
        }
    }
    run.app.pro.conns_view = 0;
    for sort in [5, 6] {
        run.app.pro.conns_table.sort = sort;
        let mut frame = |run: &mut Run, lang: Lang, size: (f32, f32), events: Vec<Event>| {
            load(&mut run.app.pro.conns, &Ok(connections()));
            plain(run, lang, size, events, &snap, &rows, |app, ui, fd| app.connections_page(ui, fd))
        };
        let csv = same_csv(run, ("PROCESS", "PROZESS"), &mut frame);
        assert!(["Established", "Link-local", "Listening"].iter().all(|w| csv.contains(w)), "{csv}");
    }
    run.app.pro.conns_table.sort = 0;
    finished(wrong, all, &["Verbindungen", "HERGESTELLT", "Abh\u{f6}ren", "DURCHSATZ", "Ungew\u{f6}hnlich:", "Prozess untersuchen \u{2192}", "REMOTEADRESSE", "14 VERB.", "Das Lesen ist fehlgeschlagen: made up"]);
}

/// Rule 258 in German: when no new sample comes, the pages say so in the language, and it fits where the English does.
fn old_values(run: &mut Run) {
    use tmop::ui::Device;
    let rows = programs();
    let full = full_snapshot();
    let of_the_summary: Vec<Case> = cases().into_iter().filter(|c| ["calm", "memory"].contains(&c.name)).flat_map(|c| [false, true].map(|explain| Case { explain, ..c.clone() })).collect();
    let own = |t: &str| of_a_process(t) || of_performance(t) || t.contains(".made") || t.contains("made up");
    let (mut wrong, mut all) = (Vec::new(), BTreeSet::new());
    run.app.caps.clocks = true;
    for age in [Age::Old(12), Age::Old(200), Age::Gone(30), Age::Gone(200)] {
        run.age = age;
        for case in &of_the_summary {
            let what = format!("old values, {age:?}, summary, {}, explained {}", case.name, case.explain);
            let mut frame = |run: &mut Run, lang: Lang, size: (f32, f32), events: Vec<Event>| run.summary_frame(lang, size, case, events);
            Look { what: &what, own: &own, table: false, wrong: &mut wrong, all: &mut all }.at_rest(run, &PAGE_SIZES, &mut frame);
        }
        // Not the power plan of this computer.
        load(&mut run.app.pro.power, &Ok(Default::default()));
        for device in Device::ALL {
            run.app.device = device;
            let what = format!("old values, {age:?}, {device:?}");
            let mut frame = |run: &mut Run, lang: Lang, size: (f32, f32), events: Vec<Event>| plain(run, lang, size, events, &full, &rows, |app, ui, fd| app.performance_page(ui, fd));
            Look { what: &what, own: &own, table: false, wrong: &mut wrong, all: &mut all }.at_rest(run, &PAGE_SIZES, &mut frame);
        }
        // Not the power plans of this computer.
        fn power(app: &mut App, ui: &mut egui::Ui, fd: &FrameData<'_>) {
            load(&mut app.pro.power, &Ok(Default::default()));
            app.power_page(ui, fd);
        }
        type Draw = fn(&mut App, &mut egui::Ui, &FrameData<'_>);
        for (name, draw) in [("power", power as Draw), ("processes", App::processes_page as Draw)] {
            let what = format!("old values, {age:?}, {name}");
            let mut frame = |run: &mut Run, lang: Lang, size: (f32, f32), events: Vec<Event>| plain(run, lang, size, events, &full, &rows, draw);
            Look { what: &what, own: &own, table: name == "processes", wrong: &mut wrong, all: &mut all }.at_rest(run, &PAGE_SIZES, &mut frame);
        }
    }
    run.age = Age::Now;
    finished(wrong, all, &["Seit 30 s keine neuen Messwerte.", "Seit 3 Min. keine neuen Messwerte.", "vor 12 s", "vor 3 min"]);
}

/// The compact mode (#441) at its smallest and its usual size, and in between: German fits where the English does, also when the
/// readings are old, a program is picked or a recording runs. The dialogs that end one are looked at in `tests/compact_frame.rs`.
fn the_compact_mode(run: &mut Run) {
    use tmop::metrics::GpuRead;
    use tmop::ui::compact;
    let (full, mut rows) = (full_snapshot(), programs());
    // As many programs as the usual size has rows, each by its own name.
    rows.truncate(2);
    rows.iter_mut().for_each(|r| r.description = None);
    // One of the system, TMOP itself, and one that was started twice.
    let account = if cfg!(windows) { r"NT AUTHORITY\SYSTEM" } else { "root" };
    rows.push(ProcessRow { user: Some(account.into()), ..row(900_011, "host.made", 8.5, GB / 2) });
    rows.push(ProcessRow { path: Some("/up.made".into()), ..row(std::process::id(), "self.made", 8.0, GB / 2) });
    rows.extend([900_012, 900_013, 900_014].map(|pid| ProcessRow { path: Some("/up.made".into()), parent_pid: if pid == 900_013 { 900_012 } else { 0 }, ..row(pid, "twice.made", 7.0, GB / 4) }));
    let mut held = full.clone();
    held.gpu.adapters.truncate(1);
    held.gpu.adapters[0].read = GpuRead::Held;
    let mut asleep = held.clone();
    (asleep.gpu.utilization_pct, asleep.gpu.dedicated_used, asleep.gpu.dedicated_total, asleep.gpu.shared_used) = (None, None, None, None);
    (asleep.gpu.adapters[0].utilization_pct, asleep.gpu.adapters[0].dedicated_used, asleep.gpu.adapters[0].read) = (None, None, GpuRead::Asleep);
    let first = Snapshot::default();
    let own = |t: &str| of_a_process(t) || t == "DISK" || t == "TMOP";
    let (mut wrong, mut all) = (Vec::new(), BTreeSet::new());
    let own_title_bar = run.app.own_title_bar;
    let draw = |app: &mut App, ui: &mut egui::Ui, fd: &FrameData<'_>| app.compact_page(ui, &FrameData { show_self: true, ..*fd });
    for (name, snap, age, picked) in [
        ("full", &full, Age::Now, None),
        ("held", &held, Age::Now, None),
        ("asleep", &asleep, Age::Now, None),
        ("first", &first, Age::Now, None),
        ("old", &full, Age::Old(12), None),
        ("older", &full, Age::Old(200), None),
        ("gone", &full, Age::Gone(30), None),
        ("gone for long", &full, Age::Gone(200), None),
        ("one picked", &full, Age::Now, Some("mail.made")),
        ("a tree picked", &full, Age::Now, Some("twice.made")),
        ("one of the system picked", &full, Age::Now, Some("host.made")),
        ("TMOP picked", &full, Age::Now, Some("self.made")),
    ] {
        run.age = age;
        let what = format!("compact mode, {name}");
        let none = Vec::new();
        let rows = if name == "first" { &none } else { &rows };
        let mut frame = |run: &mut Run, lang: Lang, size: (f32, f32), events: Vec<Event>| compact_frame(run, lang, size, events, snap, rows, draw);
        for title in [false, true] {
            run.app.own_title_bar = title;
            let usual: (f32, f32) = compact::default_size(title).into();
            let click = |run: &mut Run, frame: &mut Page1<'_>| {
                let Some(name) = picked else { return };
                let drawn = (0..3).map(|_| frame(run, Lang::En, usual, Vec::new())).last().unwrap();
                let at = find(&drawn, name).ink.center();
                clicking(egui::PointerButton::Primary, at).into_iter().for_each(|events| drop(frame(run, Lang::En, usual, events)));
                frame(run, Lang::En, usual, vec![Event::PointerGone]);
            };
            click(run, &mut frame);
            let mut look = Look { what: &what, own: &own, table: false, wrong: &mut wrong, all: &mut all };
            look.at_rest(run, &[compact::min_size(title).into(), usual, (360.0, 528.0), (360.0, 330.0), (560.0, 500.0), (900.0, 420.0)], &mut frame);
            if title && !age.is_gone() {
                look.with_the_pointer(run, usual, if name == "first" { 5 } else { 8 }, &mut frame);
            }
            // The same row again: nothing is picked.
            click(run, &mut frame);
        }
    }
    (run.age, run.app.own_title_bar) = (Age::Now, own_title_bar);
    finished(wrong, all, &["RAM", "NETZWERK", "GR\u{d6}SSTE VERBRAUCHER", "Zum Beenden App ausw\u{e4}hlen", "Task beenden", "Volle Ansicht", "Stand: vor 12 s.", "Keine Messwerte", "Seit 30 s keine neuen Messwerte.", "3 Prozesse"]);
}

/// A frame of the compact mode's window: the page has all of it.
fn compact_frame(run: &mut Run, lang: Lang, size: (f32, f32), events: Vec<Event>, taken: &Snapshot, rows: &[ProcessRow], draw: impl FnMut(&mut App, &mut egui::Ui, &FrameData<'_>)) -> Vec<Drawn> {
    run.margin = egui::Margin::ZERO;
    let drawn = plain(run, lang, size, events, taken, rows, draw);
    run.margin = MARGIN;
    drawn
}

fn the_power_page(run: &mut Run) {
    use tmop::metrics::cpu_power::{CpuPower, SOURCE_WINDOWS};
    use tmop::pro::power::{describe, Battery, Note, PolicyRow, PolicyValue, PowerInfo, Setting};
    let mut snap = full_snapshot();
    snap.cpu.power = Some(CpuPower { watts: 40.0, packages: vec![(0, 40.0)], source: SOURCE_WINDOWS });
    let of = |setting, ac, dc| PolicyRow { setting, ac: describe(setting, ac), dc: describe(setting, dc) };
    let scheme = |name: &str, active| (format!("made-up-{name}"), format!("{name}.made"), active);
    let laptop = PowerInfo {
        scheme_name: "Calm.made".into(),
        scheme_guid: "made-up-Calm".into(),
        schemes: vec![scheme("Calm", true), scheme("Fast", false)],
        policy: vec![of(Setting::MinState, 5, 0), of(Setting::MaxState, 100, 80), of(Setting::EnergyPreference, 20, 90), of(Setting::BoostMode, 2, 4), of(Setting::Cooling, 1, 0), of(Setting::SleepAfter, 0, 1800)],
        ac_online: Some(true),
        battery: Some(Battery { percent: Some(82), charging: true, rate_mw: Some(41_200), remaining_mwh: Some(40_000), full_mwh: Some(41_200), design_mwh: Some(47_500), cycles: Some(312), ..Default::default() }),
        note: Note::Windows,
    };
    let row = |setting| PolicyRow { setting, ac: PolicyValue::Figure("made up".into()), dc: PolicyValue::Empty };
    let on_battery = PowerInfo { ac_online: Some(false), battery: Some(Battery { charging: false, rate_mw: Some(-9_200), seconds_left: Some(5400), cycles: Some(1), ..laptop.battery.clone().unwrap() }), schemes: vec![scheme("Calm", true)], note: Note::Daemon, ..laptop.clone() };
    let linux = PowerInfo { policy: [Setting::ScalingDriver, Setting::Governor, Setting::MinFrequency, Setting::MaxFrequency, Setting::EnergyPreference, Setting::Boost].map(row).to_vec(), note: Note::NoProfiles, ..Default::default() };
    let mac = PowerInfo { policy: [Setting::SleepAfter, Setting::DisplaySleepAfter, Setting::DiskSleepAfter, Setting::LowPowerMode, Setting::PowerNap, Setting::WakeForNetwork].map(row).to_vec(), note: Note::Pmset, ac_online: Some(false), battery: Some(Battery { percent: Some(100), ..Default::default() }), ..Default::default() };
    let own = |t: &str| [".made", "made up"].iter().any(|n| t.contains(n)) || matches!(t, "Governor" | "Power Nap");
    let (mut wrong, mut all) = (Vec::new(), BTreeSet::new());
    for (name, data) in [("laptop", Ok(laptop)), ("on battery", Ok(on_battery)), ("Linux", Ok(linux)), ("macOS", Ok(mac)), ("nothing", Ok(PowerInfo { note: Note::PlatformProfile, ..Default::default() })), ("failed", Err("made up".to_string()))] {
        // Not every machine tells its clocks; the page is drawn both ways on each of them.
        run.app.caps.clocks = name != "nothing";
        // Each way a system reports that the CPU is held back, and one that does not.
        snap.cpu.limit = match name {
            "Linux" => Some(CpuLimit::Throttle { core: Some(12_345), package: Some(67_890), rose: Some(true) }),
            "macOS" => None,
            _ => Some(CpuLimit::Performance { pct: 80.0, flags: Some(1) }),
        };
        let mut frame = |run: &mut Run, lang: Lang, size: (f32, f32), events: Vec<Event>| {
            load(&mut run.app.pro.power, &data);
            plain(run, lang, size, events, &snap, &[], |app, ui, fd| app.power_page(ui, fd))
        };
        let what = format!("power, {name}");
        let mut look = Look { what: &what, own: &own, table: false, wrong: &mut wrong, all: &mut all };
        look.at_rest(run, &PAGE_SIZES, &mut frame);
        look.with_the_pointer(run, (1366.0, 1000.0), 1, &mut frame);
    }
    // On this width the cycles give way beside the capacities, in English when there are more of them.
    wrong.retain(|w| !(w.contains("(1000.0") && w.contains("shortened: \"41.2 von 47.5 Wh (neu)")));
    finished(wrong, all, &["Energie & Takt", "Netzbetrieb", "Akkubetrieb", "Nie", "TAKTVERLAUF \u{b7} 3 S", "Mittelwert", "Begrenzt", "begrenzt auf 80% \u{b7} 4.20 GHz", "durch Hitze gedrosselt \u{b7} 4.20 GHz", "41.2 von 47.5 Wh (neu) \u{b7} 312 Zyklen", "AKTIV", "Das Lesen ist fehlgeschlagen: made up"]);
}

fn the_recorder_page(run: &mut Run) {
    use tmop::pro::recorder::{Note, Record, RecordingInfo};
    use tmop::ui::recorder_page::{Playback, PlaybackLoad};
    let snap = full_snapshot();
    // A folder of the test with two made-up files.
    let dir = TempDir::new("language-recordings");
    let home_dir = std::mem::replace(&mut run.app.recorder.dir, dir.path().to_path_buf());
    run.app.pro.rec_dir_text = "made up".into();
    // A file that is gone would not be shown (rule 239).
    ["one.made", "two.made"].iter().for_each(|n| std::fs::write(dir.join(n), "made up").unwrap());
    let files = || ["one", "two"].map(|n| RecordingInfo { path: dir.join(format!("{n}.made")), name: format!("{n}.made"), size: 2048, modified: None }).to_vec();
    let own = |t: &str| [".made", "made up"].iter().any(|n| t.contains(n)) || matches!(t, "Start" | "Explorer" | "FLIGHT RECORDER") || t.starts_with("REC ");
    let time = |s: u32| format!("2026-12-28 10:00:{s:02}");
    let row = |s: u32| Record { time: time(s), cpu: Some(12.0), mem_pct: Some(40.0), disk_pct: Some(3.0), gpu: Some(20.0), top: "mail.made|x".into(), ..Default::default() };
    let events: std::collections::VecDeque<_> = [
        Recorded { time: time(1), kind: EventKind::Started, text: "mail.made (2)".into() },
        Recorded { time: time(2), kind: EventKind::Exited, text: "old.made (77)".into() },
        Recorded::note(time(3), Note::Paused),
        Recorded::note(time(3), Note::RecordingStarted("one.made".into())),
        Recorded::note(time(3), Note::RecordingSaved("one.made".into(), 7)),
    ].into_iter().collect();
    let (mut wrong, mut all) = (Vec::new(), BTreeSet::new());
    for state in ["empty", "full", "saved", "failed", "playing", "loading"] {
        let rec = &mut run.app.recorder;
        rec.ring = if state == "empty" { Default::default() } else { (0..40).map(row).collect() };
        rec.events = if state == "empty" { Default::default() } else { events.clone() };
        rec.last_saved = (state == "saved").then(|| "one.made".into());
        rec.last_error = (state == "failed").then(|| "made up".into());
        run.app.pro.playback = (state == "playing").then(|| Playback::new(dir.join("one.made"), (0..40).map(row).collect()));
        run.app.pro.loading = (state == "loading").then(|| PlaybackLoad::start_with(dir.join("two.made"), || (), |cancel| {
            while !cancel.load(std::sync::atomic::Ordering::Relaxed) {
                std::thread::sleep(Duration::from_millis(5));
            }
            Err("given up".into())
        }));
        let mut frame = |run: &mut Run, lang: Lang, size: (f32, f32), events: Vec<Event>| {
            (run.app.pro.recordings, run.app.pro.recordings_listed) = (if state == "empty" { Vec::new() } else { files() }, true);
            plain(run, lang, size, events, &snap, &[], |app, ui, fd| app.recorder_page(ui, fd))
        };
        let what = format!("recorder, {state}");
        let mut look = Look { what: &what, own: &own, table: false, wrong: &mut wrong, all: &mut all };
        look.at_rest(run, &PAGE_SIZES, &mut frame);
        look.with_the_pointer(run, (1366.0, 1000.0), 0, &mut frame);
    }
    (run.app.pro.playback, run.app.pro.loading) = (None, None);
    (run.app.recorder.last_error, run.app.recorder.last_saved, run.app.recorder.dir) = (None, None, home_dir);
    (run.app.recorder.ring, run.app.recorder.events, run.app.pro.recordings) = Default::default();
    run.app.pro.rec_dir_text.clear();
    run.app.status.clear();
    finished(wrong, all, &["Flight Recorder", "Ordner \u{f6}ffnen", "Hinweis", "AUFZEICHNUNGEN", "wird geladen\u{2026}", "Wiedergabe schlie\u{df}en", "Fehler beim Aufzeichnen: made up", "Gespeichert: one.made"]);
}

/// Rule 227 while TMOP runs: the menu of the icon, a question that is open and the popout speak the new language from the next
/// frame on. The titles of the windows are the name of the program and of the skin.
fn the_language_changes_while_tmop_runs(run: &mut Run) {
    // What is drawn here is written down with its own page.
    run.page.clear();
    run.app.page = Page::Settings;
    let size = (1366.0, 768.0);
    run.app.settings.popout.skin = "com.tmop.led".into();
    run.app.set_popout(true);
    run.app.request(Action::EndTask, programs()[0].clone());
    for (language, menu, question, close) in [("en", ["Open TMOP", "Exit"], "End studio.made?", "Cancel"), ("de", ["TMOP \u{f6}ffnen", "Beenden"], "studio.made beenden?", "Abbrechen"), ("en", ["Open TMOP", "Exit"], "End studio.made?", "Cancel")] {
        run.app.settings.appearance.language = language.into();
        // The app does this in its logic, which has no frame here.
        let ctx = run.ctx.clone();
        run.app.window_logic(&ctx);
        let words = run.app.tray_ui.words();
        assert_eq!([words.open, words.exit], menu, "{language}");
        let drawn = run.settled(size);
        assert!(has(&drawn, question) && has(&drawn, close), "{language}: {:?}", drawn.iter().map(|d| &d.text).collect::<Vec<_>>());
        let processes = if language == "de" { "PROZESSE" } else { "PROCESSES" };
        assert!(drawn.iter().any(|d| d.text.starts_with("TOP ") && d.text.ends_with(processes)), "the popout, {language}: {:?}", drawn.iter().map(|d| &d.text).collect::<Vec<_>>());
    }
    run.app.set_popout(false);
    for pressed in [true, false] {
        run.window(size, vec![Event::Key { key: egui::Key::Escape, physical_key: None, pressed, repeat: false, modifiers: egui::Modifiers::NONE }]);
    }
}

/// Rule 226 for the files TMOP writes while its window is German: the settings, a recording and the log of deletions. What is
/// deleted here is a file that is not there.
fn files_stay_english(run: &mut Run, home: &Path) {
    use tmop::pro::diskdelete::{self, Assessed, Mode, Rules, Target, Verdict};
    use tmop::ui::disk_delete::PendingDelete;
    let size = (1366.0, 768.0);
    run.app.page = Page::Settings;
    run.page.clear();
    let mut files = Vec::new();
    // The app has recorded this PC since it started.
    run.app.recorder = Default::default();
    let alerts = run.app.settings.alerts.clone();
    (run.app.settings.alerts.cpu_enabled, run.app.settings.alerts.cpu_above, run.app.settings.alerts.temperature_enabled) = (true, 77, true);
    for language in ["en", "de"] {
        run.app.settings.appearance.language = language.into();
        run.app.save_settings();
        let settings = std::fs::read_to_string(tmop::settings::default_path()).unwrap();
        // A recording of the same samples.
        let mut rec = std::mem::take(&mut run.app.recorder);
        let dir = TempDir::new("language-files");
        rec.dir = dir.path().to_path_buf();
        run.app.recorder = rec;
        run.app.recorder.on_sample(&full_snapshot(), &programs());
        let saved = run.app.recorder.save_flight().unwrap();
        let recording = std::fs::read_to_string(saved).unwrap();
        run.app.recorder = Default::default();
        // The question about a file, and its button.
        let gone = Target { path: home.join("not-there.made"), size: 1 << 20, is_dir: false, node: None, file: None };
        assert!(gone.path.starts_with(std::env::temp_dir()) && !gone.path.exists() && diskdelete::default_log().starts_with(home));
        let _ = std::fs::remove_file(diskdelete::default_log());
        run.app.pro.del.rules.start(|| Ok(std::sync::Arc::new(Rules::default())));
        while run.app.pro.del.rules.is_loading() {
            run.app.pro.del.rules.poll();
            std::thread::sleep(Duration::from_millis(1));
        }
        let epoch = run.app.pro.disk_epoch();
        run.app.pro.del.pending = Some(PendingDelete { id: 1, targets: vec![gone.clone()], mode: Mode::Permanent, ack: false, has_bin: true, bin_capped: true, assessed: Some(vec![Assessed { target: gone, verdict: Verdict::Allowed }]), epoch, recycle_only: false, look: Default::default() });
        let drawn = run.settled(size);
        run.click(size, find(&drawn, if language == "de" { "Endg\u{fc}ltig l\u{f6}schen" } else { "Delete permanently" }).ink.center());
        let began = std::time::Instant::now();
        while run.app.pro.del.result.is_none() {
            assert!(began.elapsed() < Duration::from_secs(60), "the job did not end");
            run.window(size, Vec::new());
            std::thread::sleep(Duration::from_millis(5));
        }
        run.app.pro.del.result = None;
        let log = std::fs::read_to_string(diskdelete::default_log()).unwrap();
        assert!(log.contains("\tfailed: no longer exists\t"), "{log}");
        files.push([settings.replace("\"de\"", "\"en\""), recording, log].map(|t| as_in_the_file(&t)));
    }
    run.app.settings.alerts = alerts;
    assert!(files[0][0].contains("cpuEnabled\":true"), "the alerts are in the settings: {}", files[0][0]);
    assert_eq!(files[0], files[1], "the settings, a recording and the log of deletions");
}

/// What the English pages say is what the file in the repository says (rule 266), so no English text changes by accident, as when
/// a label takes the text of another one. The texts are those drawn above: each page at rest and with the pointer everywhere, the
/// second in the language with marks, whose words are English. Figures are `#`. Only on Windows, as the pages differ by system.
fn english_is_unchanged(english: &BTreeMap<String, BTreeSet<String>>) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/english_texts.txt");
    assert_eq!(["C:\\\u{2026}made", "C:\u{2026}made", "D\u{2026}made", "ro\u{2026}made"].map(as_in_the_file), ["PATH", "PATH", "PATH", "ro\u{2026}made"]);
    let host = tmop::platform::hostname().filter(|h| !h.is_empty()).map(|h| as_in_the_file(&h)).unwrap_or_else(|| "\0".into());
    let now: BTreeMap<&str, BTreeSet<String>> = english.iter().map(|(page, texts)| (page.as_str(), texts.iter().filter(|t| !t.contains(&host)).cloned().collect())).collect();
    let file = std::fs::read_to_string(&path).unwrap_or_default().replace('\r', "");
    let (mut then, mut page) = (BTreeMap::<&str, BTreeSet<&str>>::new(), "");
    for line in file.lines().filter(|l| !l.is_empty() && !l.starts_with("// ")) {
        match line.strip_prefix("== ") {
            Some(p) => page = p,
            None => drop(then.entry(page).or_default().insert(line)),
        }
    }
    let none = (BTreeSet::new(), BTreeSet::new());
    let pages: BTreeSet<&str> = now.keys().chain(then.keys()).copied().collect();
    let mut changes = String::new();
    for page in pages {
        let (now, then) = (now.get(page).unwrap_or(&none.0), then.get(page).unwrap_or(&none.1));
        // "? " is before what not every PC or every run shows.
        let gone = then.iter().filter(|t| !t.starts_with("? ") && !now.contains(**t)).map(|t| format!("- {t}\n"));
        let new = now.iter().filter(|t| !then.contains(t.as_str()) && !then.contains(format!("? {t}").as_str())).map(|t| format!("+ {t}\n"));
        let lines: String = gone.chain(new).collect();
        if !lines.is_empty() {
            changes += &format!("== {page}\n{lines}");
        }
    }
    if std::env::var_os("TMOP_WRITE_ENGLISH").is_some() {
        let mut out = String::from("// The English texts TMOP shows on Windows, page by page, as tests/language_frame.rs draws them (TESTING.md, rule 266).\n// TMOP_WRITE_ENGLISH=1 cargo test --test language_frame writes this file. # is a figure; \"? \" is before what not every PC or run shows.\n");
        for (page, texts) in &now {
            let maybe = then.get(page).unwrap_or(&none.1).iter().filter(|t| t.starts_with("? ")).copied();
            let known: BTreeSet<&str> = maybe.clone().map(|t| &t[2..]).collect();
            out += &format!("\n== {page}\n");
            texts.iter().map(String::as_str).filter(|t| !known.contains(t)).chain(maybe).for_each(|t| out += &format!("{t}\n"));
        }
        std::fs::write(path, out).unwrap();
        return;
    }
    assert!(changes.is_empty(), "the English of these pages changed (- before, + now). If that is meant, TMOP_WRITE_ENGLISH=1 writes tests/english_texts.txt, which goes into the same commit:\n{changes}");
}

/// A text as [`english_is_unchanged`] writes it down: without marks, on one line, a figure as `#`, a weekday as `Day`, a month as `Mon`, a path as
/// `PATH`, so nothing of the PC it was written on is in it.
fn as_in_the_file(text: &str) -> String {
    // How a path is cut in its middle depends on its length and its drive: "C:\u{2026}made", "D\u{2026}made".
    let mut whole = text.trim().replace(":\u{2026}", ":\\\u{2026}");
    if whole.strip_suffix("\u{2026}made").is_some_and(|drive| drive.len() == 1 && drive.as_bytes()[0].is_ascii_uppercase()) {
        whole.insert_str(1, ":\\");
    }
    while let Some(at) = whole.find(":\\").and_then(|i| i.checked_sub(1)).filter(|&i| whole.as_bytes()[i].is_ascii_alphabetic()) {
        let end = [" \u{b7} ", "\n", "; ", " (", "\u{bb}"].iter().filter_map(|stop| whole[at..].find(stop)).min().map_or(whole.len(), |n| at + n);
        whole.replace_range(at..end, "PATH");
    }
    let mut out = String::new();
    for c in whole.chars() {
        match c {
            '\u{ab}' | '\u{bb}' => {}
            '\n' => out.push_str("\\n"),
            c if c.is_ascii_digit() => {
                // "1.5", "12:30" and "1,000" are one figure.
                let after = out.strip_suffix(['.', ':', ',']).filter(|o| o.ends_with('#')).map(str::len);
                if let Some(len) = after {
                    out.truncate(len);
                } else if !out.ends_with('#') {
                    out.push('#');
                }
            }
            c => out.push(c),
        }
    }
    const DAYS: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
    let out = DAYS.iter().fold(out, |t, d| t.replace(&format!("{d} #"), "Day #"));
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    MONTHS.iter().fold(out, |t, m| t.replace(&format!("{m} #"), "Mon #").replace(&format!("# {m}"), "# Mon"))
}

/// Nothing the test did would have opened a window, a web page or a dialog, but for the recordings it asked for above.
fn nothing_opened(_: &mut Run) {
    assert_eq!(outside::take(), []);
}

fn the_findings_page(run: &mut Run) {
    use tmop::ui::findings_page::AVAILABLE;
    use tmop::findings::{cpulimit, devices, drives, eventlog, Observation, Read, Rule, Severity, SourceId, SourceReport, SourceState};
    static ONCE: Rule = Rule { id: "F-one.made", testing_rule: 57, severity: Severity::Critical, at_next_start: true, is_state: false, describe: |s, _| format!("{s} finding.made") };
    static NOW: Rule = Rule { id: "F-two.made", testing_rule: 57, severity: Severity::Info, at_next_start: false, is_state: true, describe: |s, _| format!("{s} state.made") };
    static OFTEN: Rule = Rule { id: "F-three.made", testing_rule: 57, severity: Severity::Error, at_next_start: false, is_state: false, describe: |s, _| format!("{s} often.made") };
    let snap = full_snapshot();
    let now = tmop::findings::now_secs();
    let seen = |rule: &'static Rule, subject: &str, back: i64, severity| Observation { rule, subject: subject.into(), time: now - back, data: vec![("id.made".into(), "7".into())], detail: None, severity, forgeable: back == 60 };
    let log = SourceId { id: "log", name: "Log.made" };
    let whole = |source, examined| SourceReport { examined, ..SourceReport::without(source, SourceState::Readable, 7) };
    let found = vec![
        SourceReport { observations: vec![seen(&ONCE, "a.made", 60, None), seen(&ONCE, "b.made", 60, None), seen(&ONCE, "b.made", 90_000, None), seen(&NOW, "c.made", 0, None), seen(&OFTEN, "d.made", 50, None), seen(&OFTEN, "d.made", 40, Some(Severity::Warning))], skipped: 3, capped: true, unjudged: 5, ..whole(log, 900) },
        SourceReport { skipped: 1, ..whole(devices::SOURCE, 120) },
        whole(drives::SOURCE, 1),
        SourceReport::without(SourceId { id: "x", name: "Other.made" }, SourceState::NotReadable("made up".into()), 7),
        SourceReport::without(SourceId { id: "y", name: "Third.made" }, SourceState::NotAvailable, 7),
    ];
    let quiet = vec![whole(log, 1)];
    let in_part = vec![SourceReport { unjudged: 1, capped: true, ..whole(log, 40) }, SourceReport::without(devices::SOURCE, SourceState::NotReadable(String::new()), 7)];
    let unread = vec![SourceReport::without(log, SourceState::NotReadable("made up".into()), 7)];
    // What the real sources say, with what they measured and why they were not read.
    let said = |rule: &'static Rule, subject: &str, detail: &str| Observation { detail: (!detail.is_empty()).then(|| format!(": {detail}")), ..seen(rule, subject, 50, None) };
    let of_the_rules = vec![
        SourceReport { observations: vec![said(&eventlog::UNEXPECTED_RESTART, "blue screen (stop code 0x0000009f)", ""), said(&eventlog::DISK_BAD_BLOCK, "Disk 3", ""), said(&eventlog::SERVICE_CRASH, "service.made", ""), said(&eventlog::SERVICE_CRASH, "service.made", "")], stopped: Some("no answer from the Event Log service, after 900 records had been read".into()), ..whole(eventlog::Channel::System.source(), 900) },
        SourceReport { observations: vec![said(&eventlog::APP_CRASH, "app.made", "")], ..whole(eventlog::Channel::Application.source(), 7) },
        SourceReport::without(devices::SOURCE, SourceState::NotReadable("access denied".into()), 7),
        SourceReport { observations: vec![said(&cpulimit::HELD_BY_PLAN, cpulimit::ON_BATTERY, "the power plan allows at most 50 % and the clock stayed there, at 49 % on average for 75 seconds")], scope: Some("watched 3 h 10 min, busy 12 min".into()), ..whole(cpulimit::SOURCE, 0) },
        SourceReport { observations: vec![said(&drives::WORN, "Disk 0 (\u{201c}drive.made\u{201d})", "92 % used by the maker's estimate")], stopped: Some("Disks 1, 2: TMOP does not read the health of SATA drives yet".into()), by_design: true, ..whole(drives::SOURCE, 1) },
    ];
    // Names, the ids of the rules, and what has no letter: the time inside a text with a month of its own.
    let own = |t: &str| t.split('\u{b7}').all(|part| [".made", "made up"].iter().any(|n| part.contains(n)) || part.trim().starts_with("F-") || part.trim() == "Info" || !part.contains(char::is_alphabetic));
    let (mut wrong, mut all) = (Vec::new(), BTreeSet::new());
    for (name, reports) in [("found", found), ("of the rules", of_the_rules), ("quiet", quiet), ("in part", in_part), ("unread", unread)] {
        let read = Ok(Read::of(reports, now));
        run.app.pro.findings = Default::default();
        let mut frame = |run: &mut Run, lang: Lang, size: (f32, f32), events: Vec<Event>| {
            if run.app.pro.findings.get().is_none() {
                let read = read.clone();
                run.app.pro.findings.start(move || read);
                while !run.app.pro.findings.poll() {
                    std::thread::yield_now();
                }
            }
            plain(run, lang, size, events, &snap, &[], |app, ui, fd| app.findings_page(ui, fd))
        };
        let what = format!("findings, {name}");
        let mut look = Look { what: &what, own: &own, table: false, wrong: &mut wrong, all: &mut all };
        look.at_rest(run, &PAGE_SIZES, &mut frame);
        look.with_the_pointer(run, (1366.0, 1000.0), usize::from(name == "found" && AVAILABLE), &mut frame);
    }
    run.app.pro.findings = Default::default();
    // On a narrow window three long lines give way; the tooltip has each as a whole.
    wrong.retain(|w| !(["(900.0", "(1000.0"].iter().any(|n| w.contains(n)) && ["Einmal aufgetreten \u{b7} aufgezeichnet beim n\u{e4}chsten Start", "Laufwerkszustand: 1 Laufwerk gelesen", "Windows-Ereignisprotokoll (System): 900 Eintr\u{e4}ge gelesen \u{b7} teilweise gelesen: keine Antwort"].iter().any(|l| w.contains(&format!("shortened: \"{l}")))));
    // A system without a source says so, whatever was read.
    let here: &[&str] = if AVAILABLE { &["Befunde", "Kritisch", "Fehler", "Ger\u{e4}te (Ger\u{e4}te-Manager): 120 Ger\u{e4}te gelesen, 1 nicht lesbar \u{b7} teilweise gelesen", "Other.made: nicht lesbar: made up", "Im Anwendungsprotokoll steht einmal ein Absturz von \u{201e}app.made\u{201c}", "Ger\u{e4}te (Ger\u{e4}te-Manager): nicht lesbar: Zugriff verweigert"] } else { &["Befunde", "Aufgezeichnete Probleme sind auf diesem System noch nicht verf\u{fc}gbar."] };
    finished(wrong, all, here);
}

fn the_apps_page(run: &mut Run) {
    use tmop::pro::apps::App as Installed;
    let snap = full_snapshot();
    let app = |i: u64, scope| Installed { name: format!("app{i}.made"), publisher: "maker.made".into(), version: format!("{i}.0"), install_date: "2026-12-01".into(), size: (i != 1).then_some(i * GB), location: r"C:\made\folder.made".into(), scope, key: format!("key{i}.made") };
    let here = vec![app(1, "Machine (64-bit)"), app(2, "Machine (32-bit)"), app(3, "User")];
    let linux = vec![app(1, "dpkg"), app(2, "Flatpak (user)"), app(3, "Desktop entry"), app(4, "Application"), app(5, "Snap")];
    let own = |t: &str| t.contains(".made") || t.split(|c: char| !c.is_alphanumeric()).all(|w| w.chars().all(|c| c.is_ascii_digit()) || matches!(w, "Apps" | "APPS" | "Name" | "NAME" | "Version" | "VERSION" | "GB" | "dpkg" | "Snap" | "Flatpak" | "user"));
    let (mut wrong, mut all) = (Vec::new(), BTreeSet::new());
    for (name, data) in [("three", Ok(here)), ("of other systems", Ok(linux)), ("none", Ok(Vec::new())), ("failed", Err("made up".to_string()))] {
        let mut frame = |run: &mut Run, lang: Lang, size: (f32, f32), events: Vec<Event>| {
            load(&mut run.app.pro.apps, &data);
            run.app.pro.apps_sized = true;
            plain(run, lang, size, events, &snap, &[], |app, ui, fd| app.apps_page(ui, fd))
        };
        let what = format!("apps, {name}");
        let mut look = Look { what: &what, own: &own, table: true, wrong: &mut wrong, all: &mut all };
        look.at_rest(run, &PAGE_SIZES, &mut frame);
        look.with_the_pointer(run, (1366.0, 1000.0), 0, &mut frame);
        if data.as_ref().is_ok_and(|l| !l.is_empty()) {
            same_csv(run, ("NAME", "NAME"), &mut frame);
        }
    }
    finished(wrong, all, &["Installierte Apps", "PC (64 Bit)", "HERAUSGEBER", "Keine installierten Apps gefunden", "Das Lesen ist fehlgeschlagen: made up"]);
}

fn the_benchmarks_page(run: &mut Run) {
    use tmop::pro::bench::{Message, Progress};
    let snap = full_snapshot();
    run.app.bench.ensure_loaded();
    run.app.bench_ui.folder = "folder.made".into();
    let result = |test, value, buffered| BenchResult { test, value, when: "2026-12-28 10:00:00".into(), detail: "detail.made".into(), buffered };
    let history: Vec<BenchResult> = Test::ALL.iter().flat_map(|t| [result(*t, 100.0, false), result(*t, 110.0, *t == Test::DiskRead)]).collect();
    let at = |test, message| Progress { running: Some(test), queue: Test::ALL.iter().skip_while(|t| **t != test).skip(1).copied().collect(), fraction: 0.4, live: vec![90.0, 100.0, 95.0], message, cancelled: false };
    let over = |message| Progress { message, ..Default::default() };
    let own = |t: &str| t.contains(".made") || t.contains("made up") || t.split(|c: char| !c.is_alphabetic()).all(|w| matches!(w, "" | "THREAD" | "Benchmarks" | "BENCHMARKS" | "CPU" | "cpu" | "RAM" | "Test" | "TEST" | "Details" | "DETAILS" | "MB" | "GB" | "s" | "ns" | "IOPS" | "Mops" | "M" | "ops" | "K" | "C"));
    let states = [("empty", None), ("history", None), ("first", Some(at(Test::CpuSingle, Message::Starting))), ("memory", Some(at(Test::MemLatency, Message::Test))), ("last", Some(at(Test::DiskRandom, Message::Test))), ("failed", Some(over(Message::Failed(Some(Test::DiskWrite), "made up".into())))), ("no file", Some(over(Message::Failed(None, "made up".into())))), ("cancelled", Some(over(Message::Cancelled))), ("old", Some(at(Test::MemLatency, Message::Test))), ("finished", Some(over(Message::Finished)))];
    let (mut wrong, mut all) = (Vec::new(), BTreeSet::new());
    for (name, progress) in states {
        run.app.bench.history = if name == "empty" { Vec::new() } else { history.clone() };
        run.app.bench.show(progress);
        run.age = if name == "old" { Age::Old(12) } else { Age::Now };
        let mut frame = |run: &mut Run, lang: Lang, size: (f32, f32), events: Vec<Event>| plain(run, lang, size, events, &snap, &[], |app, ui, fd| app.benchmarks_page(ui, fd));
        let what = format!("benchmarks, {name}");
        let mut look = Look { what: &what, own: &own, table: true, wrong: &mut wrong, all: &mut all };
        look.at_rest(run, &PAGE_SIZES, &mut frame);
        look.with_the_pointer(run, (1366.0, 1000.0), 0, &mut frame);
    }
    // Rule 267: the tests sort by their English names, so the rows have one order.
    run.app.bench.show(None);
    for desc in [false, true] {
        run.app.bench_ui.table = tmop::ui::table::TableState::sorted_by(1, desc);
        same_csv(run, ("TEST", "TEST"), &mut |run, lang, size, events| plain(run, lang, size, events, &snap, &[], |app, ui, fd| app.benchmarks_page(ui, fd)));
    }
    run.app.bench_ui.table = Default::default();
    run.app.bench.history = Vec::new();
    finished(wrong, all, &["Benchmarks", "Alle starten", "CPU-Temp. \u{b7} vor 12 s", "CPU, ein Thread", "gepuffert", "Abgebrochen", "Der Test ist fehlgeschlagen: made up"]);
}

/// The *Games* view of the History page, and its card on the Summary.
fn the_games(run: &mut Run) {
    use tmop::games::sessions::{Minute, Session};
    use tmop::history::GameRow;
    use tmop::ui::day_history::HistoryView;
    let mut snap = full_snapshot();
    snap.uptime = Some(Duration::from_secs(90_000));
    // Noon on a day long gone, so that no text depends on today: an evening with everything, one of a PC that tells
    // little under a long name, and one the CPU was never held back in.
    let start = 1_798_632_000;
    let session = |back: i64, minutes: i64, exe: &str, title: &str, kind: u8| {
        let start = start - back * 86_400;
        let v = |i: i64, low: f32, span: f32| Some(low + span * ((i * 7 % 10) as f32 / 10.0));
        let minute = |i: i64| Minute {
            start: start + i * 60,
            samples: 60,
            game: Some(GameRow { exe: exe.into(), title: title.into() }),
            cpu_avg: v(i, 30.0, 40.0),
            cpu_max: v(i, 60.0, 39.0),
            gpu_avg: v(i, 80.0, 15.0).filter(|_| kind != 1),
            gpu_max: v(i, 90.0, 10.0).filter(|_| kind != 1),
            cpu_temp: v(i, 60.0, 31.0).filter(|_| kind != 1),
            gpu_temp: v(i, 62.0, 12.0).filter(|_| kind != 1),
            mem_max: Some(21 * GB),
            mem_total: (kind != 1).then_some(32 * GB),
            held: (kind != 1).then_some(kind == 0 && matches!(i, 40..=52 | 90..=97)),
        };
        Session { game: GameRow { exe: exe.into(), title: title.into() }, start, end: start + minutes * 60, minutes: (0..minutes).map(minute).collect() }
    };
    let played = vec![session(0, 147, "star.made", "Starlight Drifters.made", 0), session(1, 12, "a very long name of a program.made", "", 1), session(3, 61, "kart.made", "Kart.made", 2)];
    let own = |t: &str| t.contains(".made") || t.contains("made up") || t.split(|c: char| !c.is_alphabetic()).all(|w| matches!(w, "" | "CPU" | "GPU" | "GB" | "C" | "Apps" | "Min" | "von"));
    let (mut wrong, mut all) = (Vec::new(), BTreeSet::new());
    run.app.settings.games.enabled = true;
    run.app.pro.day_history.view = HistoryView::Games;
    // The page asks once for what is in the (empty) history; from then on it shows what is put there.
    run.page = "games".into();
    plain(run, Lang::En, PAGE_SIZES[1], Vec::new(), &snap, &[], |app, ui, fd| app.history_page(ui, fd));
    while !run.app.games.sessions.poll() {
        std::thread::sleep(Duration::from_millis(5));
    }
    for (name, data) in [("played", Ok(played.clone())), ("little", Ok(vec![played[1].clone()])), ("never held back", Ok(vec![played[2].clone()])), ("none", Ok(Vec::new())), ("no history", Ok(Vec::new())), ("failed", Err("made up".to_string()))] {
        run.app.settings.history.enabled = name != "no history";
        run.app.settings.games.not_games = if name == "played" { vec!["paint.made".into(), "film.made".into()] } else { Vec::new() };
        let mut frame = |run: &mut Run, lang: Lang, size: (f32, f32), events: Vec<Event>| {
            load(&mut run.app.games.sessions, &data);
            // A click of the pointer that goes everywhere leaves the page as it was.
            run.app.pro.day_history.view = HistoryView::Games;
            plain(run, lang, size, events, &snap, &[], |app, ui, fd| app.history_page(ui, fd))
        };
        let what = format!("games, {name}");
        let mut look = Look { what: &what, own: &own, table: false, wrong: &mut wrong, all: &mut all };
        look.at_rest(run, &PAGE_SIZES, &mut frame);
        look.with_the_pointer(run, (1366.0, 1000.0), 0, &mut frame);
    }
    run.app.settings.history.enabled = true;
    run.app.settings.games.not_games.clear();
    load(&mut run.app.games.sessions, &Ok(played));
    let calm = cases().into_iter().find(|c| c.name == "calm").unwrap();
    run.page = "summary with a game".into();
    for size in SIZES {
        let en = run.summary(Lang::En, size, &calm);
        let de = run.summary(Lang::De, size, &calm);
        let what = format!("summary with a game at {size:?}");
        wrong.extend(left_english(&de, &en).into_iter().filter(|t| !own(t)).map(|t| format!("{what}: still English: {t:?}")));
        wrong.extend(under_an_icon(&de, &run.icons).into_iter().map(|t| format!("{what}: {t}")));
        wrong.extend(unmarked(&run.summary(Lang::Marked, size, &calm)).into_iter().filter(|t| !own(&outside(t))).map(|t| format!("{what}: not from the table: {t:?}")));
        wrong.extend(collisions(&en, size).into_iter().map(|t| format!("{what}, English: {t}")));
        wrong.extend(collisions(&de, size).into_iter().map(|t| format!("{what}: {t}")));
        all.extend(de.into_iter().map(|d| d.text));
    }
    // Off, as it is at first: no card, and the History page has no other view.
    run.app.settings.games = Default::default();
    let off = run.summary(Lang::De, SIZES[5], &calm);
    assert!(!off.iter().any(|d| d.text.contains("Starlight")), "the card is there while the module is off");
    // The day history needs no file of this test: it says that it reads.
    run.page = "games, off".into();
    let page = plain(run, Lang::De, PAGE_SIZES[4], Vec::new(), &snap, &[], |app, ui, fd| app.history_page(ui, fd));
    assert!(!page.iter().any(|d| d.text == "Spiele" || d.text.contains("Starlight")), "the view is there while the module is off");
    run.app.pro.day_history = Default::default();
    finished(wrong, all, &["Spiele", "GESPIELT", "Kein Spiel", "Kein Spiel?", "Starlight Drifters.made", "Zuletzt gespielt: Starlight Drifters.made", "CPU begrenzt: 2 Mal, zusammen 21 Min.", "CPU nicht begrenzt", "2 Programme ausgenommen", "Ausblenden", "Im Tagesverlauf ansehen", "Tagesverlauf"]);
}

/// System Info, App history, Startup apps, Users and Services, with what this system says and what the others do.
fn the_inventory_pages(run: &mut Run) {
    use tmop::pro::drivers::control::{self, Action, Control, Done};
    use tmop::pro::drivers::Service;
    use tmop::pro::inventory::{keys, toggle::Switch, StartupApp};
    use tmop::ui::inventory_pages::{HistoryEntry, ServiceConfirm};
    use tmop::ui::inventory_words::{ServiceNote, StartupNote};
    let mut snap = full_snapshot();
    snap.uptime = Some(Duration::from_secs(90_000));
    let mut rows = programs();
    (rows[0].session_id, rows[1].session_id) = (1, 1);
    rows[5].user = Some(r"other.made\service.made".into());
    // Before the list is read the page names this computer.
    let host = tmop::platform::hostname().unwrap_or_default();
    let own = |t: &str| {
        let t = t.strip_prefix(&host).unwrap_or(t);
        // The last column gives way in a narrow table: "Services \u{b7} no window" is cut there too.
        t.contains(".made") || t.contains("made up") || t.ends_with("kein Fenster") || t.ends_with("Konsole") || t.split(|c: char| !c.is_alphanumeric()).all(|w| {
            w.chars().all(|c| c.is_ascii_digit() || c == 's') || matches!(w, "CPU" | "RAM" | "GB" | "MB" | "KB" | "B" | "h" | "PID" | "UEFI" | "Ctrl" | "WINDOWS" | "LINUX" | "MACOS" | "Firmware" | "Boot" | "Name" | "NAME" | "Status" | "STATUS" | "STARTS" | "Starts" | "Start" | "systemd" | "SYSTEMD" | "launchd" | "Autostart" | "AUTOSTART" | "XDG" | "BIOS")
                // The title of the last column, which a narrow table scrolls to.
                || w == "PROGRAMM"
                // Words German has too, and the types of systemd.
                || matches!(w, "Edition" | "Version" | "Kernel" | "KERNEL" | "Hardware" | "HARDWARE" | "Desktop" | "Build" | "build" | "System" | "UNIT" | "Unit" | "TYPE" | "One" | "shot" | "D" | "Bus" | "Daemon" | "Agent" | "Job" | "x64" | "SERVICES" | "Alias")
        })
    };
    // What the system says is no page: a sentence is before it.
    let page = |t: &str| t != "made up" && own(t);
    let (mut wrong, mut all) = (Vec::new(), BTreeSet::new());
    let info = |rows: &[(&'static str, &[(&str, &str)])]| rows.iter().map(|(t, r)| (*t, r.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect::<Vec<_>>())).collect::<Vec<_>>();
    let windows = info(&[
        (keys::OS, &[("Edition", "os.made"), ("Version", "25"), ("OS build", "26100.1"), ("Architecture", "x64"), ("Installed on", "2026-12-01"), ("Registered owner", "user.made"), ("Up time", "1:00"), ("Firmware", "Unknown"), ("Secure Boot", "On")]),
        (keys::DEVICE, &[("Computer name", "pc.made"), ("Domain / workgroup", "group.made"), ("User", "user.made"), ("Time zone", "zone.made"), ("System root", r"C:\up.made")]),
        ("Hardware", &[("Manufacturer", "maker.made"), ("Model", "model.made"), ("Motherboard", "board.made"), ("BIOS", "bios.made"), ("BIOS date", "2026-12-01")]),
        (keys::CPU_MEM, &[("Processor", "cpu.made"), ("Identifier", "id.made"), ("Rated speed", "4.00 GHz.made"), ("Physical cores", "8"), ("Logical processors", "16"), ("Installed memory", "32 GB"), ("Memory speed", "6000.made")]),
        (keys::GPUS, &[("gpu.made", "8.0 GB, driver 32.0")]),
    ]);
    let others = info(&[
        (keys::OS, &[("Edition", "os.made"), ("Kernel", "6.8"), ("Firmware version", "1.0"), ("Secure Boot", "Unsupported")]),
        (keys::DEVICE, &[("Computer name", "pc.made"), ("Desktop", "desk.made")]),
        (keys::CPU_MEM, &[("Maximum speed", "5.0.made")]),
        (keys::GPUS, &[("gpu.made", "driver 6.8"), ("chip.made", "10 GPU cores")]),
    ]);
    for (name, data) in [("Windows", Ok(windows)), ("others", Ok(others)), ("failed", Err("made up".to_string()))] {
        let mut frame = |run: &mut Run, lang: Lang, size: (f32, f32), events: Vec<Event>| {
            load(&mut run.app.pro.inv.sysinfo, &data);
            run.app.pro.inv.sysinfo_read_at = Some((10, 11, 12));
            plain(run, lang, size, events, &snap, &rows, |app, ui, fd| app.system_info_page(ui, fd))
        };
        let what = format!("system info, {name}");
        let mut look = Look { what: &what, own: &page, table: false, wrong: &mut wrong, all: &mut all };
        look.at_rest(run, &PAGE_SIZES, &mut frame);
        look.with_the_pointer(run, (1366.0, 1000.0), 0, &mut frame);
    }
    for name in ["full", "empty"] {
        run.app.pro.inv.history.apps.clear();
        if name == "full" {
            for i in 0..8u32 {
                let of = |v: f64| tmop::metrics::reading::Total::of(Some(v));
                let entry = HistoryEntry { name: format!("app{i}.made"), path: r"C:\made\up.made".into(), cpu_time: of(3e9 / f64::from(i + 1)), io_bytes: of(1e9), peak_memory: of(1e9), launches: 2, running: 1, last_seen: None };
                run.app.pro.inv.history.apps.insert(entry.name.clone(), entry);
            }
        }
        let mut frame = |run: &mut Run, lang: Lang, size: (f32, f32), events: Vec<Event>| plain(run, lang, size, events, &snap, &rows, |app, ui, fd| app.app_history_page(ui, fd));
        let what = format!("app history, {name}");
        let mut look = Look { what: &what, own: &own, table: true, wrong: &mut wrong, all: &mut all };
        look.at_rest(run, &PAGE_SIZES, &mut frame);
        look.with_the_pointer(run, (1366.0, 1000.0), 0, &mut frame);
        if name == "full" {
            same_csv(run, ("NAME", "NAME"), &mut frame);
        }
    }
    run.app.pro.inv.history.apps.clear();

    let entry = |i: usize, location: &str, enabled, switch| StartupApp { name: format!("entry{i}.made"), command: "up.made --quiet".into(), location: location.into(), enabled, publisher: "maker.made".into(), switch };
    let here: Vec<StartupApp> = ["Registry: current user", "Registry: all users", "Registry: all users (32-bit)", "Startup folder: current user", "Startup folder: all users"].iter().enumerate().map(|(i, l)| entry(i, l, i % 2 == 0, Switch::None)).collect();
    let others: Vec<StartupApp> = ["Autostart: current user", "Autostart: all users", "systemd: current user", "Launch agent: current user", "Launch agent: all users", "Launch daemon: system"].iter().enumerate().map(|(i, l)| entry(i, l, false, if i == 1 { Switch::Desktop { path: "/up.made".into(), user: false } } else { Switch::None })).collect();
    let is = |enabled| StartupNote::Switched { name: "entry0.made".into(), enabled };
    let still = |enabled| StartupNote::Unchanged { name: "entry0.made".into(), enabled };
    let gone = StartupNote::Gone { name: "entry0.made".into() };
    for (name, data, selected, note) in [("here", Ok(here.clone()), None, Some(is(true))), ("selected", Ok(here), Some(0), Some(still(true))), ("others", Ok(others), Some(1), Some(is(false))), ("none", Ok(Vec::new()), None, Some(gone)), ("failed", Err("made up".to_string()), None, Some(still(false)))] {
        run.app.pro.inv.startup_note = note;
        run.app.pro.inv.startup_table.selected = selected.and_then(|i: usize| data.as_ref().ok().map(|l| format!("{}|{}", l[i].location, l[i].name)));
        let mut frame = |run: &mut Run, lang: Lang, size: (f32, f32), events: Vec<Event>| {
            load(&mut run.app.pro.inv.startup, &data);
            plain(run, lang, size, events, &snap, &rows, |app, ui, fd| app.startup_page(ui, fd))
        };
        let what = format!("startup apps, {name}");
        let mut look = Look { what: &what, own: &page, table: true, wrong: &mut wrong, all: &mut all };
        look.at_rest(run, &PAGE_SIZES, &mut frame);
        look.with_the_pointer(run, (1366.0, 1000.0), 0, &mut frame);
        if data.as_ref().is_ok_and(|l| !l.is_empty()) {
            same_csv(run, ("NAME", "NAME"), &mut frame);
        }
    }
    (run.app.pro.inv.startup_note, run.app.pro.inv.startup_table.selected) = (None, None);

    let caps = run.app.caps.proc.session;
    for (name, rows, sessions) in [("sessions", &rows[..], true), ("accounts", &rows[..], false), ("none", &[][..], true)] {
        run.app.caps.proc.session = sessions;
        let mut frame = |run: &mut Run, lang: Lang, size: (f32, f32), events: Vec<Event>| plain(run, lang, size, events, &snap, rows, |app, ui, fd| app.users_page(ui, fd));
        let what = format!("users, {name}");
        let mut look = Look { what: &what, own: &own, table: true, wrong: &mut wrong, all: &mut all };
        look.at_rest(run, &PAGE_SIZES, &mut frame);
        look.with_the_pointer(run, (1366.0, 1000.0), 0, &mut frame);
        if name != "none" {
            same_csv(run, ("USER", "BENUTZER"), &mut frame);
        }
    }
    run.app.caps.proc.session = caps;

    let service = |i: usize, state: &'static str, start: &str, kind: &str, control| Service { name: format!("svc{i}.made"), display: format!("Service{i}.made"), state, running: state == "Running", start: start.into(), kind: kind.into(), pid: if state == "Running" { 900_001 } else { 0 }, path: r"C:\made\up.made".into(), control, ..Default::default() };
    let scm = |accepted| Control::Scm { accepted };
    let here = vec![
        service(0, "Running", "Automatic", "Own process", scm(control::ACCEPT_STOP)),
        service(1, "Running", "Automatic", "Shared process", scm(0)),
        service(2, "Stopped", "Manual", "Own process", scm(0)),
        service(3, "Stopped", "Disabled", "Other", scm(0)),
        service(4, "Stopping", "Automatic", "Own process", scm(0)),
    ];
    let unit = |user| Control::Systemd { unit: "up.made".into(), user, can_start: true, can_stop: true };
    let units = vec![
        Service { description: "Unit file: /up.made. Documentation: man.made.".into(), ..service(0, "Exited", "Enabled", "One-shot", unit(false)) },
        service(1, "Failed", "Static", "D-Bus", unit(true)),
        service(2, "Reloading", "Masked", "One-shot", unit(false)),
        service(3, "Not loaded", "On demand", "Daemon", Control::Fixed("No job file: TMOP does not know which launchd domain it is in")),
        service(4, "Loaded", "At load", "Agent", Control::Launchd { label: "up.made".into(), daemon: false, keep_alive: true }),
        service(5, "Maintenance", "Transient", "Job", Control::None),
        service(6, "Continuing", "Manual", "Alias", scm(0)),
        service(7, "Unknown", "Manual", "Own process", scm(0)),
    ];
    let note = |list: &[Service], note: Option<&str>| Some(ServiceNote::of(list[0].clone(), Action::Stop, Done { note: note.map(String::from) }, list));
    let states = [
        ("here", Ok(here.clone()), None, note(&here, None), None, None),
        ("running", Ok(here.clone()), Some(0), note(&here, Some("made up")), None, None),
        ("stopped", Ok(here.clone()), Some(3), None, Some((here[0].clone(), Action::Restart)), Some(900_001)),
        ("units", Ok(units.clone()), Some(0), note(&units, None), None, None),
        ("none", Ok(Vec::new()), None, None, None, None),
        ("failed", Err("made up".to_string()), None, None, None, None),
    ];
    for (name, data, selected, note, acting, pid) in states {
        let inv = &mut run.app.pro.inv;
        (inv.svc_note, inv.svc_acting, inv.services_pid) = (note, acting, pid);
        inv.services_table.selected = selected.and_then(|i: usize| data.as_ref().ok().map(|l| l[i].key()));
        let mut frame = |run: &mut Run, lang: Lang, size: (f32, f32), events: Vec<Event>| {
            load(&mut run.app.pro.inv.services, &data);
            plain(run, lang, size, events, &snap, &rows, |app, ui, fd| app.services_page(ui, fd))
        };
        let what = format!("services, {name}");
        let mut look = Look { what: &what, own: &page, table: true, wrong: &mut wrong, all: &mut all };
        look.at_rest(run, &PAGE_SIZES, &mut frame);
        look.with_the_pointer(run, (1366.0, 1000.0), 0, &mut frame);
        if data.as_ref().is_ok_and(|l| !l.is_empty()) {
            same_csv(run, FIRST_OF_SERVICES, &mut frame);
        }
    }
    let inv = &mut run.app.pro.inv;
    (inv.svc_note, inv.svc_acting, inv.services_pid, inv.services_table.selected) = (None, None, None, None);

    // The questions before a service stops and what is said when something failed. Nothing is pressed.
    run.page = "services and startup apps, dialogs".into();
    let mut dialogs = BTreeSet::new();
    let asks: [(&str, Action, Answer<Vec<String>>); 5] = [("stop", Action::Stop, Some(Ok(Vec::new()))), ("stop with one", Action::Stop, Some(Ok(vec!["one.made".into()]))), ("restart with two", Action::Restart, Some(Ok(vec!["one.made".into(), "two.made".into()]))), ("reading", Action::Stop, None), ("unknown", Action::Restart, Some(Err("made up".into())))];
    let failures = Action::ALL.map(Some).into_iter().chain([None]);
    let mut ask: Openers = Vec::new();
    for (name, action, dependents) in asks {
        let svc = here[0].clone();
        ask.push((name.into(), Box::new(move |run| {
            let mut c = ServiceConfirm { svc: svc.clone(), action, dependents: Default::default() };
            if let Some(d) = &dependents {
                load(&mut c.dependents, d);
            }
            run.app.pro.inv.svc_confirm = Some(c);
        })));
    }
    for action in failures {
        let svc = here[0].clone();
        ask.push((format!("failed {action:?}"), Box::new(move |run| run.app.pro.inv.svc_error = Some((action.map(|a| (svc.clone(), a)), "made up".into())))));
    }
    for enabled in [Some(true), Some(false), None] {
        let one = enabled.map(|e| entry(0, "Registry: current user", e, Switch::None));
        ask.push((format!("entry {enabled:?}"), Box::new(move |run| run.app.pro.inv.startup_error = Some((one.clone(), "made up".into())))));
    }
    run.app.page = Page::Settings;
    for (name, open) in ask {
        for size in [(900.0, 600.0), (1366.0, 768.0)] {
            let frame = |run: &mut Run, language: &str, system: Lang| -> Vec<Drawn> {
                (run.app.settings.appearance.language, run.app.system_lang) = (language.into(), system);
                let behind: BTreeSet<String> = run.settled(size).into_iter().map(|d| d.text).collect();
                open(run);
                let drawn: Vec<Drawn> = run.settled(size).into_iter().filter(|d| !behind.contains(&d.text)).collect();
                let inv = &mut run.app.pro.inv;
                (inv.svc_confirm, inv.svc_error, inv.startup_error) = (None, None, None);
                run.settled(size);
                assert!(!drawn.is_empty(), "{name} did not open");
                drawn
            };
            let (en, de, marked) = (frame(run, "en", Lang::En), frame(run, "de", Lang::En), frame(run, "system", Lang::Marked));
            assert_eq!(en.len(), de.len(), "{name}: {en:?} {de:?}");
            wrong.extend(left_english(&de, &en).into_iter().filter(|t| t != "made up").map(|t| format!("{name} at {size:?}: still English: {t:?}")));
            wrong.extend(collisions(&de, size).into_iter().map(|t| format!("{name} at {size:?}: {t}")));
            wrong.extend(unmarked(&marked).into_iter().filter(|t| !own(&outside(t))).map(|t| format!("{name} at {size:?}: not from the table: {t:?}")));
            assert!(de.iter().all(|d| !d.text.contains('*')), "{name}: {de:?}");
            dialogs.extend(de.into_iter().map(|d| d.text));
        }
    }
    (run.app.settings.appearance.language, run.app.system_lang) = ("de".into(), Lang::En);
    for want in ["Dienst beenden", "Dienst neu starten", "entry0.made konnte nicht deaktiviert werden", "Der Eintrag konnte nicht umgeschaltet werden", "svc0.made konnte nicht beendet werden"] {
        assert!(dialogs.contains(want), "{want:?} was never drawn: {dialogs:#?}");
    }
    assert!(dialogs.iter().any(|t| t.starts_with("svc0.made wird beendet. Programme, die den Dienst verwenden")), "{dialogs:#?}");
    finished(wrong, all, &["Systeminformationen", "Bericht kopieren", "Sicherer Start", "Nicht unterst\u{fc}tzt", "8.0 GB, Treiber 32.0", "App-Verlauf", "ANTEIL AN DER CPU-ZEIT", "Wird erfasst\u{2026}", "Aktiviert", "Registrierung: Benutzer", "Autostart: alle", "Aktiv \u{b7} Konsole", "Dienste \u{b7} kein Fenster", "SITZUNG 1 \u{b7} USER.MADE \u{b7} AKTIVSTE APPS", "WAS MACHT DIESER DIENST?", "Abgeschlossen", "Bei Bedarf", "Das Lesen ist fehlgeschlagen: made up"]);
}

/// The Drivers page, with the drivers of Windows and the modules and extensions of the others.
fn the_drivers_page(run: &mut Run) {
    use tmop::pro::drivers::Service;
    let snap = full_snapshot();
    let driver = |i: usize, state: &'static str, start: &str, kind: &str| Service { name: format!("drv{i}.made"), display: format!("Driver{i}.made"), state, running: matches!(state, "Running" | "Loaded"), start: start.into(), kind: kind.into(), path: r"C:\made\up.made".into(), company: "maker.made".into(), version: "1.0".into(), third_party: i == 0, ..Default::default() };
    let here = vec![driver(0, "Running", "Boot", "Kernel"), driver(1, "Running", "System", "File system"), driver(2, "Stopped", "Disabled", "Kernel"), driver(3, "Stopped", "Manual", "Other")];
    let others = vec![driver(0, "Loaded", "In use", "Out of tree"), driver(1, "Loaded", "Unused", "In tree"), driver(2, "Loading", "In use", "Proprietary"), driver(3, "Unloading", "Unused", "Staging"), driver(4, "Loaded", "In use", "Extension"), driver(5, "Loaded", "Unused", "Built in")];
    let own = |t: &str| t.contains(".made") || t.contains("made up") || t.split(|c: char| !c.is_alphabetic()).all(|w| matches!(w, "" | "B" | "Name" | "NAME" | "Status" | "STATUS" | "Kernel" | "Boot" | "System" | "Version" | "VERSION" | "TYPE" | "Staging" | "BUNDLE" | "Bundle"));
    // What the system says is no page: a sentence is before it.
    let page = |t: &str| t != "made up" && own(t);
    let (mut wrong, mut all) = (Vec::new(), BTreeSet::new());
    for (name, data, selected) in [("here", Ok(here.clone()), None), ("selected", Ok(here), Some(1)), ("others", Ok(others), Some(0)), ("none", Ok(Vec::new()), None), ("failed", Err("made up".to_string()), None)] {
        run.app.pro.drivers_table.selected = selected.and_then(|i: usize| data.as_ref().ok().map(|l: &Vec<Service>| l[i].key()));
        let mut frame = |run: &mut Run, lang: Lang, size: (f32, f32), events: Vec<Event>| {
            load(&mut run.app.pro.drivers, &data);
            plain(run, lang, size, events, &snap, &[], |app, ui, fd| app.drivers_page(ui, fd))
        };
        let what = format!("drivers, {name}");
        let mut look = Look { what: &what, own: &page, table: true, wrong: &mut wrong, all: &mut all };
        look.at_rest(run, &PAGE_SIZES, &mut frame);
        look.with_the_pointer(run, (1366.0, 1000.0), 0, &mut frame);
        if data.as_ref().is_ok_and(|l| !l.is_empty()) {
            same_csv(run, FIRST_OF_DRIVERS, &mut frame);
        }
    }
    run.app.pro.drivers_table.selected = None;
    // Whatever column sorts, the rows are in the same order in every language, which the CSV shows.
    let mixed = Ok(vec![driver(0, "Stopped", "Manual", "Other"), driver(1, "Running", "Boot", "Kernel"), driver(2, "Paused", "Disabled", "File system"), driver(3, "Failed", "Automatic", "Kernel")]);
    for sort in 0..7 {
        run.app.pro.drivers_table.sort = sort;
        let mut frame = |run: &mut Run, lang: Lang, size: (f32, f32), events: Vec<Event>| {
            load(&mut run.app.pro.drivers, &mixed);
            plain(run, lang, size, events, &snap, &[], |app, ui, fd| app.drivers_page(ui, fd))
        };
        same_csv(run, FIRST_OF_DRIVERS, &mut frame);
    }
    run.app.pro.drivers_table.sort = 0;
    finished(wrong, all, &["DRITTANBIETER", "Deaktiviert", "Dateisystem", "In Verwendung", "Im Kernelbaum", "Pfad kopieren", "Das Lesen ist fehlgeschlagen: made up"]);
}

/// Words of the Docker page that German has too, and what an engine says itself.
fn of_docker(t: &str) -> bool {
    const SAME: &[&str] = &[
        "container", "containers", "stack", "stacks", "kernel", "podman", "colima", "rootless", "busybox", "nginx", "image", "images", "volume", "volumes", "ports", "port", "host", "engine", "name", "status", "id", "ids", "tag", "tags", "link", "log", "logs", "exec", "terminal", "swarm", "cpus", "gateways", "ipv6", "version", "repository", "compose", "up", "tcp", "ssh", "optional", "docker", "tmop", "client",
        "cpu", "ram", "pids", "prune", "pull", "stats", "inspect", "dangling", "stdout", "stderr", "shell", "api", "wsl", "tar", "mb", "gb", "kb", "b", "s", "in", "all", "default", "https", "github", "com", "io",
        // The engine's own: states of a container in its words, kinds of events, drivers, a digest.
        "local", "bridge", "overlay2", "linux", "x86", "active", "hours", "healthy", "none", "latest", "sha256", "udp", "test", "drwxr", "rwxr", "made", "xr", "rw", "r", "x",
    ];
    // What to type, and examples of names in empty fields.
    const LITERAL: &[&str] = &["sudo systemctl enable --now docker", "brew install colima docker && colima start", "systemctl --user start podman.socket", tmop::docker::local::DOCKER_GROUP_FIX, "docker-compose.yml", "work-server", "user@server"];
    LITERAL.contains(&t) || t.contains(".made") || t.contains("made up") || t.contains('\\') || t.split(|c: char| !c.is_alphanumeric()).all(|w| w.chars().all(|c| c.is_ascii_digit()) || SAME.contains(&w.to_lowercase().as_str()))
}

/// Objects of an engine nobody runs: containers in every state, a stack in each condition, images with and without a tag.
fn docker_objects() -> tmop::ui::docker::Snap {
    use tmop::docker::backend::EngineEvent;
    use tmop::docker::model::{stacks_from, Container, ContainerState, EngineInfo, EngineStatus, Image, Network, PortMapping, StatsSample, Totals, Volume};
    let now = tmop::ui::docker::now_unix();
    let states = [ContainerState::Running, ContainerState::Exited, ContainerState::Paused, ContainerState::Restarting, ContainerState::Created, ContainerState::Removing, ContainerState::Dead, ContainerState::Unknown];
    let ages = [5, 60, 600, 3600, 9000, 86_400, 400_000, 0];
    let containers: Vec<Container> = states
        .into_iter()
        .zip(ages)
        .enumerate()
        .map(|(i, (state, age))| Container {
            id: format!("c{i}.made"),
            short_id: format!("c{i}.made"),
            name: format!("app{i}.made"),
            image: "image.made:latest".into(),
            state,
            status: if i == 1 { String::new() } else { "Up 2 hours (healthy)".into() },
            created: (i != 7).then_some(now - age),
            ports: vec![PortMapping { ip: "0.0.0.0".into(), private_port: 80, public_port: Some(8080), proto: "tcp".into() }],
            stack: Some(if i < 3 { "web.made" } else { "stopped.made" }.into()),
            service: Some(format!("service{i}.made")),
            compose_file: Some(r"C:\made\compose.yml".into()),
            compose_dir: Some(r"C:\made".into()),
            ..Default::default()
        })
        .collect();
    let image = |i: u64, tag: &str, dangling| Image { id: format!("sha256:{i}"), short_id: format!("{i}{i}{i}{i}"), repo_tags: vec![tag.into()], created: now - 90_000 * i as i64, size: i * GB, containers: i as i64 - 1, dangling, ..Default::default() };
    let volume = |name: &str| Volume { name: name.into(), driver: "local".into(), mountpoint: "/var/up.made".into(), scope: "local".into(), size: Some(GB), ref_count: Some(1), stack: Some("web.made".into()), ..Default::default() };
    let network = |name: &str, internal| Network { id: format!("{name}-id"), short_id: "n1.made".into(), name: name.into(), driver: "bridge".into(), scope: "local".into(), internal, attachable: !internal, subnets: vec!["172.17.0.0/16".into()], gateways: vec!["172.17.0.1".into()], containers: vec!["app0.made".into()], ..Default::default() };
    let event = |s: u64| EngineEvent { at: std::time::Instant::now() - Duration::from_secs(s), kind: "container.made".into(), action: "start.made".into(), actor: "app0.made".into() };
    let sample = StatsSample { cpu_pct: Some(4.0), mem_used: Some(GB), mem_limit: Some(4 * GB), mem_pct: Some(25.0), net_rx_bps: Some(1e6), net_tx_bps: Some(1e6), blk_read_bps: Some(1e6), blk_write_bps: Some(1e6), pids: Some(7), read: None };
    tmop::ui::docker::Snap {
        stacks: stacks_from(&containers),
        containers,
        images: vec![image(1, "image.made:latest", false), image(2, "<none>:<none>", true)],
        volumes: vec![volume("data.made"), volume("other.made")],
        networks: vec![network("bridge", false), network("net.made", true)],
        stats_last: [("c0.made".to_string(), sample)].into_iter().collect(),
        totals: Totals { containers: 8, running: 1, ..Default::default() },
        status: EngineStatus::Connected,
        info: Some(EngineInfo {
            name: "engine.made".into(),
            server_version: "29.0".into(),
            api_version: "1.50".into(),
            os: "Linux.made".into(),
            os_type: "linux".into(),
            arch: "x86_64".into(),
            kernel: "6.6.made".into(),
            cpus: Some(8),
            mem_total: Some(16 * GB),
            containers: Some(8),
            containers_running: Some(1),
            containers_paused: Some(1),
            containers_stopped: Some(6),
            images: Some(2),
            driver: "overlay2".into(),
            docker_root: "/var/lib.made".into(),
            cgroup_version: "2".into(),
            swarm: "active".into(),
            warnings: vec!["warning.made".into()],
            ..Default::default()
        }),
        active: "local".into(),
        busy: [("c1.made", "Starting"), ("c2.made", "Resuming"), ("sha256:2", "Removing"), ("other.made", "Removing"), ("net.made-id", "Removing")].map(|(k, v)| (k.to_string(), v.to_string())).into_iter().collect(),
        events: vec![event(5), event(300), event(9000)],
        last_list_at: Some(std::time::Instant::now()),
        ..Default::default()
    }
}

/// The Docker page (rule 265) with the objects of an engine nobody runs: every table with and without a selection, the questions
/// before something is removed, the dialogs, TMOP's engine and Local Docker. The page has no connection here, and what would
/// start docker or wsl.exe is handed in.
fn the_docker_page(run: &mut Run) {
    use tmop::docker::backend::{ContainerAction, PruneKind};
    use tmop::docker::local::{Candidate, Kind, Reach};
    use tmop::docker::model::EngineStatus;
    use tmop::docker::run::SearchHit;
    use tmop::docker::stack::StackAction;
    use tmop::engine::manager::{Phase, Progress, Status as Engine, WslCheck};
    use tmop::ui::docker::dialogs::{request, PendingAction};
    use tmop::ui::docker::{local_tab::LocalTabState, wizards::Wizard, DockerUi, Snap, Tab};
    let readings = full_snapshot();
    let backend = run.app.docker.backend.take();
    let (contexts, engine_offered) = (run.app.docker.contexts.clone(), run.app.caps.engine);
    let objects = docker_objects();
    let engine = |phase| Engine { phase, context_name: "context.made".into(), data_dir: r"C:\made\engine".into(), wsl: WslCheck::Ready { version: "2.4.13".into() }, ..Default::default() };
    let installed = |phase| Engine { installed_version: Some("v0.29.0".into()), update_available: Some("v0.30.0".into()), relay_running: phase == Phase::Running, ..engine(phase) };
    let (mut wrong, mut all) = (Vec::new(), BTreeSet::new());
    let fresh = |snap: &Snap, tab: Tab| DockerUi { tab, snap: snap.clone(), engine_status: Some(engine(Phase::NotInstalled)), ..Default::default() };
    let mut frame = |run: &mut Run, lang: Lang, size: (f32, f32), events: Vec<Event>| plain(run, lang, size, events, &readings, &[], |app, ui, fd| app.docker_page(ui, fd));
    // A dialog lies over the page: what the page says without it is left out.
    let mut behind: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut over = |run: &mut Run, lang: Lang, size: (f32, f32), events: Vec<Event>| {
        let page = behind.entry(format!("{lang:?} {size:?} {:?} {:?}", run.app.docker.ui.tab, run.app.docker.ui.engine_status.as_ref().map(|s| &s.wsl))).or_insert_with(|| {
            let open = std::mem::take(&mut run.app.docker.ui.dialogs);
            let set_up = std::mem::take(&mut run.app.docker.ui.engine_wizard.open);
            let texts = (0..3).map(|_| frame_of(&readings)(run, lang, size, Vec::new())).next_back().unwrap();
            run.app.docker.ui.dialogs = open;
            run.app.docker.ui.engine_wizard.open = set_up;
            texts.into_iter().map(|d| d.text).collect()
        });
        let mut drawn = frame_of(&readings)(run, lang, size, events);
        drawn.retain(|d| !page.contains(&d.text));
        run.icons.clear();
        drawn
    };
    let mut look = |run: &mut Run, name: &str, table: bool, sizes: &[(f32, f32)], pointer: Option<usize>, all: &mut BTreeSet<String>| {
        let what = format!("docker, {name}");
        let mut look = Look { what: &what, own: &of_docker, table, wrong: &mut wrong, all };
        if ["dialog", "question", "engine set-up"].iter().any(|d| name.starts_with(d)) {
            return look.at_rest(run, sizes, &mut over);
        }
        look.at_rest(run, sizes, &mut frame);
        if let Some(least) = pointer {
            look.with_the_pointer(run, (1366.0, 1000.0), least, &mut frame);
        }
    };
    let tables = [Tab::Containers, Tab::Stacks, Tab::Images, Tab::Volumes, Tab::Networks];
    let select = |ui: &mut DockerUi, i: usize| {
        ui.containers.selected = ui.snap.containers.get(i).map(|c| c.id.clone());
        ui.stacks.selected = ui.snap.stacks.get(i).map(|s| s.name.clone());
        ui.images.selected = ui.snap.images.get(i).map(|x| x.id.clone());
        ui.volumes.selected = ui.snap.volumes.get(i).map(|v| v.name.clone());
        ui.networks.selected = ui.snap.networks.get(i).map(|n| n.id.clone());
    };
    for tab in tables {
        run.app.docker.ui = fresh(&objects, tab);
        look(run, &format!("{tab:?}"), true, &PAGE_SIZES, Some(1), &mut all);
        for i in [0, 1] {
            run.app.docker.ui = fresh(&objects, tab);
            select(&mut run.app.docker.ui, i);
            look(run, &format!("{tab:?} with row {i}"), true, &PAGE_SIZES, (i == 0).then_some(1), &mut all);
        }
    }
    // Rule 226: every table copies in German what it does in English, and the order of the rows is that of the English words.
    let mut csv = String::new();
    for (tab, en, de) in [(Tab::Containers, "STATE", "STATUS"), (Tab::Stacks, "NAME", "NAME"), (Tab::Images, "SIZE", "GR\u{d6}SSE"), (Tab::Volumes, "DRIVER", "TREIBER"), (Tab::Networks, "SCOPE", "BEREICH")] {
        for (col, desc) in [(0, false), (1, true)] {
            run.app.docker.ui = fresh(&objects, tab);
            let ui = &mut run.app.docker.ui;
            let table = match tab {
                Tab::Containers => &mut ui.containers,
                Tab::Stacks => &mut ui.stacks,
                Tab::Images => &mut ui.images,
                Tab::Volumes => &mut ui.volumes,
                _ => &mut ui.networks,
            };
            *table = tmop::ui::table::TableState::sorted_by(col, desc);
            csv += &same_csv(run, (en, de), &mut frame_of(&readings));
        }
    }
    for word in ["app1.made (Starting...)", "Running", "Exited", "1 minute ago", "<none> (Removing...)"] {
        assert!(csv.to_lowercase().contains(&word.to_lowercase()), "{word}: {csv}");
    }
    // The filter finds the word on the page and the one of the engine.
    for (lang, word) in [(Lang::De, "Angehalten"), (Lang::De, "paused"), (Lang::En, "Paused")] {
        run.app.docker.ui = fresh(&objects, Tab::Containers);
        run.app.docker.ui.filter = word.into();
        let drawn = (0..3).map(|_| frame_of(&readings)(run, lang, (1920.0, 1000.0), Vec::new())).next_back().unwrap();
        assert!(!has(&drawn, "app0.made") && drawn.iter().any(|d| d.text.starts_with("app2.made")), "{word} in {lang:?}");
    }
    // Nothing there, no match, no engine.
    let mut states: Vec<(&str, Snap, &str)> = vec![("empty", Snap { status: EngineStatus::Connected, ..Default::default() }, ""), ("no match", objects.clone(), "nothing.made"), ("connecting", Snap { status: EngineStatus::Connecting, ..Default::default() }, "")];
    states.push(("unreachable", Snap { status: EngineStatus::Unreachable, error: Some("the engine did not answer within 5 seconds".into()), ..Default::default() }, ""));
    states.push(("no reason", Snap { status: EngineStatus::Unreachable, ..Default::default() }, ""));
    states.push(("read-only", Snap { read_only: true, busy: Default::default(), ..objects.clone() }, ""));
    for (name, snap, filter) in states {
        for tab in tables {
            run.app.docker.ui = fresh(&snap, tab);
            run.app.docker.ui.filter = filter.into();
            select(&mut run.app.docker.ui, 0);
            look(run, &format!("{tab:?}, {name}"), true, &[(1366.0, 1000.0)], None, &mut all);
        }
    }
    // The questions. Nothing is confirmed here, and a page without a connection has nobody to send it to.
    let of = |name: &str| (format!("{name}-id"), name.to_string());
    let (id, name) = ("c0.made".to_string(), "app0.made".to_string());
    let mut questions = vec![
        PendingAction::Container { id, name, action: ContainerAction::Remove { force: false, volumes: false } },
        PendingAction::Container { id: "c1.made".into(), name: "app1.made".into(), action: ContainerAction::Remove { force: false, volumes: false } },
        PendingAction::Image { id: of("image.made").0, name: of("image.made").1 },
        PendingAction::Volume { name: "data.made".into() },
        PendingAction::Network { id: of("net.made").0, name: of("net.made").1 },
        PendingAction::Stack { name: "web.made".into(), action: StackAction::Down { volumes: false } },
    ];
    questions.extend([PruneKind::Containers, PruneKind::Images, PruneKind::ImagesAll, PruneKind::Volumes, PruneKind::Networks, PruneKind::BuildCache].map(PendingAction::Prune));
    for q in questions {
        run.app.docker.ui = fresh(&objects, Tab::Containers);
        let name = format!("question {q:?}");
        request(&mut run.app, q);
        assert!(run.app.docker.ui.dialogs.confirm.is_some(), "{name}");
        look(run, &name, true, &[(900.0, 600.0), (1366.0, 1000.0)], None, &mut all);
        assert!(run.app.docker.ui.dialogs.confirm.is_some(), "{name} was answered");
    }
    // The dialogs with their steps.
    let compose = Wizard::ComposeUp { stack: Some("web.made".into()) };
    let wizards = [Wizard::PullImage, Wizard::RunImage { image: "image.made".into() }, Wizard::AddHost, compose, Wizard::ExportVolume { volume: "data.made".into() }, Wizard::ImportVolume { volume: None }];
    for (i, wizard) in wizards.into_iter().enumerate() {
        for filled in [false, true] {
            run.app.docker.ui = fresh(&objects, Tab::Containers);
            run.app.docker.ui.dialogs.wizards.open = Some(wizard.clone());
            // TMOP asks docker for its compose plugin when this dialog is drawn: the answer is given here.
            run.app.docker.ui.dialogs.wizards.compose.available = Some(filled);
            // The form is emptied when the dialog opens.
            frame_of(&readings)(run, Lang::En, (1366.0, 1000.0), Vec::new());
            if filled {
                let w = &mut run.app.docker.ui.dialogs.wizards;
                w.pull.hits = vec![SearchHit { name: "image.made".into(), description: "about.made".into(), stars: Some(7), official: true, automated: false }];
                w.pull.error = Some("Image is required".into());
                w.run.spec.ports = "x.made".into();
                w.run.error = Some("Image not found locally: image.made".into());
                (w.host.name, w.host.host, w.host.port) = ("host.made".into(), "me@server.made".into(), "0".into());
                (w.compose.output, w.compose.result) = ("up.made".into(), Some(Err("docker compose exited with 1".into())));
            } else if i == 0 {
                run.app.docker.ui.dialogs.wizards.pull.searched = true;
            }
            look(run, &format!("dialog {i}, filled {filled}"), true, &[(900.0, 700.0), (1366.0, 1000.0)], None, &mut all);
        }
    }
    let bare = Snap { status: EngineStatus::Connected, ..Default::default() };
    // TMOP's engine, on every system: what it is, its steps, its settings and the question before it is removed.
    run.app.caps.engine = true;
    let step = |step: &str, total| Some(Progress { step: step.into(), done: 1 << 20, total });
    let mut engines = vec![
        ("not on this system", engine(Phase::Unsupported)),
        ("checking", Engine { wsl: WslCheck::Unknown, ..engine(Phase::NotInstalled) }),
        ("no WSL", Engine { wsl: WslCheck::Missing, error: Some("TMOP engine is not installed".into()), ..engine(Phase::NotInstalled) }),
        ("old WSL", Engine { wsl: WslCheck::Outdated("WSL is too old; update it from Windows Update or the Microsoft Store".into()), ..engine(Phase::NotInstalled) }),
        ("downloading", Engine { progress: step("Downloading engine (1 of 140 MB)", 140 << 20), busy: true, ..engine(Phase::Installing) }),
        ("running", installed(Phase::Running)),
        ("stopped", Engine { ports_local_only: true, ..installed(Phase::Stopped) }),
        ("failed", Engine { error: Some("the relay did not start; see relay.log in the engine data folder".into()), ..installed(Phase::Failed) }),
    ];
    engines.extend([Phase::Updating, Phase::Removing, Phase::Starting, Phase::Stopping].map(|p| ("at work", engine(p))));
    for (i, (name, status)) in engines.into_iter().enumerate() {
        run.app.docker.ui = fresh(if i % 2 == 0 { &objects } else { &bare }, Tab::Engine);
        run.app.docker.ui.engine_tab.confirm_remove = name == "running";
        run.app.docker.ui.engine_status = Some(status);
        let sizes: &[(f32, f32)] = if name == "running" { &PAGE_SIZES[1..] } else { &[(900.0, 1400.0), (1366.0, 1400.0)] };
        look(run, &format!("engine {name} {i}"), false, sizes, (name == "stopped").then_some(0), &mut all);
    }
    for wsl in [WslCheck::Ready { version: "2.4.13".into() }, WslCheck::Missing] {
        run.app.docker.ui = fresh(&bare, Tab::Engine);
        run.app.docker.ui.engine_status = Some(Engine { wsl: wsl.clone(), ..engine(Phase::NotInstalled) });
        tmop::ui::docker::engine_wizard::open(&mut run.app.docker);
        look(run, &format!("engine set-up, {wsl:?}"), false, &[(900.0, 700.0), (1366.0, 1000.0)], None, &mut all);
        assert!(run.app.docker.ui.engine_wizard.open);
    }
    // Local Docker, in the place of the engine on Linux and macOS.
    run.app.caps.engine = false;
    let found = |kind, path: &str, reach| (Candidate { kind, path: path.into() }, reach);
    let sockets = || vec![found(Kind::Docker, "/run/a.made", Reach::Denied), found(Kind::Podman, "/run/b.made", Reach::Refused), found(Kind::Colima, "/run/c.made", Reach::Open), found(Kind::Rootless, "/run/d.made", Reach::Failed("the engine did not answer within 5 seconds".into()))];
    let unreachable = Snap { status: EngineStatus::Unreachable, error: Some("no Docker socket at /run/a.made: is Docker running?".into()), active: "local".into(), ..Default::default() };
    let locals = [("connected", &objects, Some(sockets())), ("no engine", &unreachable, Some(Vec::new())), ("looking", &unreachable, None), ("denied", &unreachable, Some(sockets().drain(..1).collect())), ("stopped", &unreachable, Some(sockets().drain(1..2).collect())), ("another", &unreachable, Some(sockets()))];
    for (name, snap, found) in locals {
        run.app.docker.ui = fresh(snap, Tab::Engine);
        run.app.docker.ui.local_tab = LocalTabState::with(found);
        look(run, &format!("local, {name}"), false, &[(900.0, 1400.0), (1366.0, 1000.0), (1920.0, 1000.0)], None, &mut all);
    }
    run.app.caps.engine = engine_offered;
    run.app.docker.ui = Default::default();
    (run.app.docker.backend, run.app.docker.contexts) = (backend, contexts);
    run.app.settings_dirty = false;
    finished(
        wrong,
        all,
        &[
            "Container app0.made entfernen?", "Die Daten darin gehen verloren.", "Volume data.made entfernen?", "Zum Best\u{e4}tigen den Namen des Volumes eingeben", "Entfernt alle beendeten Container auf local.", "Pull Image", "Docker-Host hinzuf\u{fc}gen", "app1.made (Wird gestartet\u{2026})",
            "vor 1 Minute", "   Engine nicht erreichbar \u{b7} Die Engine hat nicht innerhalb von 5 Sekunden geantwortet", "Engine wird heruntergeladen (1 von 140 MB)", "TMOP-Engine einrichten", "SOCKETS AUF DIESEM COMPUTER", "WSL ist nicht installiert", "1 aktiv, 1 angehalten, 6 beendet", "Dateien im Archiv \u{fc}berschreiben gleichnamige Dateien im Volume.",
        ],
    );
}

/// The Docker page alone, as [`Look`] draws it.
fn frame_of(readings: &Snapshot) -> impl FnMut(&mut Run, Lang, (f32, f32), Vec<Event>) -> Vec<Drawn> + '_ {
    |run, lang, size, events| plain(run, lang, size, events, readings, &[], |app, ui, fd| app.docker_page(ui, fd))
}

/// An engine of the test's own on this PC: it answers with one file, one line of a log and empty facts, and knows nothing else.
fn made_up_engine() -> std::net::SocketAddr {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { return };
            std::thread::spawn(move || {
                let (mut request, mut buf) = (Vec::new(), [0; 4096]);
                while !request.windows(4).any(|w| w == b"\r\n\r\n") {
                    match stream.read(&mut buf) {
                        Ok(n) if n > 0 => request.extend_from_slice(&buf[..n]),
                        _ => return,
                    }
                }
                let line = String::from_utf8_lossy(&request).lines().next().unwrap_or_default().to_string();
                let (status, kind, body) = if line.contains("/archive") {
                    ("200 OK", "application/x-tar", archive())
                } else if line.contains("/logs") {
                    let text = b"2026-12-31T10:00:00.000000000Z line.made\n";
                    ("200 OK", "application/vnd.docker.multiplexed-stream", [&[1, 0, 0, 0, 0, 0, 0, text.len() as u8], text.as_slice()].concat())
                } else if line.contains("/json") {
                    ("200 OK", "application/json", b"{\"Id\": \"up.made\"}".to_vec())
                } else {
                    ("404 Not Found", "application/json", b"{\"message\": \"made up\"}".to_vec())
                };
                let _ = write!(stream, "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                let _ = stream.write_all(&body);
            });
        }
    });
    address
}

/// A folder with a file and a folder in it, as the engine sends it.
fn archive() -> Vec<u8> {
    let mut out = tar::Builder::new(Vec::new());
    for (path, dir, size) in [("./", true, 0), ("./file.made", false, 3), ("./folder.made/", true, 0)] {
        let mut head = tar::Header::new_gnu();
        head.set_entry_type(if dir { tar::EntryType::Directory } else { tar::EntryType::Regular });
        head.set_size(size);
        head.set_mode(0o755);
        head.set_mtime(1_800_000_000);
        out.append_data(&mut head, path, &b"abc"[..size as usize]).unwrap();
    }
    out.into_inner().unwrap()
}

/// The tabs of a selected container, with the engine of [`made_up_engine`] behind them: logs, details, statistics, files, terminal.
fn the_docker_details(run: &mut Run) {
    use tmop::docker::backend::{Arrival, Backend, ContainerStats, Engine, Shared};
    use tmop::docker::exec::ExecOptions;
    use tmop::docker::model::StatsSample;
    use tmop::engine::manager::Status as OwnEngine;
    use tmop::ui::docker::{DockerUi, Tab};
    run.page = "docker".into();
    let readings = full_snapshot();
    let backend = run.app.docker.backend.take();
    let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
    let docker = bollard::Docker::connect_with_http(&made_up_engine().to_string(), 10, bollard::API_DEFAULT_VERSION).unwrap();
    let engine = Engine { docker, runtime: runtime.handle().clone(), context: "local".into(), read_only: false };
    let objects = docker_objects();
    let mut stats = ContainerStats::default();
    stats.tracked = true;
    let clock = tmop::metrics::sample_time::now().as_secs_f64();
    for i in 0..4 {
        let sample = StatsSample { read: Some(1_800_000_000.0 + i as f64), ..objects.stats_last["c0.made"] };
        // The last one comes far in the future, so the stream does not stall while the test draws.
        stats.push(sample, Arrival { preread: (i > 0).then_some(1_799_999_999.0 + i as f64), fresh: i == 0, local: clock + if i == 3 { 1e6 } else { i as f64 } }, std::time::Instant::now());
    }
    let shared = Shared {
        status: objects.status,
        active: objects.active.clone(),
        info: objects.info.clone(),
        containers: objects.containers.clone(),
        volumes: objects.volumes.clone(),
        stacks: objects.stacks.clone(),
        last_list_at: objects.last_list_at,
        stats: [("c0.made".to_string(), stats)].into_iter().collect(),
        list_seq: 1,
        stats_seq: 1,
        ..Default::default()
    };
    run.app.docker.backend = Some(Backend::without_worker(shared, engine.clone()));
    let (mut wrong, mut all) = (Vec::new(), BTreeSet::new());
    // The list of files scrolls sideways in the aside: this column begins at its edge.
    let own = |t: &str| of_docker(t) || t == "RECHTE";
    // c0 runs, c1 has ended: its files come out of an archive, and a terminal cannot be opened.
    for (container, tab, there) in [("c0.made", "Logs", "line.made"), ("c0.made", "Inspect", "up.made"), ("c0.made", "Stats", "Net rx"), ("c1.made", "Stats", "Stats are shown for running containers."), ("c1.made", "Files", "file.made"), ("c1.made", "Terminal", "No terminal session - click New session to open a shell in the container"), ("c0.made", "Terminal", "Session ended \u{2014} ")] {
        run.app.docker.ui = DockerUi { tab: Tab::Containers, engine_status: Some(OwnEngine::default()), ..Default::default() };
        run.app.docker.ui.containers.selected = Some(container.into());
        if there.starts_with("Session") {
            run.app.docker.ui.detail.terminals.open(&engine, &run.ctx, container, ExecOptions::default(), (80, 24)).unwrap();
        }
        let size = (1366.0, 1000.0);
        let mut frame = frame_of(&readings);
        let first = (0..4).map(|_| frame(run, Lang::En, size, Vec::new())).next_back().unwrap();
        let at = first.iter().rev().find(|d| d.text == tab).unwrap_or_else(|| panic!("no tab {tab}: {first:?}")).ink.center();
        for events in clicking(egui::PointerButton::Primary, at) {
            frame(run, Lang::En, size, events);
        }
        // What the engine answers comes a little later.
        let deadline = std::time::Instant::now() + Duration::from_secs(20);
        while !frame(run, Lang::En, size, Vec::new()).iter().any(|d| d.text.contains(there)) {
            assert!(std::time::Instant::now() < deadline, "{container}, {tab}: {there:?} was not drawn: {:?}", frame(run, Lang::En, size, Vec::new()));
            std::thread::sleep(Duration::from_millis(20));
        }
        let what = format!("docker, {tab} of {container}");
        let mut look = Look { what: &what, own: &own, table: true, wrong: &mut wrong, all: &mut all };
        look.at_rest(run, &PAGE_SIZES, &mut frame);
        look.with_the_pointer(run, size, 0, &mut frame);
        if tab == "Files" {
            let csv = same_csv(run, ("MODE", "RECHTE"), &mut frame);
            assert!(csv.contains("folder.made/"), "{csv}");
        }
    }
    run.app.docker.ui = Default::default();
    run.app.docker.backend = backend;
    runtime.shutdown_background();
    finished(wrong, all, &["Zeitstempel", "Stats", "Netz ein / aus", "Stats werden f\u{fc}r laufende Container angezeigt.", "Sitzung beendet \u{2013} made up", "Neue Sitzung"]);
}

/// Disk Space: the folder map with its lists, Clean up, Candidates, and the questions before something is deleted. The scan is
/// one of a small folder of this test, all other files are made up, and nothing is pressed: no file is deleted.
fn the_disk_space_page(run: &mut Run, home: &Path) {
    use tmop::pro::candidates::{Candidate, Group, GroupKind, GroupState, Level};
    use tmop::pro::cleanup::{Category, CleanItem, Measured};
    use tmop::pro::diskdelete::{Assessed, Mode, Report, Rules, SystemPaths, Target, Verdict};
    use tmop::pro::diskspace::{Tree, Volume};
    use tmop::pro::recent::{Held, Item, Origin, State, What};
    use tmop::pro::volcache::Handler;
    use tmop::ui::disk_cleanup::{CatSel, CleanAssess, CleanPending, DiskMode, Fixed};
    use tmop::ui::disk_delete::PendingDelete;
    fn put<T: Send + 'static>(loader: &mut tmop::pro::Loader<T>, what: Result<T, String>) {
        loader.start(move || what);
        while loader.is_loading() {
            loader.poll();
            std::thread::sleep(Duration::from_millis(1));
        }
    }
    let snap = full_snapshot();
    let vol = |root: &str, label: &str, kind, free| Volume { root: root.into(), label: label.into(), fs: "NTFS".into(), kind, total: 100 << 30, free };
    let vols = Ok(vec![vol("Q:\\", "", "Fixed", 50 << 30), vol("R:\\", "drive.made", "Fixed", 1 << 30), vol("S:\\", "", "Removable", 50 << 30), vol("T:\\", "", "Network", 2 << 30)]);
    let own = |t: &str| {
        // The scanned folder with its middle cut out: "r\u{2026}made", or "r\u{2026}ade" where the fonts are wider.
        if t.split_once('\u{2026}').is_some_and(|(start, end)| !start.is_empty() && "root.made".starts_with(start) && !end.is_empty() && "root.made".ends_with(end)) || t.contains("\u{2026}made") || t.contains("\u{2026}.made") {
            return true;
        }
        t.contains(".made") || t.contains("made up") || t.split(|c: char| !c.is_alphanumeric()).all(|w| {
            w.chars().all(|c| c.is_ascii_digit() || c == 's') || matches!(w, "GB" | "MB" | "KB" | "B" | "Ctrl" | "MFT" | "NTFS" | "Q" | "R" | "S" | "T" | "C" | "Name" | "NAME" | "BranchCache" | "Microsoft" | "Defender" | "Antivirus" | "parallel" | "Shader" | "SHA")
        })
    };
    let page = |t: &str| t != "made up" && own(t);
    let (mut wrong, mut all) = (Vec::new(), BTreeSet::new());
    (run.app.pro.del.elevated, run.app.pro.del.delete_safe) = (Some(false), true);
    let relaunch = run.app.caps.elevate_relaunch;
    run.app.caps.elevate_relaunch = true;
    put(&mut run.app.pro.del.rules, Ok(std::sync::Arc::new(Rules::default())));

    // No scan yet: what each view says.
    let modes = |run: &mut Run, what: &str, modes: &[DiskMode], wrong: &mut Vec<String>, all: &mut BTreeSet<String>| {
        for &mode in modes {
            let mut frame = |run: &mut Run, lang: Lang, size: (f32, f32), events: Vec<Event>| {
                load(&mut run.app.pro.volumes, &vols);
                run.app.pro.disk_root = r"Q:\path.made".into();
                run.app.pro.disk_mode = mode;
                run.app.pro.clean.started = true;
                run.app.pro.clean.vols_dirty = false;
                if run.app.pro.del.rules.stale(Duration::from_secs(20)) {
                    put(&mut run.app.pro.del.rules, Ok(std::sync::Arc::new(Rules::default())));
                }
                plain(run, lang, size, events, &snap, &[], |app, ui, fd| app.diskspace_page(ui, fd))
            };
            let what = format!("disk space, {what} {}", mode as usize);
            let mut look = Look { what: &what, own: &page, table: false, wrong: &mut *wrong, all: &mut *all };
            look.at_rest(run, &PAGE_SIZES[1..], &mut frame);
            look.with_the_pointer(run, (1366.0, 1000.0), 0, &mut frame);
        }
    };
    let fixed = |measured: Vec<Measured>| Ok(Fixed { sys: SystemPaths::default(), measured });
    let item = |i: u64, needs_admin| CleanItem { path: PathBuf::from(format!(r"Q:\item{i}.made")), size: (9 - i) << 20, is_dir: false, needs_admin, node: None, file: None };
    let measured = |cat: Category, items: Vec<CleanItem>, error: Option<&str>| Measured { cat, bytes: items.iter().map(|i| i.size).sum(), count: items.len() as u64, items, error: error.map(String::from) };
    // On Windows its own clean-up has answered with an error, so that every category of TMOP is there.
    put(&mut run.app.pro.clean.vols, Err("made up".into()));
    let some: Vec<Measured> = Category::all().iter().enumerate().map(|(i, &c)| match i % 3 {
        0 => measured(c, vec![item(1, false), item(2, true)], None),
        1 => measured(c, vec![item(3, false)], None),
        _ => measured(c, Vec::new(), Some("no home folder")),
    }).collect();
    put(&mut run.app.pro.clean.fixed, fixed(some.clone()));
    run.app.pro.clean.expanded = Category::all().iter().copied().collect();
    modes(run, "no scan", &[DiskMode::Analyze, DiskMode::Cleanup, DiskMode::Candidates], &mut wrong, &mut all);

    // A scan of a folder of this test.
    let root = home.join("root.made");
    for (folder, files) in [("one.made", 3), ("two.made", 1), ("one.made/three.made", 2), ("none.made", 0)] {
        std::fs::create_dir_all(root.join(folder)).unwrap();
        for i in 0..files {
            std::fs::write(root.join(folder).join(format!("file{i}.made")), vec![1u8; 9000 * (i + 1)]).unwrap();
        }
    }
    run.app.pro.disk_mode = DiskMode::Analyze;
    run.app.pro.scanner.start(root);
    let began = std::time::Instant::now();
    while run.app.pro.scanner.progress().running || run.app.pro.disk_tree.is_none() {
        assert!(began.elapsed() < Duration::from_secs(60), "the scan did not finish");
        load(&mut run.app.pro.volumes, &vols);
        plain(run, Lang::En, (1366.0, 768.0), Vec::new(), &snap, &[], |app, ui, fd| app.diskspace_page(ui, fd));
        std::thread::sleep(Duration::from_millis(5));
    }
    // The folder is listed where it is, but the page calls it by a short name.
    let (tree, gen) = run.app.pro.disk_tree.take().unwrap();
    let mut short = Tree::clone(&tree);
    short.nodes[0].name = "root.made".into();
    run.app.pro.disk_tree = Some((std::sync::Arc::new(short), gen));
    let none = run.app.pro.disk_tree.as_ref().map(|(t, _): &(std::sync::Arc<Tree>, u64)| t.nodes.iter().position(|n| n.name == "none.made").unwrap() as u32).unwrap();
    run.app.pro.del.freed = 5 << 20;
    for (tab, sub, cursor, picked) in [(0, false, 0, 0), (0, false, 0, 1), (1, false, 0, 0), (1, true, 0, 1), (2, false, 0, 0), (2, false, 0, 2), (3, false, 0, 0), (0, false, none, 0), (1, false, none, 0), (1, true, none, 0), (2, false, none, 0)] {
        let mut frame = |run: &mut Run, lang: Lang, size: (f32, f32), events: Vec<Event>| {
            load(&mut run.app.pro.volumes, &vols);
            let pro = &mut run.app.pro;
            (pro.disk_mode, pro.disk_tab, pro.disk_files_sub, pro.disk_cursor) = (DiskMode::Analyze, tab, sub, cursor);
            pro.del.sel.rows = (0..picked).collect();
            if pro.del.rules.stale(Duration::from_secs(20)) {
                put(&mut pro.del.rules, Ok(std::sync::Arc::new(Rules::default())));
            }
            let out = plain(run, lang, size, events, &snap, &[], |app, ui, fd| app.diskspace_page(ui, fd));
            // The lists of files are read and sorted on a worker.
            std::thread::sleep(Duration::from_millis(3));
            out
        };
        let what = format!("disk space, tab {tab} {sub} {cursor} {picked}");
        let mut look = Look { what: &what, own: &page, table: false, wrong: &mut wrong, all: &mut all };
        look.at_rest(run, &PAGE_SIZES[1..], &mut frame);
        look.with_the_pointer(run, (1366.0, 1000.0), 0, &mut frame);
    }
    run.app.pro.del.sel.clear();

    // Clean up with the handlers of Windows, and Candidates with every group.
    let epoch = run.app.pro.disk_epoch();
    put(&mut run.app.pro.clean.tree_m, Ok((epoch, some)));
    run.app.pro.clean.tree_for = Some(epoch);
    let handler = |name: &str, about: &str, needs_admin| Handler { id: name.into(), name: name.into(), description: about.into(), size: 3 << 20, needs_admin, error: None, ms: 1 };
    let handlers = vec![handler("Temporary files", "Files apps stored in temporary folders that are older than 7 days.", false), handler("Windows Update Cleanup", "Old versions of updates that are no longer needed; removing them prevents uninstalling updates.", true), handler("other.made", "words.made", false)];
    put(&mut run.app.pro.clean.vols, Ok(handlers.clone()));
    let cand = |i: usize, level, reason: &str| Candidate { path: PathBuf::from(format!(r"Q:\cand{i}.made")), size: 5 << 20, is_dir: false, level, reason: reason.into(), files: 1, newest: None, node: None, file: None, warned: false, kept: None };
    let group = |kind, items: Vec<Candidate>, note: &str| Group { kind, state: GroupState::Ready, bytes: items.iter().map(|c| c.size).sum(), items, blocked: 0, note: note.into() };
    let full = vec![
        Group { state: GroupState::NotRead("The installed apps could not be read: made up".into()), ..group(GroupKind::Leftovers, Vec::new(), "") },
        group(GroupKind::OldInstallers, vec![cand(0, Level::SafeToRemove, "Setup file for app.made, version 1.0. Version 2.0 is installed already (compared by name and version, not by publisher)"), cand(1, Level::YourDecision, "Archive not changed for 7 months; check that you have what you need from it")], "2 folders could not be read"),
        group(GroupKind::LargeUntouched, vec![cand(2, Level::CheckFirst, "Not changed for 3 years; when it was last opened is not known. The delete check warns: password database")], "Not looked at: hidden files (3), files under 1 MB"),
    ];
    let empty = vec![group(GroupKind::Leftovers, Vec::new(), ""), group(GroupKind::OldInstallers, Vec::new(), "1 folder could not be read"), Group { blocked: 2, ..group(GroupKind::LargeUntouched, Vec::new(), "") }];
    run.app.pro.cand.expanded = GroupKind::ALL.into_iter().collect();
    for (what, groups) in [("full", full), ("empty", empty)] {
        run.app.pro.cand.groups_for = Some(epoch);
        put(&mut run.app.pro.cand.groups, Ok((epoch, groups)));
        modes(run, what, if what == "full" { &[DiskMode::Cleanup, DiskMode::Candidates] } else { &[DiskMode::Candidates] }, &mut wrong, &mut all);
    }
    // What was removed: every kind of row, and every state of a run. An item was not put back, for each reason.
    let gone = |i: usize, state| Item { what: What::Path(PathBuf::from(format!(r"Q:\up.made\gone{i}.made"))), size: 5 << 20, count: 1, state };
    let held = |i: usize| State::InBin(Held { original: format!(r"Q:\up.made\gone{i}.made").into(), deleted: 0, item: "made".into(), record: "made".into() });
    let row = |what, count| Item { what, size: 5 << 20, count, state: State::Permanent };
    let today = tmop::pro::recent::now_secs().div_euclid(86_400) * 86_400 + 3600;
    let of = |days: i64, origin, items: Vec<Item>| tmop::pro::recent::Run { started: today - days * 86_400, origin, items };
    let listed = Ok(vec![
        of(0, Some(Origin::Candidates), vec![gone(0, held(0)), gone(1, held(1))]),
        of(1, Some(Origin::CleanUp), vec![gone(2, held(2)), row(What::Category(Category::all()[0]), 7), row(What::Bin, 1), row(What::Handler("Thumbnail Cache".into()), 1)]),
        of(2, Some(Origin::Hand), vec![gone(3, held(3)), gone(4, held(4)), gone(5, held(5)), gone(6, State::Restored)]),
        of(3, Some(Origin::Hand), vec![gone(7, State::Gone)]),
        of(4, None, vec![gone(8, State::Unknown)]),
        of(5, Some(Origin::CleanUp), vec![row(What::Category(Category::all()[0]), 1)]),
        of(6, Some(Origin::Hand), vec![gone(9, held(9)), gone(10, State::Restored)]),
    ]);
    let word = tmop::platform::trash_word();
    let whys = [(3, format!("a file with this name is already at the old place; this one stays in the {word}")), (4, format!("a folder with this name is already at the old place; this one stays in the {word}")), (5, format!("no longer in the {word}")), (9, "access denied".into())];
    for (what, runs, open) in [("runs", listed.clone(), false), ("open runs", listed, true), ("no runs", Ok(Vec::new()), false), ("unread runs", Err("access denied".to_string()), false)] {
        let mut frame = |run: &mut Run, lang: Lang, size: (f32, f32), events: Vec<Event>| {
            load(&mut run.app.pro.volumes, &vols);
            let pro = &mut run.app.pro;
            pro.disk_mode = DiskMode::Recent;
            load(&mut pro.recent.list, &runs);
            pro.recent.stale = false;
            pro.recent.expanded = runs.iter().flatten().filter(|_| open).map(|r| (r.started, r.origin)).collect();
            pro.recent.results = whys.iter().map(|(i, why)| ((today - if *i == 9 { 6 } else { 2 } * 86_400, PathBuf::from(format!(r"Q:\up.made\gone{i}.made"))), Err(why.clone()))).collect();
            plain(run, lang, size, events, &snap, &[], |app, ui, fd| app.diskspace_page(ui, fd))
        };
        let what = format!("disk space, {what}");
        let mut look = Look { what: &what, own: &page, table: false, wrong: &mut wrong, all: &mut all };
        look.at_rest(run, &PAGE_SIZES[1..], &mut frame);
        look.at_rest(run, &[(1366.0, 2400.0)], &mut frame);
        look.with_the_pointer(run, (1366.0, 1000.0), 0, &mut frame);
    }
    run.app.caps.elevate_relaunch = relaunch;

    // The questions. Every answer is left open.
    run.app.pro.disk_mode = DiskMode::Candidates; // what is behind the questions
    run.page = "disk space, dialogs".into();
    let target = |i: u64| Target { path: PathBuf::from(format!(r"Q:\gone{i}.made")), size: i << 20, is_dir: false, node: None, file: None };
    let warned = |i| Assessed { target: target(i), verdict: Verdict::Warn(vec!["password database".into(), "in use by app.made".into()]) };
    let blocked = |i| Assessed { target: target(i), verdict: Verdict::Blocked("Windows system folder (resolves to Q:\\up.made)".into()) };
    let allowed = |i| Assessed { target: target(i), verdict: Verdict::Allowed };
    let mut ask: Openers = Vec::new();
    // While this is there, the rules are being read; it is taken away when the question is closed.
    let reading = std::rc::Rc::new(std::cell::RefCell::new(None::<std::sync::mpsc::Sender<()>>));
    for mode in [Mode::Recycle, Mode::Permanent] {
        for (has_bin, bin_capped, recycle_only) in [(true, true, false), (true, false, false), (false, true, false), (false, false, true)] {
            for (name, assessed) in [("checking", None), ("allowed", Some(vec![allowed(1)])), ("warned", Some(vec![warned(1), warned(2), blocked(3)]))] {
                if mode == Mode::Permanent && (recycle_only || !has_bin) {
                    continue;
                }
                let targets = vec![target(1), target(2), target(3)];
                let reading = reading.clone();
                ask.push((format!("delete {mode:?} {has_bin} {bin_capped} {recycle_only} {name}"), Box::new(move |run| {
                    // While it is being checked the rules are on their way, so that no check begins.
                    if assessed.is_none() {
                        let (open, closed) = std::sync::mpsc::channel();
                        run.app.pro.del.rules.start(move || {
                            let _ = closed.recv();
                            Ok(Default::default())
                        });
                        *reading.borrow_mut() = Some(open);
                    }
                    run.app.pro.del.pending = Some(PendingDelete { id: 1, targets: targets.clone(), mode, ack: false, has_bin, bin_capped, assessed: assessed.clone(), epoch, recycle_only, look: Default::default() });
                })));
            }
        }
    }
    let cats: Vec<CatSel> = Category::all().iter().filter(|c| **c != Category::RecycleBin).map(|&cat| CatSel { cat, targets: vec![target(1)] }).collect();
    for capped in [true, false] {
        let (cats, vols) = (cats.clone(), handlers.clone());
        ask.push((format!("clean up {capped}"), Box::new(move |run| {
            let items = cats.iter().enumerate().map(|(i, _)| vec![if i == 0 { Assessed { target: target(1), verdict: Verdict::Warn(vec!["mail store".into()]) } } else { Assessed { target: target(1), verdict: Verdict::Allowed } }]).collect();
            run.app.pro.clean.pending = Some(CleanPending { id: 1, cats: cats.clone(), vols: vols.clone(), drive: "Q:".into(), bin_bytes: Some(7 << 20), ack: false, assessed: Some(CleanAssess { id: 1, items, bin_capped: capped }), epoch, procs: Vec::new() });
        })));
    }
    for mode in [Mode::Recycle, Mode::Permanent] {
        ask.push((format!("skipped {mode:?}"), Box::new(move |run| {
            run.app.pro.del.result = Some(("made up".into(), Report { deleted: vec![target(1)], skipped: vec![(target(2), "no longer exists".into()), (target(3), "made up".into())], freed: 1, mode }));
        })));
    }
    ask.push(("stop the scan".into(), Box::new(|run| run.app.pro.disk_confirm_stop = true)));
    let mut dialogs = BTreeSet::new();
    for (name, open) in ask {
        run.app.page = if name == "stop the scan" { Page::DiskSpace } else { Page::Settings };
        for size in [(900.0, 600.0), (1366.0, 768.0)] {
            let frame = |run: &mut Run, language: &str, system: Lang| -> Vec<Drawn> {
                (run.app.settings.appearance.language, run.app.system_lang) = (language.into(), system);
                load(&mut run.app.pro.volumes, &vols);
                put(&mut run.app.pro.del.rules, Ok(Default::default()));
                let behind: BTreeSet<String> = run.settled(size).into_iter().map(|d| d.text).collect();
                open(run);
                let drawn: Vec<Drawn> = run.settled(size).into_iter().filter(|d| !behind.contains(&d.text)).collect();
                let pro = &mut run.app.pro;
                (pro.del.pending, pro.clean.pending, pro.del.result, pro.disk_confirm_stop) = (None, None, None, false);
                reading.borrow_mut().take();
                run.settled(size);
                assert!(!drawn.is_empty() && !run.app.pro.del.job.is_loading(), "{name} did not open");
                drawn
            };
            let (en, de, marked) = (frame(run, "en", Lang::En), frame(run, "de", Lang::En), frame(run, "system", Lang::Marked));
            wrong.extend(left_english(&de, &en).into_iter().filter(|t| !own(t)).map(|t| format!("{name} at {size:?}: still English: {t:?}")));
            let known = collisions(&en, size);
            wrong.extend(collisions(&de, size).into_iter().filter(|t| !known.contains(t)).map(|t| format!("{name} at {size:?}: {t}")));
            wrong.extend(unmarked(&marked).into_iter().filter(|t| !own(&outside(t))).map(|t| format!("{name} at {size:?}: not from the table: {t:?}")));
            assert!(de.iter().all(|d| !d.text.contains('*')), "{name}: {de:?}");
            dialogs.extend(de.into_iter().map(|d| d.text));
        }
    }
    run.app.page = Page::Settings;
    (run.app.settings.appearance.language, run.app.system_lang) = ("de".into(), Lang::En);
    for want in [
        "Die Elemente werden endg\u{fc}ltig gel\u{f6}scht. Das l\u{e4}sst sich nicht r\u{fc}ckg\u{e4}ngig machen.", "In den Papierkorb verschieben", "Stattdessen alle endg\u{fc}ltig l\u{f6}schen\u{2026}", "Risiko verstanden", "Wird \u{fc}bersprungen", "Weiter scannen",
        "Systemordner von Windows (f\u{fc}hrt zu Q:\\up.made)", "wird endg\u{fc}ltig gel\u{f6}scht", "Existiert nicht mehr",
    ] {
        assert!(dialogs.contains(want), "{want:?} was never drawn: {dialogs:#?}");
    }
    // A long description of a row gives way; the tooltip of the row has it as a whole. On a narrow card the size of a drive gives way.
    const LONG: [&str; 12] = ["Dateien ab 256 MB", "Unver\u{e4}ndert seit 3 Jahren; wann", "Archiv, unver\u{e4}ndert", "1 Element \u{2022} Erst", "2 Elemente \u{2022} Unbedenklich", "Liest Dateien auf diesem PC", "\u{201e}Downloads\u{201c} und Desktop nicht", " Wechselbar", "Alte Versionen von Updates", "Installationsdateien, Archive und", "Gleicher Inhalt; eine Kopie", "Ordner mit App-Daten"];
    let details = Category::all().iter().map(|&c| tmop::ui::disk_cleanup::category_detail(Lang::De, c, tmop::platform::OS));
    let long: Vec<String> = LONG.into_iter().chain(details).map(|l| format!("shortened: \"{l}")).collect();
    wrong.retain(|w| !long.iter().any(|l| w.contains(l)));
    finished(wrong, all, &["Speicherplatz", "Analysieren", "Kandidaten", "Mit Unterordnern", "Typen", "Als Administrator neu starten", "AUFR\u{c4}UMKANDIDATEN", "Unbedenklich entfernbar", "Erst pr\u{fc}fen", "Eigene Entscheidung", "Nichts gefunden", "Zuerst scannen", "gerade eben"]);
}

/// A group of pages and what draws them.
type Page0 = fn(&mut Run, &Path);

/// Everything the test looks at, in parts that take about the same time. Each part runs in a process and an app of its own, all
/// at the same time: one after the other they took 13 minutes on a CI runner. The order within a part matters where a page shows
/// what an earlier one left, like the selected process in the one with old values.
const PARTS: &[&[(&str, Page0)]] = &[
    &[
        ("the_setting", |run, _| the_setting(run)),
        ("the_sidebar", |run, _| the_sidebar(run)),
        ("the_bars", |run, _| the_bars(run)),
        ("the_popout", |run, _| the_popout(run)),
        ("the_appearance_section", |run, _| the_appearance_section(run)),
        ("the_other_sections", |run, _| the_other_sections(run)),
        ("the_summary", |run, _| the_summary(run)),
        ("the_summary_everywhere", |run, _| the_summary_everywhere(run)),
        ("the_docker_details", |run, _| the_docker_details(run)),
        ("the_language_changes_while_tmop_runs", |run, _| the_language_changes_while_tmop_runs(run)),
        ("files_stay_english", files_stay_english),
    ],
    &[
        ("the_first_table", |run, _| the_first_table(run)),
        ("the_processes", |run, _| the_processes(run)),
        ("the_process_dialogs", |run, _| the_process_dialogs(run)),
        ("the_performance_page", |run, _| the_performance_page(run)),
        ("the_connections_page", |run, _| the_connections_page(run)),
        ("the_power_page", |run, _| the_power_page(run)),
        ("old_values", |run, _| old_values(run)),
        ("the_compact_mode", |run, _| the_compact_mode(run)),
        ("the_recorder_page", |run, _| the_recorder_page(run)),
    ],
    &[
        ("the_findings_page", |run, _| the_findings_page(run)),
        ("the_apps_page", |run, _| the_apps_page(run)),
        ("the_benchmarks_page", |run, _| the_benchmarks_page(run)),
        ("the_inventory_pages", |run, _| the_inventory_pages(run)),
        ("the_games", |run, _| the_games(run)),
        ("the_day_history", the_day_history),
        ("the_drivers_page", |run, _| the_drivers_page(run)),
        ("the_docker_page", |run, _| the_docker_page(run)),
    ],
    &[
        ("the_disk_space_page", the_disk_space_page),
    ],
];

/// Set in the process of a part: the number of the part, and the file it writes its English texts to.
const PART: &str = "TMOP_TEST_LANGUAGE_PART";
const PART_ENGLISH: &str = "TMOP_TEST_LANGUAGE_ENGLISH";

fn new_run(home: &TempDir) -> Run {
    assert!(home.is_dir(), "the app reads its folders when it starts");
    let ctx = egui::Context::default();
    let app = new_app(&ctx);
    assert_eq!(app.lang(), Lang::En, "the default");
    let mut run = Run { ctx, app, icons: Vec::new(), copied: Vec::new(), lang: Lang::En, page: String::new(), age: Age::Now, margin: MARGIN, english: BTreeMap::new() };
    run.settled(SIZES[1]);
    run
}

/// One part, in its own process.
fn a_part(part: usize, english: &Path) {
    let home = private_env();
    let mut run = new_run(&home);
    if part > 0 {
        // What the appearance section, in the first part, leaves.
        run.app.settings.appearance.theme = "dark".into();
    }
    for (name, look) in PARTS[part] {
        let began = std::time::Instant::now();
        look(&mut run, home.path());
        println!("{name}: {:.1} s", began.elapsed().as_secs_f32());
    }
    nothing_opened(&mut run);
    std::fs::write(english, serde_json::to_vec(&run.english).unwrap()).unwrap();
}

#[test]
fn the_pages_speak_german() {
    if let Some(part) = std::env::var_os(PART) {
        return a_part(part.to_str().unwrap().parse().unwrap(), Path::new(&std::env::var_os(PART_ENGLISH).unwrap()));
    }
    let dir = TempDir::new("language-parts");
    let file = |part: usize| dir.join(format!("{part}.json"));
    let parts: Vec<_> = (0..PARTS.len())
        .map(|part| {
            let mut c = std::process::Command::new(std::env::current_exe().unwrap());
            c.args(["the_pages_speak_german", "--exact", "--nocapture"]).env(PART, part.to_string()).env(PART_ENGLISH, file(part));
            std::thread::spawn(move || c.output().unwrap())
        })
        .collect();
    // All of them are waited for, so that one that fails leaves no other behind and every failure is shown.
    let done: Vec<_> = parts.into_iter().map(|p| p.join().unwrap()).collect();
    let mut failed = Vec::new();
    let mut english = BTreeMap::<String, BTreeSet<String>>::new();
    for (part, out) in done.iter().enumerate() {
        println!("part {part}:\n{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        // A part that ran nothing would pass too, but it writes no file.
        match std::fs::read(file(part)) {
            Ok(texts) if out.status.success() => {
                for (page, texts) in serde_json::from_slice::<BTreeMap<String, BTreeSet<String>>>(&texts).unwrap() {
                    english.entry(page).or_default().extend(texts);
                }
            }
            _ => failed.push(part),
        }
    }
    assert!(failed.is_empty(), "these parts failed, see above: {failed:?}");
    if cfg!(windows) {
        english_is_unchanged(&english);
    }
}
