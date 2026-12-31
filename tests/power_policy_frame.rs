//! The policy table of *Power & Freq* in the real app, without a window, at narrow widths and
//! with the longest values the readers give (rule 241, #424). The power reading is made up.
//!
//! One test in a file of its own: it points this process at a scratch folder, a Docker host
//! nobody listens on and a pipe name of its own, before the app reads any of them.

use eframe::egui::{self, pos2, Event, Rect, Shape};
use std::time::Duration;
use tmop::pro::power::{describe, parse, PolicyRow, PolicyValue, PowerInfo, Setting};
use tmop::settings::Settings;
use tmop::testenv::TempDir;
use tmop::ui::{App, Launch, Page};

/// The smallest window TMOP allows and a few wider ones, high enough for the whole page, as what
/// is scrolled out of view cannot be judged.
const SIZES: [(f32, f32); 5] = [(900.0, 1600.0), (1000.0, 1600.0), (1100.0, 1600.0), (1200.0, 1600.0), (1366.0, 1600.0)];

/// Private folders for everything the app reads or writes.
fn private_env() -> TempDir {
    let home = TempDir::new("power-policy");
    std::fs::create_dir_all(home.join("docker")).unwrap();
    for name in ["LOCALAPPDATA", "APPDATA", "HOME", "XDG_CONFIG_HOME", "XDG_DATA_HOME", "XDG_CACHE_HOME"] {
        std::env::set_var(name, home.path());
    }
    std::env::set_var("DOCKER_CONFIG", home.join("docker"));
    std::env::set_var("DOCKER_HOST", "tcp://127.0.0.1:1");
    std::env::set_var("TMOP_TASKMGR_PIPE", format!("tmop-power-policy-{}", std::process::id()));
    home
}

/// Windows: the six rows of its reader, with the value number `v` of each setting as
/// [`describe`] words it, on both power sources. `v` walks through every value of the boost mode.
fn windows_rows(v: u32) -> Vec<PolicyRow> {
    let of = |setting, ac, dc| PolicyRow { setting, ac: describe(setting, ac), dc: describe(setting, dc) };
    let boost = |v: u32| v % 8; // 0 to 6 have a name, 7 is "Unknown"
    vec![
        of(Setting::MinState, 100, 100),
        of(Setting::MaxState, 100, 100),
        of(Setting::EnergyPreference, [0, 50, 100][v as usize % 3], [100, 50, 0][v as usize % 3]),
        of(Setting::BoostMode, boost(v), boost(v + 1)),
        of(Setting::Cooling, v % 2, (v + 1) % 2),
        of(Setting::SleepAfter, 18_000, 1_740),
    ]
}

/// Linux: the rows of the cpufreq reader for a machine whose policies differ in everything they
/// can, with the names the kernel has for governors and energy preferences.
fn linux_rows() -> Vec<PolicyRow> {
    let governors = ["performance", "powersave", "userspace", "ondemand", "conservative", "schedutil"];
    let preferences = ["default", "performance", "balance_performance", "balance_power", "power"];
    let drivers = ["intel_pstate", "intel_cpufreq", "amd-pstate-epp", "amd-pstate", "acpi-cpufreq", "cppc_cpufreq"];
    let readers: Vec<_> = (0..6)
        .map(|i| {
            move |key: &str| {
                Some(match key {
                    "scaling_driver" => drivers[i].to_string(),
                    "scaling_governor" => governors[i].to_string(),
                    "energy_performance_preference" => preferences[i % 5].to_string(),
                    "scaling_min_freq" => "400000".to_string(),
                    "scaling_max_freq" => "5700000".to_string(),
                    _ => return None,
                })
            }
        })
        .collect();
    let refs: Vec<parse::Attr> = readers.iter().map(|f| f as parse::Attr).collect();
    parse::cpufreq_policy(&refs, &|k| (k == "boost").then(|| "0".to_string()))
}

/// macOS: the rows of the `pmset` reader, times and switches on both power sources.
fn mac_rows() -> Vec<PolicyRow> {
    let source = |v: &[(&str, &str)]| v.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect::<Vec<_>>();
    let values = source(&[("sleep", "0"), ("displaysleep", "180"), ("disksleep", "10"), ("lowpowermode", "1"), ("powernap", "0"), ("womp", "1")]);
    parse::pmset_policy(&[("AC Power".into(), values.clone()), ("Battery Power".into(), values)])
}

struct Run {
    ctx: egui::Context,
    app: App,
    info: PowerInfo,
}

/// A text of a frame: what it says (whole, also when drawn cut), where its ink is, what it may be
/// drawn in and whether it ends in an ellipsis.
struct Drawn {
    text: String,
    ink: Rect,
    clip: Rect,
    cut: bool,
}

