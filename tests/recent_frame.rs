//! The *Recent* view of Disk Space in the real app, without a window (rules 303 and 304): Restore is pressed, and the file is at
//! its old place. The bin is a folder of this test, never the one of this computer.
//!
//! One test in a file of its own: it points this process at a scratch folder, a Docker host nobody listens on and a pipe name of
//! its own, before the app reads any of them.
#![cfg(any(windows, target_os = "linux"))]

use eframe::egui::{self, pos2, Event, PointerButton, Pos2, Rect, Shape};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use tmop::pro::recent::{self, Held, Item, Origin, State, What};
use tmop::pro::Loader;
use tmop::settings::Settings;
use tmop::testenv::TempDir;
use tmop::ui::disk_cleanup::DiskMode;
use tmop::ui::{App, Launch, Page};

const SIZE: (f32, f32) = (1366.0, 900.0);

fn private_env() -> TempDir {
    let home = TempDir::new("recent-page");
    std::fs::create_dir_all(home.join("docker")).unwrap();
    for name in ["LOCALAPPDATA", "APPDATA", "HOME", "XDG_CONFIG_HOME", "XDG_DATA_HOME", "XDG_CACHE_HOME"] {
        std::env::set_var(name, home.path());
    }
    std::env::set_var("DOCKER_CONFIG", home.join("docker"));
    std::env::set_var("DOCKER_HOST", "tcp://127.0.0.1:1");
    std::env::set_var("TMOP_TASKMGR_PIPE", format!("tmop-recent-{}", std::process::id()));
    home
}

