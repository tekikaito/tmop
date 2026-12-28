//! Frames of the real window, drawn without a window, with the triangle that marks a graph's
//! current value looked for among the shapes (#413, rule 230).
//!
//! One test in a file of its own: it points this process at a scratch folder, at a made-up
//! Docker engine on a port of this process and at a pipe name of its own, before the app reads
//! any of them. No real engine is asked.

use eframe::egui::{self, epaint::ClippedShape, pos2, Color32, Pos2, Rect, Shape};
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::time::{Duration, Instant};
use tmop::settings::Settings;
use tmop::ui::theme::{Palette, DARK, LIGHT};
use tmop::ui::{App, Launch, Page};

const WINDOW: Rect = Rect { min: pos2(0.0, 0.0), max: pos2(1800.0, 1100.0) };
const ID: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
/// Longest wait for something the engine or the sampler has to deliver first.
const PATIENCE: Duration = Duration::from_secs(30);

/// A Docker engine with one running container, as far as the Docker page asks. Returns its port.
fn fake_engine() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            std::thread::spawn(move || answer(stream));
        }
    });
    port
}

fn answer(mut out: TcpStream) {
    let mut lines = BufReader::new(out.try_clone().unwrap()).lines();
    while let Some(Ok(request)) = lines.next() {
        // The headers; no request TMOP sends here has a body.
        for header in lines.by_ref() {
            if header.map_or(true, |h| h.is_empty()) {
                break;
            }
        }
        let path = request.split_whitespace().nth(1).unwrap_or("").split('?').next().unwrap_or("").to_string();
        let done = if path.ends_with("/stats") {
            stats(&mut out)
        } else if path.ends_with("/events") {
            // Open and silent, as an engine where nothing happens.
            let _ = out.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nTransfer-Encoding: chunked\r\n\r\n");
            std::thread::sleep(PATIENCE * 4);
            return;
        } else {
            let (status, body) = if path.ends_with("/_ping") {
                ("200 OK", "OK".to_string())
            } else if path.ends_with("/version") {
                ("200 OK", r#"{"Version":"27.0.0","ApiVersion":"1.46","Os":"linux"}"#.to_string())
            } else if path.ends_with("/info") {
                ("200 OK", r#"{"OSType":"linux","NCPU":4,"MemTotal":8589934592}"#.to_string())
            } else if path.ends_with("/containers/json") {
                ("200 OK", format!(r#"[{{"Id":"{ID}","Names":["/web"],"Image":"web:1","State":"running","Status":"Up 1 minute","Created":1700000000}}]"#))
            } else if path.ends_with("/volumes") {
                ("200 OK", r#"{"Volumes":[]}"#.to_string())
            } else if path.ends_with("/images/json") || path.ends_with("/networks") {
                ("200 OK", "[]".to_string())
            } else {
                ("404 Not Found", r#"{"message":"not here"}"#.to_string())
            };
            write!(out, "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nApi-Version: 1.46\r\nContent-Length: {}\r\n\r\n{body}", body.len())
        };
        if done.is_err() {
            return;
        }
    }
}

/// The stats stream: one sample a second, every figure moving, until TMOP hangs up.
fn stats(out: &mut TcpStream) -> std::io::Result<()> {
    out.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nTransfer-Encoding: chunked\r\n\r\n")?;
    for n in 1u64.. {
        let at = |n: u64| format!("2026-01-01T00:{:02}:{:02}Z", n / 60 % 60, n % 60);
        let cpu = |n: u64| format!(r#"{{"cpu_usage":{{"total_usage":{}}},"system_cpu_usage":{},"online_cpus":4}}"#, n * 500_000_000, n * 4_000_000_000);
        let (io, sample) = (n * 100_000, format!(r#"{{"read":"{}","preread":"{}","id":"{ID}""#, at(n), at(n - 1)));
        let line = format!(
            r#"{sample},"cpu_stats":{},"precpu_stats":{},"memory_stats":{{"usage":268435456,"limit":1073741824}},"networks":{{"eth0":{{"rx_bytes":{io},"tx_bytes":{io}}}}},"blkio_stats":{{"io_service_bytes_recursive":[{{"major":8,"minor":0,"op":"read","value":{io}}},{{"major":8,"minor":0,"op":"write","value":{io}}}]}},"pids_stats":{{"current":3}}}}"#,
            cpu(n),
            cpu(n - 1),
        ) + "\n";
        write!(out, "{:x}\r\n{line}\r\n", line.len())?;
        std::thread::sleep(Duration::from_secs(1));
    }
    Ok(())
}

/// Private folders for everything the app reads or writes, and the made-up engine as Docker.
fn private_env(port: u16) -> std::path::PathBuf {
    let home = std::env::temp_dir().join(format!("tmop-graph-marker-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    std::fs::create_dir_all(home.join("docker")).unwrap();
    for name in ["LOCALAPPDATA", "APPDATA", "HOME", "XDG_CONFIG_HOME", "XDG_DATA_HOME", "XDG_CACHE_HOME"] {
        std::env::set_var(name, &home);
    }
    std::env::set_var("DOCKER_CONFIG", home.join("docker"));
    std::env::set_var("DOCKER_HOST", format!("tcp://127.0.0.1:{port}"));
    std::env::remove_var("DOCKER_CONTEXT");
    std::env::set_var("TMOP_TASKMGR_PIPE", format!("tmop-graph-marker-{}", std::process::id()));
    home
}

fn app(ctx: &egui::Context) -> App {
    let mut s = Settings::default();
    s.appearance.theme = "dark".into();
    s.general.update_speed = "medium".into();
    s.general.check_for_updates = false;
    s.docker.engine_update_check = false;
    s.popout.mode = "off".into();
    // A screenshot run (none is taken this early) has no tray icon and no shortcut.
    let shot = tmop::shot::Plan::parse(&["--screenshot=unused.png".to_string(), "--wait=3600".to_string()]).unwrap();
    let launch = Launch { shot, start_page: Some(Page::Docker), ..Default::default() };
    App::new(&eframe::CreationContext::_new_kittest(ctx.clone()), s, String::new(), launch)
}

fn frame(ctx: &egui::Context, app: &mut App, events: Vec<egui::Event>) -> Vec<ClippedShape> {
    let time = Some(ctx.input(|i| i.time) + 0.1);
    let input = egui::RawInput { screen_rect: Some(WINDOW), time, events, max_texture_side: Some(4096), ..Default::default() };
    let mut out = ctx.run_ui(input, |ui| eframe::App::ui(app, ui, &mut eframe::Frame::_new_kittest()));
    out.textures_delta.clear();
    out.shapes
}

/// Frames until `found` likes one.
fn frames_until(ctx: &egui::Context, app: &mut App, what: &str, found: impl Fn(&[ClippedShape]) -> bool) -> Vec<ClippedShape> {
    let start = Instant::now();
    loop {
        let shapes = frame(ctx, app, Vec::new());
        if found(&shapes) {
            return shapes;
        }
        assert!(start.elapsed() < PATIENCE, "no frame with {what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Every shape, those inside a `Shape::Vec` included.
fn flat(shapes: &[ClippedShape]) -> Vec<&Shape> {
    fn add<'a>(shape: &'a Shape, out: &mut Vec<&'a Shape>) {
        match shape {
            Shape::Vec(list) => list.iter().for_each(|s| add(s, out)),
            s => out.push(s),
        }
    }
    let mut out = Vec::new();
    shapes.iter().for_each(|s| add(&s.shape, &mut out));
    out
}

/// The colours of the current-value triangles: 6 wide and 8 high, pointing left.
fn markers(shapes: &[ClippedShape]) -> Vec<Color32> {
    let near = |a: Pos2, b: Pos2| a.distance(b) < 0.01;
    flat(shapes)
        .into_iter()
        .filter_map(|s| match s {
            Shape::Path(p) if p.closed && p.points.len() == 3 => {
                let tip = p.points[0];
                (near(p.points[1], tip + egui::vec2(6.0, -4.0)) && near(p.points[2], tip + egui::vec2(6.0, 4.0))).then_some(p.fill)
            }
            _ => None,
        })
        .collect()
}

/// How many meshes of a trace (line, core, fill) end at the right edge of a graph of `pal`,
/// where a marker would be. A graph is found by its horizontal grid lines; traces are untextured
/// meshes.
fn current_traces(shapes: &[ClippedShape], pal: &Palette) -> usize {
    let all = flat(shapes);
    let grid: Vec<Pos2> = all.iter().filter_map(|s| match s {
        Shape::LineSegment { points: [a, b], stroke } if stroke.color == pal.grid && a.y == b.y => Some(*b),
        _ => None,
    }).collect();
    all.iter()
        .filter(|s| match s {
            Shape::Mesh(m) if m.texture_id == egui::TextureId::default() => {
                let b = m.calc_bounds();
                b.width() > 8.0 && grid.iter().any(|end| (b.right() - end.x).abs() < 3.0 && (b.center().y - end.y).abs() < b.height() + 100.0)
            }
            _ => false,
        })
        .count()
}

/// Where `label` is written.
fn label(shapes: &[ClippedShape], label: &str) -> Option<Pos2> {
    flat(shapes).into_iter().find_map(|s| match s {
        Shape::Text(t) if t.galley.text() == label => Some(s.visual_bounding_rect().center()),
        _ => None,
    })
}

/// The Stats tab of a container, whose graphs `App::graph` builds, marks each of its six current
/// values in the palette's marker colour, dark and light. The Performance page's graphs have no
/// marker.
#[test]
fn the_current_value_marker_is_on_the_graphs_that_have_one() {
    let home = private_env(fake_engine());
    let ctx = egui::Context::default();
    let mut app = app(&ctx);

    frames_until(&ctx, &mut app, "the container", |s| label(s, "web").is_some());
    app.docker.ui.selected_container = Some(ID.to_string());
    app.docker.ui.containers.selected = Some(ID.to_string());
    let shapes = frames_until(&ctx, &mut app, "the Stats tab", |s| label(s, "Stats").is_some());
    let at = label(&shapes, "Stats").unwrap();
    let button = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
    frame(&ctx, &mut app, vec![egui::Event::PointerMoved(at), button(true)]);
    frame(&ctx, &mut app, vec![button(false)]);

    for (theme, pal) in [("dark", DARK), ("light", LIGHT)] {
        app.settings.appearance.theme = theme.into();
        // CPU, memory, two network and two disk traces.
        let shapes = frames_until(&ctx, &mut app, "six markers", |s| markers(s).len() == 6 && current_traces(s, &pal) >= 6);
        assert_eq!(markers(&shapes), [pal.graph_marker(); 6], "{theme}");
    }

    app.page = Page::Performance;
    for (theme, pal) in [("dark", DARK), ("light", LIGHT)] {
        app.settings.appearance.theme = theme.into();
        let shapes = frames_until(&ctx, &mut app, "a live graph on Performance", |s| current_traces(s, &pal) > 0);
        assert_eq!(markers(&shapes), [], "{theme}: Performance");
    }

    drop(app);
    let _ = std::fs::remove_dir_all(home);
}