fn texts(shape: &Shape, clip: Rect, out: &mut Vec<Drawn>) {
    match shape {
        Shape::Vec(v) => v.iter().for_each(|s| texts(s, clip, out)),
        Shape::Text(t) if !t.galley.text().trim().is_empty() => out.push(Drawn { text: t.galley.text().to_string(), ink: shape.visual_bounding_rect(), clip, cut: t.galley.elided }),
        _ => {}
    }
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
        let launch = Launch { shot, start_page: Some(Page::PowerFreq), ..Default::default() };
        let mut app = App::new(&eframe::CreationContext::_new_kittest(ctx.clone()), s, String::new(), launch);
        app.caps.inventory = true;
        app.page = Page::PowerFreq;
        Self { ctx, app, info: PowerInfo::default() }
    }

    /// Puts the made-up reading into the page's loader, so the page does not read this computer.
    fn load(&mut self) {
        let power = &mut self.app.pro.power;
        if power.ok() != Some(&self.info) || power.stale(Duration::from_secs(1)) {
            let info = self.info.clone();
            power.start(move || Ok(info));
            while power.is_loading() {
                power.poll();
                std::thread::sleep(Duration::from_millis(1));
            }
        }
    }

    fn frame(&mut self, size: (f32, f32), events: Vec<Event>) -> Vec<Drawn> {
        self.load();
        let time = Some(self.ctx.input(|i| i.time) + 1.0);
        let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), size.into())), time, max_texture_side: Some(4096), events, ..Default::default() };
        let app = &mut self.app;
        let mut out = self.ctx.run_ui(input, |ui| eframe::App::ui(app, ui, &mut eframe::Frame::_new_kittest()));
        out.textures_delta.clear();
        let mut drawn = Vec::new();
        out.shapes.iter().for_each(|s| texts(&s.shape, s.clip_rect, &mut drawn));
        drawn
    }

    /// The window at rest.
    fn settled(&mut self, size: (f32, f32)) -> Vec<Drawn> {
        for _ in 0..3 {
            self.frame(size, Vec::new());
        }
        self.frame(size, Vec::new())
    }
}

/// What is wrong with the table of `rows` in a frame: a name or value that is missing, over
/// another text or past the edge of the window.
fn wrong(drawn: &[Drawn], rows: &[PolicyRow], width: f32) -> Vec<String> {
    let cells: Vec<String> = rows.iter().flat_map(|r| [r.setting.name().to_string(), r.ac.text(), r.dc.text()]).filter(|c| !c.is_empty()).collect();
    let mut out = Vec::new();
    for cell in &cells {
        if !drawn.iter().any(|d| d.text == *cell) {
            out.push(format!("not drawn: {cell:?}"));
        }
    }
    for (i, a) in drawn.iter().enumerate() {
        if !cells.contains(&a.text) {
            continue;
        }
        if a.ink.right() > a.clip.right().min(width) + 0.5 || a.ink.left() < a.clip.left() - 0.5 {
            out.push(format!("past the edge: {:?}", a.text));
        }
        for (j, b) in drawn.iter().enumerate() {
            if i != j && a.ink.shrink(1.0).intersects(b.ink.shrink(1.0)) {
                out.push(format!("over each other: {:?} at {:?} and {:?} at {:?}", a.text, a.ink, b.text, b.ink));
            }
        }
    }
    out
}

#[test]
fn the_policy_table_holds_the_longest_values_at_narrow_widths() {
    let _home = private_env();
    let mut run = Run::new();
    let mut cases: Vec<(String, Vec<PolicyRow>)> = (0..8).map(|v| (format!("Windows, value {v}"), windows_rows(v))).collect();
    cases.push(("Linux".into(), linux_rows()));
    cases.push(("macOS".into(), mac_rows()));
    let mut all = Vec::new();
    for (name, rows) in &cases {
        assert_eq!(rows.len(), 6, "{name}: all rows of the reader");
        run.info = PowerInfo { scheme_name: "Balanced".into(), policy: rows.clone(), ..Default::default() };
        for size in SIZES {
            let drawn = run.settled(size);
            all.extend(wrong(&drawn, rows, size.0).into_iter().map(|w| format!("{name} at {}: {w}", size.0)));
        }
    }
    assert!(all.is_empty(), "{}", all.join("\n"));

    // A value that does not fit in two lines either is cut, and pointing at it shows it whole:
    // the longest of Windows with a long one beside it, and a long list of Linux.
    let list = ["a_value_of_many_words"; 12].join(", ");
    let linux = vec![PolicyRow { setting: Setting::Governor, ac: PolicyValue::Figure(list.clone()), dc: PolicyValue::Empty }];
    for (rows, long) in [(windows_rows(5), describe(Setting::BoostMode, 6).text()), (linux, list)] {
        run.info = PowerInfo { policy: rows.clone(), ..Default::default() };
        run.frame(SIZES[0], vec![Event::PointerGone]);
        let drawn = run.settled(SIZES[0]);
        assert_eq!(wrong(&drawn, &rows, SIZES[0].0), Vec::<String>::new());
        let cell = drawn.iter().find(|d| d.text == long).unwrap();
        assert!(cell.cut, "too long for its cell: {long:?}");
        run.frame(SIZES[0], vec![Event::PointerMoved(cell.ink.center())]);
        let hovered = run.settled(SIZES[0]);
        assert!(hovered.iter().any(|d| d.text == long && !d.cut), "the tooltip has the whole value: {long:?}");
    }
}