fn put<T: Send + 'static>(loader: &mut Loader<T>, what: T) {
    loader.start(move || Ok(what));
    while loader.is_loading() {
        loader.poll();
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// A file that is in a made-up bin in `dir`, and was at `original`.
fn in_a_bin(dir: &Path, n: u8, original: PathBuf) -> Held {
    std::fs::create_dir_all(dir).unwrap();
    let (item, record) = if cfg!(windows) { (format!("$R{n}"), format!("$I{n}")) } else { (format!("{n}"), format!("{n}.trashinfo")) };
    let (item, record) = (dir.join(item), dir.join(record));
    std::fs::write(&item, [n]).unwrap();
    #[cfg(windows)]
    let deleted = {
        let path: Vec<u16> = original.to_str().unwrap().encode_utf16().chain([0]).collect();
        // 2026-12-31 12:00:00 UTC, whatever it is here.
        let mut b: Vec<u8> = [2u64, 1, 134_117_712_000_000_000].iter().flat_map(|x| x.to_le_bytes()).collect();
        b.extend((path.len() as u32).to_le_bytes());
        b.extend(path.iter().flat_map(|c| c.to_le_bytes()));
        std::fs::write(&record, b).unwrap();
        let t = std::time::UNIX_EPOCH + Duration::from_secs(13_411_771_200 - 11_644_473_600);
        recent::secs(&format!("{}:00", tmop::pro::diskspace::local_stamp(t))).unwrap()
    };
    #[cfg(not(windows))]
    let deleted = {
        std::fs::write(&record, format!("[Trash Info]\nPath={}\nDeletionDate=2026-12-31T12:00:00\n", original.display())).unwrap();
        recent::secs("2026-12-31T12:00:00").unwrap()
    };
    Held { original, deleted, item, record }
}

struct Run {
    ctx: egui::Context,
    app: App,
}

impl Run {
    fn frame(&mut self, events: Vec<Event>) -> Vec<(String, Rect)> {
        fn texts(s: &Shape, out: &mut Vec<(String, Rect)>) {
            match s {
                Shape::Vec(v) => v.iter().for_each(|s| texts(s, out)),
                Shape::Text(t) => out.push((t.galley.text().to_string(), s.visual_bounding_rect())),
                _ => {}
            }
        }
        let time = Some(self.ctx.input(|i| i.time) + 0.1);
        let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), SIZE.into())), time, max_texture_side: Some(4096), events, ..Default::default() };
        let app = &mut self.app;
        let mut out = self.ctx.run_ui(input, |ui| eframe::App::ui(app, ui, &mut eframe::Frame::_new_kittest()));
        out.textures_delta.clear();
        let mut seen = Vec::new();
        out.shapes.iter().for_each(|s| texts(&s.shape, &mut seen));
        seen
    }

    fn click(&mut self, at: Pos2) {
        let button = |pressed| Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Default::default() };
        self.frame(vec![Event::PointerMoved(at)]);
        self.frame(vec![button(true)]);
        self.frame(vec![button(false)]);
    }

    /// Frames until `text` is drawn: where, and all the texts of that frame.
    fn until(&mut self, text: &str) -> (Rect, Vec<String>) {
        let began = Instant::now();
        loop {
            let seen = self.frame(Vec::new());
            if let Some((_, r)) = seen.iter().find(|(t, _)| t == text) {
                return (*r, seen.iter().map(|(t, _)| t.clone()).collect());
            }
            assert!(began.elapsed() < Duration::from_secs(30), "{text:?} does not come: {seen:?}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

#[test]
fn restore_puts_files_back() {
    let home = private_env();
    let ctx = egui::Context::default();
    let mut s = Settings::default();
    s.general.update_speed = "paused".into();
    s.general.check_for_updates = false;
    s.docker.hide_page = true;
    s.docker.engine_update_check = false;
    s.popout.mode = "off".into();
    let shot = tmop::shot::Plan::parse(&["--screenshot=unused.png".to_string(), "--wait=3600".to_string()]).unwrap();
    let launch = Launch { shot, start_page: Some(Page::DiskSpace), ..Default::default() };
    let app = App::new(&eframe::CreationContext::_new_kittest(ctx.clone()), s, String::new(), launch);
    let mut run = Run { ctx, app };
    run.app.pro.del.delete_safe = true;
    run.app.pro.del.elevated = Some(true);
    put(&mut run.app.pro.volumes, Vec::new());

    // Three files of one press, the place of one of them is taken; and the log as the press wrote it.
    let base = std::fs::canonicalize(home.path()).unwrap();
    let base = PathBuf::from(base.to_str().unwrap().trim_start_matches(r"\\?\"));
    let old = |n: u8| base.join("old").join(format!("{n}.made"));
    std::fs::create_dir(base.join("old")).unwrap();
    std::fs::write(old(2), b"new").unwrap();
    let job = recent::Job::now(Origin::Candidates);
    let stamp = tmop::pro::display_stamp();
    let started = recent::secs(&stamp).unwrap();
    let held: Vec<Held> = (0..3).map(|n| in_a_bin(&base.join("bin"), n, old(n))).collect();
    let log = tmop::pro::diskdelete::default_log();
    assert!(log.starts_with(home.path()));
    std::fs::create_dir_all(log.parent().unwrap()).unwrap();
    let lines: Vec<String> = held.iter().map(|h| recent::job_line(&stamp, tmop::pro::diskdelete::Mode::Recycle, &job, 1, &Ok(()), &h.original)).collect();
    std::fs::write(&log, lines.join("\n") + "\n").unwrap();
    let items = held.iter().map(|h| Item { what: What::Path(h.original.clone()), size: 1, count: 1, state: State::InBin(h.clone()) }).collect();
    // `Job::now` and `stamp` can be a second apart; the run has the time of the job.
    let run_start = recent::secs(&lines[0].split(['\t', ' ']).nth(4).unwrap()[..19]).unwrap();
    assert!(started - run_start <= 1);
    put(&mut run.app.pro.recent.list, vec![recent::Run { started: run_start, origin: Some(Origin::Candidates), items }]);
    run.app.pro.disk_mode = DiskMode::Recent;

    let (at, _) = run.until("Restore");
    run.click(at.center());
    // The same frame says why the third stayed. Later ones may have the list read anew, and the real bin does not hold it.
    let (_, texts) = run.until("2 of 3 items put back");
    assert!(texts.iter().any(|t| t.starts_with("a file with this name is already at the old place")), "{texts:?}");
    assert_eq!([0, 1, 2].map(|n| std::fs::read(old(n)).unwrap()), [vec![0], vec![1], b"new".to_vec()]);
    let text = std::fs::read_to_string(&log).unwrap();
    assert_eq!(text.matches("\trestore ").count(), 3, "{text}");
    assert_eq!(text.lines().filter(|l| l.contains("\trestore ") && l.contains("\tok\t")).count(), 2, "{text}");

    // The list is read again: what came back stays marked, from the log alone.
    while run.app.pro.recent.list.is_loading() || run.app.pro.recent.stale {
        run.frame(Vec::new());
        std::thread::sleep(Duration::from_millis(5));
    }
    let states: Vec<State> = run.app.pro.recent.list.ok().unwrap()[0].items.iter().map(|i| i.state.clone()).collect();
    assert_eq!(states[..2], [State::Restored, State::Restored], "{states:?}");
}
