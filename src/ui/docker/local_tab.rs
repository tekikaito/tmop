//! Local Docker tab of the Docker page on Linux and macOS, in the place of the Windows Engine
//! tab: which endpoint is in use and what kind of install it is, the engine's facts, the
//! sockets found on this machine and what to do when none answers. Read-only: it starts and
//! installs nothing.

use super::{words, Snap};
use crate::docker::context::{Context, Endpoint};
use crate::docker::local::{self, Candidate, Kind, Reach};
use crate::docker::model::{format_bytes, EngineStatus};
use crate::i18n::Lang;
use crate::platform::{Os, OS};
use crate::tr;
use crate::ui::kit;
use crate::ui::theme::{self, Palette};
use crate::ui::elide;
use crate::ui::widgets::{self, text_fit};
use crate::ui::{App, FrameData};
use eframe::egui::{self, pos2, Align2, Color32, Rect};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// How often the sockets are probed again while the tab is shown.
const RESCAN: Duration = Duration::from_secs(5);
const ROW_H: f32 = 22.0;
/// Height of the sockets card; the guidance card takes the rest of the right column.
const SOCKETS_H: f32 = 230.0;
/// Height of a card besides its content (heading and padding), and the least a sockets card gets.
const HELP_CHROME_H: f32 = 58.0;
const SOCKETS_CHROME_H: f32 = 58.0;
const SOCKETS_MIN_H: f32 = 80.0;

/// A socket that exists on this machine and what connecting to it found.
pub type Found = (Candidate, Reach);

/// Probe results, refreshed on a worker thread so the UI never waits on a socket.
#[derive(Default)]
pub struct LocalTabState {
    found: Arc<Mutex<Option<Vec<Found>>>>,
    running: Arc<AtomicBool>,
    last: Option<Instant>,
}

impl LocalTabState {
    /// With these sockets and no look for others: for a test, which leaves the engines of its PC alone.
    pub fn with(found: Option<Vec<Found>>) -> Self {
        LocalTabState { found: Arc::new(Mutex::new(found)), running: Arc::new(AtomicBool::new(true)), last: None }
    }

    /// Starts a probe when the last one is older than [`RESCAN`] (and none is running).
    fn rescan(&mut self, ctx: &egui::Context) {
        if self.last.is_some_and(|t| t.elapsed() < RESCAN) || self.running.swap(true, Ordering::AcqRel) {
            return;
        }
        self.last = Some(Instant::now());
        let (found, running, ctx) = (self.found.clone(), self.running.clone(), ctx.clone());
        std::thread::spawn(move || {
            let list: Vec<Found> = local::this_machine().into_iter().map(|c| (c.clone(), local::probe(&c.path))).filter(|(_, r)| *r != Reach::Absent).collect();
            *found.lock().unwrap_or_else(|e| e.into_inner()) = Some(list);
            running.store(false, Ordering::Release);
            ctx.request_repaint();
        });
    }

    fn found(&self) -> Option<Vec<Found>> {
        self.found.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

/// What the guidance card says: a sentence or two and, where there is one, a command to copy.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Guidance {
    pub text: String,
    pub command: Option<String>,
}

impl Guidance {
    fn say(text: impl Into<String>, command: Option<&str>) -> Self {
        Guidance { text: text.into(), command: command.map(str::to_string) }
    }
}

/// The advice for this state. `endpoint`: the active context's; `found`: the sockets present.
pub fn guidance(lang: Lang, os: Os, endpoint: Option<&Endpoint>, status: EngineStatus, error: Option<&str>, found: &[Found]) -> Guidance {
    let local_path = match endpoint {
        Some(Endpoint::Unix(p)) => Some(p.as_str()),
        _ => None,
    };
    if status == EngineStatus::Connected {
        return Guidance::say(tr!(lang, local_ok), None);
    }
    if matches!(status, EngineStatus::Connecting | EngineStatus::Unknown) {
        return Guidance::say(tr!(lang, docker_connecting), None);
    }
    if endpoint.is_some() && local_path.is_none() {
        return Guidance::say(tr!(lang, local_is_remote), None);
    }
    let is_active = |c: &Candidate| Some(c.path.to_string_lossy().as_ref()) == local_path;
    let active_reach = found.iter().find(|(c, _)| is_active(c)).map(|(_, r)| r);
    let active_denied = active_reach == Some(&Reach::Denied) || error.is_some_and(|e| e.starts_with("permission denied"));
    if let (true, Some(path)) = (active_denied, local_path) {
        return denied_advice(lang, os, path);
    }
    if let Some((c, _)) = found.iter().find(|(c, r)| *r == Reach::Open && !is_active(c)) {
        let path = c.path.to_string_lossy();
        return Guidance::say(
            tr!(lang, local_other_answers, kind = c.kind.label(), path = path.as_ref()),
            Some(&format!("DOCKER_HOST=unix://{path}")),
        );
    }
    if let Some((c, _)) = found.iter().find(|(_, r)| *r == Reach::Denied) {
        return denied_advice(lang, os, &c.path.to_string_lossy());
    }
    // A socket file without a listener: the engine is installed but stopped.
    let stopped = match (active_reach, local_path) {
        (Some(_), Some(path)) => Some(local::kind_of(path)),
        _ => found.first().map(|(c, _)| c.kind),
    };
    if let Some(kind) = stopped {
        return Guidance::say(tr!(lang, local_stopped, kind = kind.label()), Some(&words::start_hint(lang, kind)));
    }
    match os {
        Os::MacOs => Guidance::say(
            tr!(lang, local_none_mac),
            Some("brew install colima docker && colima start"),
        ),
        _ => Guidance::say(
            tr!(lang, local_none_linux),
            Some("sudo systemctl enable --now docker"),
        ),
    }
}

/// Advice for a socket this user may not open.
fn denied_advice(lang: Lang, os: Os, path: &str) -> Guidance {
    if os == Os::Linux && local::kind_of(path) == Kind::Docker {
        return Guidance::say(
            tr!(lang, local_group_warning, path = path),
            Some(local::DOCKER_GROUP_FIX),
        );
    }
    Guidance::say(tr!(lang, local_not_allowed, path = path), None)
}

/// Draws the Local Docker tab in `rect`.
pub fn show(app: &mut App, ui: &mut egui::Ui, rect: Rect, fd: &FrameData<'_>) {
    let (pal, lang) = (fd.pal, fd.lang);
    app.docker.ui.local_tab.rescan(ui.ctx());
    let found = app.docker.ui.local_tab.found();
    let active = app.active_name();
    let context = app.docker.contexts.iter().find(|c| c.name == active).cloned();
    let snap = &app.docker.ui.snap;
    let p = ui.painter().clone();
    let cols = kit::hsplit(rect, &[1.0, 1.0], 14.0);

    let left = kit::section_card(&p, cols[0], &pal, tr!(lang, docker_local), "");
    let mut items = endpoint_rows(lang, &active, context.as_ref(), snap, &pal);
    if let Some(info) = &snap.info {
        let or_dash = |s: &str| if s.is_empty() { "-".to_string() } else { s.to_string() };
        items.extend([
            (tr!(lang, apps_version).to_string(), tr!(lang, local_version, version = or_dash(&info.server_version), api = or_dash(&info.api_version)), true, None),
            (tr!(lang, engine_os).to_string(), or_dash(&info.os), false, None),
            (tr!(lang, local_platform).to_string(), format!("{}/{}", or_dash(&info.os_type), or_dash(&info.arch)), true, None),
            (tr!(lang, metric_kernel).to_string(), or_dash(&info.kernel), true, None),
            (tr!(lang, engine_cpus).to_string(), info.cpus().text(|v| v.to_string()), true, None),
            (tr!(lang, device_memory).to_string(), info.mem_total().text(format_bytes), true, None),
        ]);
        // Left out when the engine gave neither count (rule 68).
        if let Some(text) = words::running_of_all(lang, info) {
            items.push((tr!(lang, containers).to_string(), text, true, None));
        }
        items.extend([
            (tr!(lang, docker_images).to_string(), info.images().text(|v| v.to_string()), true, None),
            (tr!(lang, engine_storage_driver).to_string(), or_dash(&info.driver), true, None),
        ]);
    }
    let bottom = kit::kv_grid(&p, left, &pal, &items, 130.0, ROW_H);
    if snap.info.is_none() && bottom + 40.0 < left.bottom() {
        let rest = Rect::from_min_max(pos2(left.left(), bottom), left.max);
        kit::empty_state(&p, rest, &pal, tr!(lang, local_later));
    }

    // Sockets on top, the advice below. The advice needs the height of its text (and the command
    // box); in a short window the sockets list gives way (down to a heading and a row).
    let g = guidance(lang, OS, context.as_ref().map(|c| &c.endpoint), snap.status, snap.error.as_deref(), found.as_deref().unwrap_or(&[]));
    let help_w = (cols[1].width() - 44.0).max(40.0);
    let galley = p.layout(g.text, theme::ui(13.0), pal.text, help_w);
    let need_help = HELP_CHROME_H + galley.size().y + if g.command.is_some() { 14.0 + 64.0 } else { 0.0 };
    let want_sockets = SOCKETS_CHROME_H + ROW_H * found.as_ref().map_or(1, |l| l.len().max(1)) as f32;
    let (sockets_h, _) = kit::card_pair_heights(cols[1].height(), 14.0, want_sockets.min(SOCKETS_H), SOCKETS_MIN_H, need_help);
    let right = kit::vsplit(cols[1], &[sockets_h, -1.0], 14.0);
    let sockets = kit::section_card(&p, right[0], &pal, tr!(lang, local_sockets), "");
    match &found {
        None => kit::empty_state(&p, sockets, &pal, tr!(lang, local_looking)),
        Some(list) if list.is_empty() => kit::empty_state(&p, sockets, &pal, tr!(lang, local_no_sockets)),
        Some(list) => socket_rows(&p, sockets, &pal, lang, list),
    }

    let help = kit::section_card(&p, right[1], &pal, tr!(lang, local_what_to_do), "");
    let text_h = galley.size().y;
    p.with_clip_rect(help).galley(help.min, galley, pal.text);
    if let Some(cmd) = g.command {
        let top = help.top() + text_h + 14.0;
        if top + 64.0 <= help.bottom() + 1.0 {
            kit::code_box(ui, lang, Rect::from_min_size(pos2(help.left(), top), egui::vec2(help.width(), 64.0)), &pal, tr!(lang, col_command), &cmd);
        }
    }
}

/// Context, endpoint, kind and connection state of the host in use.
fn endpoint_rows(lang: Lang, active: &str, context: Option<&Context>, snap: &Snap, pal: &Palette) -> Vec<(String, String, bool, Option<Color32>)> {
    let st = theme::status(pal);
    let (state, color) = match snap.status {
        EngineStatus::Connected => (tr!(lang, local_connected).to_string(), st.ok),
        EngineStatus::Unreachable => (snap.error.as_deref().map_or_else(|| tr!(lang, local_not_reachable).into(), |e| words::said(lang, e)), st.warn),
        EngineStatus::Connecting | EngineStatus::Unknown => (tr!(lang, docker_connecting).to_string(), pal.text_faint),
    };
    let (endpoint, kind) = match context.map(|c| &c.endpoint) {
        Some(Endpoint::Unix(p)) => (p.clone(), local::kind_of(p).label().to_string()),
        Some(ep) => (ep.to_host_string(), tr!(lang, local_remote).to_string()),
        None => ("-".to_string(), "-".to_string()),
    };
    let source = if active == "default" {
        if std::env::var("DOCKER_HOST").is_ok_and(|h| !h.trim().is_empty()) {
            tr!(lang, local_default_env).to_string()
        } else {
            tr!(lang, local_default_socket).to_string()
        }
    } else {
        active.to_string()
    };
    vec![
        (tr!(lang, local_context).to_string(), source, false, None),
        (tr!(lang, local_endpoint).to_string(), endpoint, true, None),
        (tr!(lang, local_kind).to_string(), kind, false, None),
        (tr!(lang, conn_state).to_string(), state, false, Some(color)),
    ]
}

/// One row per socket present: the install, its path and what connecting found. The kind and the
/// state take the room they need, so the path keeps the rest (and shows its end when cut).
fn socket_rows(p: &egui::Painter, rect: Rect, pal: &Palette, lang: Lang, list: &[Found]) {
    let st = theme::status(pal);
    let states: Vec<(String, Color32)> = list
        .iter()
        .map(|(_, reach)| match reach {
            Reach::Open => (tr!(lang, local_answers).to_string(), st.ok),
            Reach::Denied => (tr!(lang, local_denied).to_string(), st.danger),
            Reach::Refused => (tr!(lang, docker_why_not_running).to_string(), st.warn),
            Reach::Absent => (tr!(lang, local_absent).to_string(), pal.text_faint),
            Reach::Failed(e) => (words::said(lang, e), st.warn),
        })
        .collect();
    let widest = |widths: &mut dyn Iterator<Item = f32>| widths.fold(0.0_f32, f32::max).ceil();
    let kind_w = (widest(&mut list.iter().map(|(c, _)| widgets::text_width(p, c.kind.label(), theme::ui(13.0)))) + 16.0).clamp(60.0, 150.0);
    let state_w = (widest(&mut states.iter().map(|(s, _)| widgets::text_width(p, s, theme::ui(12.0)))) + 8.0).clamp(60.0, 140.0);
    let mut y = rect.top();
    for ((c, _), (state, color)) in list.iter().zip(&states) {
        if y + ROW_H > rect.bottom() + 1.0 {
            break;
        }
        let mid = y + ROW_H / 2.0;
        text_fit(p, pos2(rect.left(), mid), Align2::LEFT_CENTER, c.kind.label(), theme::ui(13.0), pal.text, kind_w - 8.0);
        let path_w = (rect.width() - kind_w - state_w - 8.0).max(40.0);
        elide::text_fit_path(p, pos2(rect.left() + kind_w, mid), Align2::LEFT_CENTER, &c.path.to_string_lossy(), theme::mono(12.0), pal.text_table(), path_w);
        text_fit(p, pos2(rect.right(), mid), Align2::RIGHT_CENTER, state, theme::ui(12.0), *color, state_w);
        y += ROW_H;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn found(kind: Kind, path: &str, reach: Reach) -> Found {
        (Candidate { kind, path: PathBuf::from(path) }, reach)
    }

    fn unix(p: &str) -> Endpoint {
        Endpoint::Unix(p.into())
    }

    #[test]
    fn connected_needs_no_advice() {
        let g = guidance(Lang::En, Os::Linux, Some(&unix("/var/run/docker.sock")), EngineStatus::Connected, None, &[]);
        assert_eq!(g.command, None);
    }

    #[test]
    fn permission_denied_points_at_the_docker_group_on_linux() {
        let sock = "/var/run/docker.sock";
        let list = [found(Kind::Docker, sock, Reach::Denied)];
        let g = guidance(Lang::En, Os::Linux, Some(&unix(sock)), EngineStatus::Unreachable, None, &list);
        assert_eq!(g.command.as_deref(), Some(local::DOCKER_GROUP_FIX));
        assert!(g.text.contains("docker group"), "{}", g.text);
        // The error text alone is enough (the probe may not have run yet).
        let g = guidance(Lang::En, Os::Linux, Some(&unix(sock)), EngineStatus::Unreachable, Some("permission denied on /var/run/docker.sock: x"), &[]);
        assert_eq!(g.command.as_deref(), Some(local::DOCKER_GROUP_FIX));
        let g = guidance(Lang::En, Os::MacOs, Some(&unix(sock)), EngineStatus::Unreachable, None, &list);
        assert_eq!(g.command, None);
    }

    #[test]
    fn another_socket_that_answers_is_named() {
        let list = [found(Kind::Docker, "/var/run/docker.sock", Reach::Refused), found(Kind::Colima, "/Users/m/.colima/default/docker.sock", Reach::Open)];
        let g = guidance(Lang::En, Os::MacOs, Some(&unix("/var/run/docker.sock")), EngineStatus::Unreachable, None, &list);
        assert_eq!(g.command.as_deref(), Some("DOCKER_HOST=unix:///Users/m/.colima/default/docker.sock"));
        assert!(g.text.starts_with("Colima answers"));
    }

    #[test]
    fn a_stopped_engine_gets_its_start_command() {
        let list = [found(Kind::Rootless, "/run/user/1000/docker.sock", Reach::Refused)];
        let g = guidance(Lang::En, Os::Linux, Some(&unix("/run/user/1000/docker.sock")), EngineStatus::Unreachable, None, &list);
        assert_eq!(g.command.as_deref(), Some("systemctl --user start docker"));
        let list = [found(Kind::OrbStack, "/Users/m/.orbstack/run/docker.sock", Reach::Refused)];
        let g = guidance(Lang::En, Os::MacOs, Some(&unix("/var/run/docker.sock")), EngineStatus::Unreachable, None, &list);
        assert_eq!(g.command.as_deref(), Some("orb start"), "the active socket is absent: the stopped one found decides");
        let list = [found(Kind::Docker, "/var/run/docker.sock", Reach::Refused), found(Kind::Colima, "/Users/m/.colima/default/docker.sock", Reach::Refused)];
        let g = guidance(Lang::En, Os::MacOs, Some(&unix("/Users/m/.colima/default/docker.sock")), EngineStatus::Unreachable, None, &list);
        assert_eq!(g.command.as_deref(), Some("colima start"), "the endpoint in use wins");
    }

    #[test]
    fn a_denied_socket_that_is_not_in_use_is_explained() {
        let list = [found(Kind::Docker, "/var/run/docker.sock", Reach::Denied)];
        let g = guidance(Lang::En, Os::Linux, Some(&unix("/run/user/1000/docker.sock")), EngineStatus::Unreachable, None, &list);
        assert_eq!(g.command.as_deref(), Some(local::DOCKER_GROUP_FIX));
    }

    #[test]
    fn nothing_found_explains_how_to_get_an_engine() {
        let g = guidance(Lang::En, Os::Linux, Some(&unix("/var/run/docker.sock")), EngineStatus::Unreachable, Some("no Docker socket at /var/run/docker.sock"), &[]);
        assert!(g.text.starts_with("No Docker engine was found"));
        assert_eq!(g.command.as_deref(), Some("sudo systemctl enable --now docker"));
        let g = guidance(Lang::En, Os::MacOs, None, EngineStatus::Unreachable, None, &[]);
        assert!(g.text.contains("Docker Desktop, OrbStack or Colima"));
    }

    #[test]
    fn remote_hosts_are_not_diagnosed_locally() {
        let ssh = Endpoint::Ssh { host: "nas".into(), user: None, port: None };
        let g = guidance(Lang::En, Os::Linux, Some(&ssh), EngineStatus::Unreachable, Some("timed out"), &[]);
        assert!(g.text.contains("remote"));
        assert_eq!(g.command, None);
    }
}
