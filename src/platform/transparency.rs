//! Whether the popout's corners can be see-through (#166).
//!
//! The popout is a borderless window with rounded corners: the pixels outside the shape are
//! cleared to transparent black, and only a window the system composites with its alpha channel
//! shows the desktop there. Everywhere else those pixels come out black. eframe picks one OpenGL
//! config (and on macOS one context) for all of TMOP's windows, from the main window's
//! `transparent` flag, before any window opens:
//!
//! * Windows (WGL): asking for transparency adds `WGL_TRANSPARENT_ARB` (a colour-key feature) to
//!   the config search, and eframe panics when nothing matches; glutin's own examples ask for it
//!   only on CGL. It is never asked for; the configs have 8 alpha bits anyway, and since eframe 0.36.2 (egui#8423, #8616) a transparent window keeps its
//!   DWM blur-behind and composites with that alpha. Mesa's software renderer (the server
//!   package) presents through GDI, whose alpha DWM is not known to honour: square corners there.
//! * macOS (CGL): the context's surface is opaque unless the config asked for transparency, so it
//!   always does; the main window itself stays opaque.
//! * Wayland (EGL): any config with alpha bits composites; rounded.
//! * X11 (GLX): only a config asked for transparency has an ARGB visual, and only a running
//!   compositor uses it. Asking would make TMOP fail to start on a server without such a visual,
//!   so only the `--popout` process, whose window is transparent itself, asks.
//!
//! [`popout_corners`] decides from these facts; [`CORNERS_VAR`] overrides it.
//!
//! # The main window's background opacity (#291)
//!
//! `appearance.backgroundOpacity` below 100 % makes the main window's background see-through.
//! The same facts decide what that needs and what can fail:
//!
//! * Windows: the window is created transparent (DWM composites its alpha, as for the popout);
//!   the OpenGL config stays as it is, so nothing new is asked of WGL. It is an experimental
//!   switch of its own (`appearance.backgroundTransparency`), off by default. Mesa's software
//!   renderer presents through GDI, so there the background is drawn opaque ([`Blocked::SoftwareGl`]).
//! * macOS: the config asks for transparency already; the window is created non-opaque.
//! * Wayland: the window is created transparent and the config asked for transparency (any EGL
//!   config with alpha bits passes, as for the `--popout` process).
//! * X11: the config must have an ARGB visual, and a compositor must run to use it. Without such
//!   a visual eframe finds no config and panics before the window opens, so TMOP asks only when
//!   the X server lists a 32-bit TrueColor visual and a compositor owns `_NET_WM_CM_S<screen>`
//!   ([`session_blocks`]). A driver that still finds no config is the case [`after_run`] handles.
//!
//! A window is created transparent or not before it opens, so switching it on needs a restart
//! ([`note`]); the percentage itself applies at once while the window is transparent
//! ([`shown_opacity`]). With the defaults every flag passed to eframe is what it was before.
//!
//! A start that asks for a transparent window first writes a marker file next to the settings
//! ([`marker_path`]), removed once the window has drawn ([`Confirm`]) or the run has ended
//! ([`finish_attempt`]). A start that finds the marker still there switches the option off
//! ([`start`]): whatever ended the last start (a crash in the driver, a kill) cannot end the next
//! one the same way. An error that eframe returns before the first frame is retried with an
//! opaque window in the same start; a panic there cannot be (winit's event loop is left
//! mid-start), so TMOP saves the option off and says so ([`after_run`]). `--opaque` switches the
//! option off for a window that drew but is unusable ([`Start::OptedOut`]).

use super::Os;
use crate::settings::{Appearance, Settings};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

/// Environment variable that overrides [`popout_corners`]: `rounded` or `square`.
pub const CORNERS_VAR: &str = "TMOP_POPOUT_CORNERS";

/// How the popout draws its window shape.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Corners {
    /// The skin's shape; what lies outside it is transparent.
    Rounded,
    /// The whole window rectangle is filled, so nothing outside the shape can show black.
    Square,
}

/// The windowing system the popout opens on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Display {
    Windows,
    MacOs,
    Wayland,
    /// `compositor`: whether a compositing manager owns `_NET_WM_CM_S<screen>`; `None` unknown.
    X11 { compositor: Option<bool> },
    Other,
}

/// What the popout's corners depend on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Facts {
    pub display: Display,
    /// The OpenGL config was asked for transparency ([`gl_config_transparency`]).
    pub gl_config_transparent: bool,
    /// The renderer is a software one (`GL_RENDERER`, see [`crate::startup::is_software_renderer`]).
    pub software_gl: bool,
    /// [`CORNERS_VAR`], see [`forced`].
    pub forced: Option<Corners>,
}

/// Whether TMOP asks eframe for an OpenGL config that supports transparency (the main
/// viewport's `transparent`; the windows' own flag is set apart from it, [`window_transparency`]).
/// `popout_only`: the `--popout` process, whose only window is the popout. `main_transparent`:
/// the main window is created see-through ([`Start::Transparent`]).
pub fn gl_config_transparency(os: Os, popout_only: bool, main_transparent: bool) -> bool {
    match os {
        Os::Windows => false,
        Os::MacOs => true,
        Os::Linux | Os::Other => popout_only || main_transparent,
    }
}

/// The first window's own `transparent` flag (`window_builder`): the popout of `--popout`, or a
/// main window created see-through.
pub fn window_transparency(popout_only: bool, main_transparent: bool) -> bool {
    popout_only || main_transparent
}

/// Lowest background opacity, percent: below it text on the background (the header, the
/// sidebar, the status bar) is hard to read over a busy desktop.
pub const OPACITY_MIN: u32 = 30;
/// Fully opaque, the default.
pub const OPACITY_MAX: u32 = 100;

/// `appearance.backgroundOpacity` from a settings file: a number is rounded and clamped to
/// [`OPACITY_MIN`]..=[`OPACITY_MAX`]; anything else (a string, `null`, a list) is the default,
/// 100, so a bad value never costs the rest of the file.
pub fn opacity_from_json(v: &serde_json::Value) -> u32 {
    match v.as_f64() {
        Some(f) if f.is_finite() => f.round().clamp(OPACITY_MIN as f64, OPACITY_MAX as f64) as u32,
        _ => OPACITY_MAX,
    }
}

/// Whether the settings ask for a see-through main window: an opacity below 100 %, and on
/// Windows only with the experimental switch on.
pub fn wanted(os: Os, windows_switch: bool, opacity: u32) -> bool {
    opacity < OPACITY_MAX && (os != Os::Windows || windows_switch)
}

/// Why the background stays opaque although the settings ask for transparency.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Blocked {
    /// X11 without a compositor known to run: nothing would use the window's alpha.
    NoCompositor,
    /// X11 server without a 32-bit TrueColor visual: no OpenGL config could be transparent.
    NoArgbVisual,
    /// A windowing system TMOP knows nothing about.
    Unsupported,
    /// Windows with a software OpenGL renderer, which presents through GDI (decided once the
    /// window is open).
    SoftwareGl,
    /// The settings file cannot be written: a start that failed could not be undone next time.
    CannotSave,
}

/// What this session lacks for a see-through main window, known before the window opens.
/// `argb_visual`: on X11, whether the server lists a 32-bit TrueColor visual (`None` unknown).
pub fn session_blocks(display: Display, argb_visual: Option<bool>) -> Option<Blocked> {
    match display {
        Display::Windows | Display::MacOs | Display::Wayland => None,
        Display::X11 { compositor } if compositor != Some(true) => Some(Blocked::NoCompositor),
        Display::X11 { .. } if argb_visual != Some(true) => Some(Blocked::NoArgbVisual),
        Display::X11 { .. } => None,
        Display::Other => Some(Blocked::Unsupported),
    }
}

/// How the main window starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Start {
    Opaque,
    /// Created see-through; the marker must be written before the window opens.
    Transparent,
    /// The last start that asked for a transparent window never drew a frame: the option is
    /// switched off ([`crate::settings::Appearance::background_failed`]) and the window is opaque.
    Recovered,
    /// `--opaque`: the option is switched off ([`crate::settings::Appearance::background_off`])
    /// and the window is opaque, for a see-through window that became unusable.
    OptedOut,
}

/// How the main window starts: `wanted` ([`wanted`]), what the session lacks
/// ([`session_blocks`]), whether the marker of an earlier transparent start is still there, and
/// `opaque` (`--opaque`, which wins when there is anything to switch off).
pub fn start(wanted: bool, blocked: Option<Blocked>, marker_found: bool, opaque: bool) -> Start {
    if opaque && (wanted || marker_found) {
        Start::OptedOut
    } else if marker_found {
        Start::Recovered
    } else if wanted && blocked.is_none() && !opaque {
        Start::Transparent
    } else {
        Start::Opaque
    }
}

/// The start marker (#291): a small file next to the settings file that exists while a start
/// with a see-through main window has not drawn its first frame. It is a file of its own, not a
/// settings key, so no other save (a `--popout` process saving its position, say) can write it
/// back.
pub fn marker_path(settings_path: &Path) -> PathBuf {
    settings_path.with_file_name("background-transparency-starting")
}

fn write_marker(marker: &Path) -> std::io::Result<()> {
    if let Some(dir) = marker.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(marker, b"")
}

fn clear_marker(marker: &Path) {
    let _ = std::fs::remove_file(marker);
}

/// Decides the start ([`start`]) and does what it needs before the window opens: for
/// [`Start::Transparent`] the marker is written (if that fails, the start is opaque with
/// [`Blocked::CannotSave`]: a failed start could not be undone); for [`Start::Recovered`] and
/// [`Start::OptedOut`] the option is switched off and saved, and the marker removed only once
/// that is saved (else every start stays opaque). `blocks` is asked only when transparency is
/// wanted. Returns the start and why the background stays opaque.
pub fn prepare_start(os: Os, settings: &mut Settings, opaque: bool, blocks: impl FnOnce() -> Option<Blocked>, settings_path: &Path) -> (Start, Option<Blocked>) {
    let a = &settings.appearance;
    let wanted = wanted(os, a.background_transparency, a.background_opacity);
    let blocked = if wanted && !opaque { blocks() } else { None };
    let marker = marker_path(settings_path);
    match start(wanted, blocked, marker.exists(), opaque) {
        Start::Opaque => (Start::Opaque, blocked),
        Start::Transparent => match write_marker(&marker) {
            Ok(()) => (Start::Transparent, None),
            Err(_) => (Start::Opaque, Some(Blocked::CannotSave)),
        },
        s @ (Start::Recovered | Start::OptedOut) => {
            if s == Start::Recovered {
                settings.appearance.background_failed(os);
            } else {
                settings.appearance.background_off(os);
            }
            if settings.save(settings_path).is_ok() {
                clear_marker(&marker);
            }
            (s, None)
        }
    }
}

/// How `eframe::run_native` ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// It returned `Ok` (the window was closed).
    Closed,
    /// It returned an error.
    Failed,
    /// It panicked.
    Panicked,
}

/// What TMOP does after `run_native` returned.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum After {
    /// Nothing more: exit as usual (an error is reported, a panic goes on).
    Done,
    /// Switch the option off, save, and run again with an opaque window.
    RetryOpaque,
    /// Switch the option off, save, say so and exit: after a panic the event loop cannot start
    /// another window in this process.
    SwitchOffAndExit,
}

/// What follows a run: `asked` the window was created see-through, `drawn` it drew its first
/// frame ([`drawn`]). Only a transparent start that failed before its first frame is undone; a
/// clean close (the window closed, `--exit`, the computer shutting down) is not a failure.
pub fn after_run(asked: bool, drawn: bool, outcome: Outcome) -> After {
    match (asked && !drawn, outcome) {
        (true, Outcome::Failed) => After::RetryOpaque,
        (true, Outcome::Panicked) => After::SwitchOffAndExit,
        _ => After::Done,
    }
}

/// Does what [`after_run`] decided once `run_native` of a transparent start returned: for a
/// failure the option is switched off ([`crate::settings::Appearance::background_failed`]) and
/// saved; then the marker is removed, as the run did end (also a clean close before the first
/// frame). If the switch-off cannot be saved the marker stays, so the next start is opaque.
pub fn finish_attempt(after: After, os: Os, settings: &mut Settings, settings_path: &Path) {
    if after != After::Done {
        settings.appearance.background_failed(os);
        if settings.save(settings_path).is_err() {
            return;
        }
    }
    clear_marker(&marker_path(settings_path));
}

/// Whether the first frame of a see-through window has been drawn after `painted_passes`
/// passes of `ui` (each followed by a paint): the second pass comes after the first frame was
/// painted.
pub fn drawn_after(painted_passes: u32) -> bool {
    painted_passes >= 2
}

/// Counts the painted passes of a main window created see-through until its first frame has
/// been drawn ([`drawn_after`]).
#[derive(Clone, Copy, Debug, Default)]
pub struct Confirm {
    passes: u32,
}

impl Confirm {
    /// One pass of `ui` that draws (not hidden). True once, when the first frame has been drawn:
    /// the marker next to `settings_path` is then removed.
    pub fn painted(&mut self, created: bool, settings_path: &Path) -> bool {
        if !created || drawn_after(self.passes) {
            return false;
        }
        self.passes += 1;
        if !drawn_after(self.passes) {
            return false;
        }
        clear_marker(&marker_path(settings_path));
        true
    }
}

/// The opacity the background is drawn with, percent. Only a window created see-through
/// (`created`) shows any: an opaque window drawn with alpha would only look darker. Within it the
/// setting applies at once, also back to 100 % or the switch off. `software_gl`: [`Blocked::SoftwareGl`].
pub fn shown_opacity(os: Os, created: bool, software_gl: bool, windows_switch: bool, opacity: u32) -> u32 {
    let gdi = os == Os::Windows && software_gl;
    if created && !gdi && wanted(os, windows_switch, opacity) {
        opacity.clamp(OPACITY_MIN, OPACITY_MAX)
    } else {
        OPACITY_MAX
    }
}

/// Why the background stays opaque once the window is open: [`Blocked::SoftwareGl`] for a window
/// created see-through on Windows with a software renderer, else what was known at start.
pub fn runtime_blocked(os: Os, created: bool, software_gl: bool, at_start: Option<Blocked>) -> Option<Blocked> {
    if created && software_gl && os == Os::Windows {
        Some(Blocked::SoftwareGl)
    } else {
        at_start
    }
}

/// Whether the session must be probed now ([`current_blocks`]): transparency is wanted, the
/// window was created opaque and nobody asked yet (a start that did not want it never probes),
/// so the note can say whether the next start can be see-through.
pub fn needs_probe(created: bool, probed: bool, wanted: bool) -> bool {
    wanted && !created && !probed
}

/// Whether the change the settings ask for needs a restart: only switching a window created
/// opaque to see-through. The reverse applies at once (the background is drawn opaque).
pub fn restart_needed(created: bool, wanted: bool) -> bool {
    wanted && !created
}

/// The line next to the opacity control.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Note {
    None,
    /// Takes effect the next time TMOP starts.
    Restart,
    /// The background stays opaque in this session, and why.
    Blocked(Blocked),
    /// A start with a transparent window failed and the option was switched off.
    Failed,
}

/// The note next to the control: `created` see-through, `wanted` now, what blocks it
/// (`blocked`, including [`Blocked::SoftwareGl`]) and `failed` (`appearance.backgroundTransparencyFailed`).
pub fn note(created: bool, wanted: bool, blocked: Option<Blocked>, failed: bool) -> Note {
    if failed {
        return Note::Failed;
    }
    if !wanted {
        return Note::None;
    }
    match blocked {
        Some(b) => Note::Blocked(b),
        None if restart_needed(created, wanted) => Note::Restart,
        None => Note::None,
    }
}

/// The text of a [`Note`]; `None` for [`Note::None`].
pub fn note_text(n: Note) -> Option<&'static str> {
    Some(match n {
        Note::None => return None,
        Note::Restart => "Takes effect the next time TMOP starts.",
        Note::Failed => "Background transparency could not be used on this system, so TMOP switched it off.",
        Note::Blocked(Blocked::NoCompositor) => "No compositor was found when TMOP started, so the background stays opaque.",
        Note::Blocked(Blocked::NoArgbVisual) => "The X server offers no transparent window format, so the background stays opaque.",
        Note::Blocked(Blocked::Unsupported) => "Not available on this windowing system; the background stays opaque.",
        Note::Blocked(Blocked::SoftwareGl) => "Not available with software OpenGL; the background stays opaque.",
        Note::Blocked(Blocked::CannotSave) => "The settings folder cannot be written, so the background stays opaque.",
    })
}

/// What Settings shows for the background (#291).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Controls {
    /// The experimental switch is shown (Windows).
    pub switch: bool,
    /// The opacity slider can be moved: not on Windows while the switch is off.
    pub slider_enabled: bool,
    /// The line under the slider.
    pub note: Note,
}

/// [`Controls`] for `a` on `os`; `created` see-through, `blocked` ([`runtime_blocked`]).
pub fn controls(os: Os, a: &Appearance, created: bool, blocked: Option<Blocked>) -> Controls {
    let windows = os == Os::Windows;
    Controls {
        switch: windows,
        slider_enabled: !windows || a.background_transparency,
        note: note(created, wanted(os, a.background_transparency, a.background_opacity), blocked, a.background_transparency_failed),
    }
}

/// After the user changed the switch or the slider: the note about a failed start has been read.
pub fn control_changed(a: &mut Appearance) {
    a.background_transparency_failed = false;
}

/// The main window was created see-through and has not drawn its first frame yet.
static ATTEMPT: AtomicBool = AtomicBool::new(false);
/// The main window drew its first frame.
static DRAWN: AtomicBool = AtomicBool::new(false);

/// Called right before a see-through main window is created.
pub fn begin_attempt() {
    DRAWN.store(false, Ordering::SeqCst);
    ATTEMPT.store(true, Ordering::SeqCst);
}

/// Called once the main window has drawn its first frame.
pub fn mark_drawn() {
    DRAWN.store(true, Ordering::SeqCst);
    ATTEMPT.store(false, Ordering::SeqCst);
}

/// Called when the attempt is over without a drawn frame (before an opaque retry or the exit).
pub fn end_attempt() {
    ATTEMPT.store(false, Ordering::SeqCst);
}

/// Whether the main window has drawn its first frame since [`begin_attempt`].
pub fn drawn() -> bool {
    DRAWN.load(Ordering::SeqCst)
}

/// A see-through main window is being created and has not drawn yet: a panic now is handled by
/// [`after_run`], not reported as the end of TMOP.
pub fn attempt_unconfirmed() -> bool {
    ATTEMPT.load(Ordering::SeqCst) && !DRAWN.load(Ordering::SeqCst)
}

/// Environment variable that skips [`session_blocks`] (any value) in a debug build: the window
/// is created see-through whenever the settings ask for it. For CI (which runs `target/debug`),
/// to make a start fail on purpose and check what [`after_run`] and the marker do then. A release
/// build ignores it.
pub const FORCE_VAR: &str = "TMOP_BACKGROUND_FORCE";

fn forced_session() -> bool {
    cfg!(debug_assertions) && std::env::var_os(FORCE_VAR).is_some()
}

/// [`session_blocks`] for this session; asks the X server only on X11. Called only when the
/// settings want transparency, so a default start opens no extra connection.
pub fn current_blocks() -> Option<Blocked> {
    if forced_session() {
        return None;
    }
    let display = display(true);
    let argb = if matches!(display, Display::X11 { .. }) { x11_argb_visual() } else { None };
    session_blocks(display, argb)
}

/// Rounded corners where the window's transparent pixels are known to show the desktop, square
/// ones everywhere else.
pub fn popout_corners(f: &Facts) -> Corners {
    if let Some(c) = f.forced {
        return c;
    }
    let see_through = match f.display {
        Display::Windows => !f.software_gl,
        Display::MacOs => f.gl_config_transparent,
        Display::Wayland => true,
        Display::X11 { compositor } => f.gl_config_transparent && compositor == Some(true),
        Display::Other => false,
    };
    if see_through {
        Corners::Rounded
    } else {
        Corners::Square
    }
}

/// [`CORNERS_VAR`]'s value: `rounded` or `square`, anything else is ignored.
pub fn forced(value: Option<&str>) -> Option<Corners> {
    match value.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
        Some("rounded" | "round") => Some(Corners::Rounded),
        Some("square") => Some(Corners::Square),
        _ => None,
    }
}

/// This session's [`Display`]. `probe_compositor`: on X11, ask the server whether a compositor
/// runs (a short connection); otherwise it stays unknown.
pub fn display(probe_compositor: bool) -> Display {
    match super::OS {
        Os::Windows => Display::Windows,
        Os::MacOs => Display::MacOs,
        Os::Linux if super::is_wayland() => Display::Wayland,
        Os::Linux => Display::X11 { compositor: if probe_compositor { x11_compositor() } else { None } },
        Os::Other => Display::Other,
    }
}

/// [`popout_corners`] for this process; `main_transparent`: the main window was created
/// see-through, which changed the OpenGL config ([`gl_config_transparency`]).
pub fn current(popout_only: bool, main_transparent: bool, software_gl: bool) -> (Corners, Facts) {
    let gl_config_transparent = gl_config_transparency(super::OS, popout_only, main_transparent);
    let facts = Facts { display: display(gl_config_transparent), gl_config_transparent, software_gl, forced: forced(std::env::var(CORNERS_VAR).ok().as_deref()) };
    (popout_corners(&facts), facts)
}

/// Whether a compositing manager runs on the X server: the EWMH way, an owner of the
/// `_NET_WM_CM_S<screen>` selection. `None` when the server cannot be asked.
#[cfg(target_os = "linux")]
fn x11_compositor() -> Option<bool> {
    use x11rb::protocol::xproto::ConnectionExt as _;
    let (conn, screen) = x11rb::connect(None).ok()?;
    let atom = conn.intern_atom(false, format!("_NET_WM_CM_S{screen}").as_bytes()).ok()?.reply().ok()?.atom;
    let owner = conn.get_selection_owner(atom).ok()?.reply().ok()?.owner;
    Some(owner != x11rb::NONE)
}

#[cfg(not(target_os = "linux"))]
fn x11_compositor() -> Option<bool> {
    None
}

/// Whether the X server's screen lists a 32-bit TrueColor visual, the kind an ARGB OpenGL
/// config needs. `None` when the server cannot be asked.
#[cfg(target_os = "linux")]
fn x11_argb_visual() -> Option<bool> {
    use x11rb::connection::Connection as _;
    use x11rb::protocol::xproto::VisualClass;
    let (conn, screen) = x11rb::connect(None).ok()?;
    let s = conn.setup().roots.get(screen)?;
    Some(s.allowed_depths.iter().any(|d| d.depth == 32 && d.visuals.iter().any(|v| v.class == VisualClass::TRUE_COLOR)))
}

#[cfg(not(target_os = "linux"))]
fn x11_argb_visual() -> Option<bool> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts(display: Display, gl_config_transparent: bool) -> Facts {
        Facts { display, gl_config_transparent, software_gl: false, forced: None }
    }

    #[test]
    fn config_transparency_is_never_asked_of_wgl() {
        assert!(!gl_config_transparency(Os::Windows, false, false));
        assert!(!gl_config_transparency(Os::Windows, true, false), "WGL_TRANSPARENT_ARB need not be offered");
        assert!(!gl_config_transparency(Os::Windows, false, true), "not for a see-through main window either");
        assert!(gl_config_transparency(Os::MacOs, false, false), "CGL: an opaque context paints every window opaque");
        assert!(!gl_config_transparency(Os::Linux, false, false), "X11: the main window must not depend on an ARGB visual");
        assert!(gl_config_transparency(Os::Linux, true, false));
        assert!(gl_config_transparency(Os::Linux, false, true), "a see-through main window needs the ARGB visual");
    }

    const ALL_OS: [Os; 4] = [Os::Windows, Os::Linux, Os::MacOs, Os::Other];

    /// With the defaults (100 %, the Windows switch off) every flag is what it was before #291.
    #[test]
    fn defaults_change_no_flag() {
        for os in ALL_OS {
            for switch in [false, true] {
                assert!(!wanted(os, switch, 100), "{os:?}");
            }
            let main = start(wanted(os, false, 100), None, false, false) == Start::Transparent;
            assert!(!main);
            for popout_only in [false, true] {
                let before = match os {
                    Os::Windows => false,
                    Os::MacOs => true,
                    Os::Linux | Os::Other => popout_only,
                };
                assert_eq!(gl_config_transparency(os, popout_only, main), before, "{os:?}");
                assert_eq!(window_transparency(popout_only, main), popout_only);
            }
            assert_eq!(shown_opacity(os, false, false, false, 100), 100);
        }
    }

    /// Created see-through? Per OS, switch and percentage, in a session that blocks nothing.
    #[test]
    fn transparent_window_per_os_switch_and_opacity() {
        // (os, switch, opacity, transparent)
        let table = [
            (Os::Windows, false, 100, false),
            (Os::Windows, false, 60, false),
            (Os::Windows, false, 30, false),
            (Os::Windows, true, 100, false),
            (Os::Windows, true, 99, true),
            (Os::Windows, true, 60, true),
            (Os::Windows, true, 30, true),
            (Os::Linux, false, 100, false),
            (Os::Linux, false, 99, true),
            (Os::Linux, false, 60, true),
            (Os::Linux, true, 60, true),
            (Os::Linux, true, 100, false),
            (Os::MacOs, false, 100, false),
            (Os::MacOs, false, 60, true),
            (Os::MacOs, true, 30, true),
            (Os::MacOs, true, 100, false),
        ];
        for (os, switch, opacity, transparent) in table {
            let got = start(wanted(os, switch, opacity), None, false, false) == Start::Transparent;
            assert_eq!(got, transparent, "{os:?} switch {switch} {opacity} %");
            assert_eq!(window_transparency(false, got), transparent);
        }
    }

    #[test]
    fn x11_asks_only_with_a_compositor_and_an_argb_visual() {
        let x = |compositor| Display::X11 { compositor };
        assert_eq!(session_blocks(x(Some(true)), Some(true)), None);
        assert_eq!(session_blocks(x(Some(false)), Some(true)), Some(Blocked::NoCompositor));
        assert_eq!(session_blocks(x(None), Some(true)), Some(Blocked::NoCompositor), "unknown is not enough");
        assert_eq!(session_blocks(x(Some(true)), Some(false)), Some(Blocked::NoArgbVisual));
        assert_eq!(session_blocks(x(Some(true)), None), Some(Blocked::NoArgbVisual));
        assert_eq!(session_blocks(Display::Wayland, None), None);
        assert_eq!(session_blocks(Display::Windows, None), None);
        assert_eq!(session_blocks(Display::MacOs, None), None);
        assert_eq!(session_blocks(Display::Other, None), Some(Blocked::Unsupported));
        assert_eq!(start(true, Some(Blocked::NoCompositor), false, false), Start::Opaque);
    }

    /// A marker left by a transparent start that never drew wins over everything.
    #[test]
    fn a_left_marker_switches_off() {
        for wanted in [false, true] {
            for blocked in [None, Some(Blocked::NoCompositor)] {
                assert_eq!(start(wanted, blocked, true, false), Start::Recovered);
            }
        }
        assert_eq!(start(true, None, false, false), Start::Transparent);
        assert_eq!(start(false, None, false, false), Start::Opaque);
    }

    /// `--opaque` switches off whatever there is to switch off, and never starts see-through.
    #[test]
    fn opaque_flag_switches_off() {
        assert_eq!(start(true, None, false, true), Start::OptedOut);
        assert_eq!(start(false, None, true, true), Start::OptedOut, "a left marker too");
        assert_eq!(start(true, Some(Blocked::NoCompositor), false, true), Start::OptedOut);
        assert_eq!(start(false, None, false, true), Start::Opaque, "nothing to switch off: nothing saved");
    }

    /// A folder of its own for a test's settings file and marker.
    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("tmop-bg-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("settings.json")
    }

    fn on(opacity: u32) -> Settings {
        let mut s = Settings::default();
        s.appearance.background_opacity = opacity;
        s.appearance.background_transparency = true;
        s
    }

    fn saved(path: &Path) -> Appearance {
        Settings::from_json(&std::fs::read_to_string(path).unwrap()).unwrap().settings.appearance
    }

    #[test]
    fn a_transparent_start_writes_the_marker_first() {
        let path = temp("write");
        let mut s = on(60);
        assert_eq!(prepare_start(Os::Linux, &mut s, false, || None, &path), (Start::Transparent, None));
        assert!(marker_path(&path).exists());
        assert!(!path.exists(), "the settings file is not written for it");
        // Another process (a `--popout` saving its position) saves the settings it loaded: the
        // marker is not in them, so it neither comes back nor goes away.
        Settings::default().save(&path).unwrap();
        assert!(marker_path(&path).exists());
        assert!(!std::fs::read_to_string(&path).unwrap().contains("Starting"));
        std::fs::remove_file(marker_path(&path)).unwrap();
        on(60).save(&path).unwrap();
        assert!(!marker_path(&path).exists(), "a save never writes the marker");
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn no_marker_no_transparent_start() {
        // The settings "folder" is a file: the marker cannot be written next to it.
        let dir = temp("nowrite");
        std::fs::write(&dir, b"x").unwrap();
        let path = dir.join("settings.json");
        let mut s = on(60);
        assert_eq!(prepare_start(Os::Linux, &mut s, false, || None, &path), (Start::Opaque, Some(Blocked::CannotSave)));
        let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    }

    #[test]
    fn the_session_is_asked_only_when_wanted() {
        let path = temp("probe");
        let mut s = on(100);
        let (st, b) = prepare_start(Os::Linux, &mut s, false, || panic!("probed at 100 %"), &path);
        assert_eq!((st, b), (Start::Opaque, None));
        let mut s = on(60);
        assert_eq!(prepare_start(Os::Linux, &mut s, false, || Some(Blocked::NoCompositor), &path), (Start::Opaque, Some(Blocked::NoCompositor)));
        assert!(!marker_path(&path).exists());
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn a_left_marker_is_saved_off_then_removed() {
        for os in [Os::Windows, Os::Linux, Os::MacOs] {
            let path = temp(&format!("recover-{os:?}"));
            write_marker(&marker_path(&path)).unwrap();
            let mut s = on(60);
            assert_eq!(prepare_start(os, &mut s, false, || None, &path), (Start::Recovered, None));
            let a = saved(&path);
            assert!(!wanted(os, a.background_transparency, a.background_opacity), "{os:?}: saved off");
            assert!(a.background_transparency_failed, "{os:?}: the note is saved");
            assert!(!marker_path(&path).exists(), "{os:?}");
            let _ = std::fs::remove_dir_all(path.parent().unwrap());
        }
    }

    #[test]
    fn a_marker_stays_while_the_switch_off_cannot_be_saved() {
        let path = temp("readonly");
        write_marker(&marker_path(&path)).unwrap();
        let mut s = Settings { read_only: true, ..on(60) };
        assert_eq!(prepare_start(Os::Linux, &mut s, false, || None, &path).0, Start::Recovered);
        assert!(marker_path(&path).exists(), "the next start must be opaque too");
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn opaque_start_saves_the_option_off_without_the_failure_note() {
        let path = temp("optout");
        let mut s = on(45);
        assert_eq!(prepare_start(Os::Windows, &mut s, true, || None, &path), (Start::OptedOut, None));
        let a = saved(&path);
        assert_eq!((a.background_transparency, a.background_opacity, a.background_transparency_failed), (false, 45, false));
        let mut s = on(45);
        assert_eq!(prepare_start(Os::Linux, &mut s, true, || None, &path).0, Start::OptedOut);
        let a = saved(&path);
        assert_eq!((a.background_opacity, a.background_transparency_failed), (100, false));
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn after_a_run_the_marker_goes() {
        // A clean close before the first frame: not a failure, nothing switched off.
        let path = temp("closed");
        write_marker(&marker_path(&path)).unwrap();
        let mut s = on(60);
        finish_attempt(after_run(true, false, Outcome::Closed), Os::Linux, &mut s, &path);
        assert!(!marker_path(&path).exists());
        assert!(!path.exists(), "nothing saved");
        assert_eq!(s.appearance.background_opacity, 60);
        // A failure: switched off and saved, then the marker goes.
        write_marker(&marker_path(&path)).unwrap();
        finish_attempt(after_run(true, false, Outcome::Failed), Os::Linux, &mut s, &path);
        assert!(!marker_path(&path).exists());
        assert!(saved(&path).background_transparency_failed);
        // Not saved: the marker stays.
        write_marker(&marker_path(&path)).unwrap();
        let mut ro = Settings { read_only: true, ..on(60) };
        finish_attempt(After::SwitchOffAndExit, Os::Linux, &mut ro, &path);
        assert!(marker_path(&path).exists());
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn the_marker_goes_after_the_first_painted_frame() {
        assert!(!drawn_after(0) && !drawn_after(1) && drawn_after(2));
        let path = temp("confirm");
        write_marker(&marker_path(&path)).unwrap();
        let mut c = Confirm::default();
        assert!(!c.painted(true, &path), "the first pass is not painted yet");
        assert!(marker_path(&path).exists());
        assert!(c.painted(true, &path));
        assert!(!marker_path(&path).exists());
        write_marker(&marker_path(&path)).unwrap();
        assert!(!c.painted(true, &path), "once only");
        assert!(marker_path(&path).exists(), "a later marker is another process's");
        let mut opaque = Confirm::default();
        assert!(!opaque.painted(false, &path) && !opaque.painted(false, &path));
        assert!(marker_path(&path).exists(), "an opaque window never touches it");
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    /// The attempt flag across begin, an opaque retry and a drawn frame: after `end_attempt` a
    /// panic is reported again (the only test that touches these statics).
    #[test]
    fn the_attempt_flag_ends_before_a_retry() {
        begin_attempt();
        assert!(attempt_unconfirmed() && !drawn());
        end_attempt();
        assert!(!attempt_unconfirmed(), "the opaque retry reports its panics");
        begin_attempt();
        mark_drawn();
        assert!(!attempt_unconfirmed() && drawn());
        end_attempt();
        assert!(!attempt_unconfirmed());
    }

    #[test]
    fn software_gl_blocks_on_windows_only() {
        for os in [Os::Linux, Os::MacOs, Os::Other] {
            assert_eq!(runtime_blocked(os, true, true, None), None, "{os:?}");
        }
        assert_eq!(runtime_blocked(Os::Windows, true, true, None), Some(Blocked::SoftwareGl));
        assert_eq!(runtime_blocked(Os::Windows, false, true, None), None, "created opaque");
        assert_eq!(runtime_blocked(Os::Windows, true, false, None), None);
        assert_eq!(runtime_blocked(Os::Linux, false, false, Some(Blocked::NoCompositor)), Some(Blocked::NoCompositor));
    }

    #[test]
    fn probe_once_when_first_wanted() {
        assert!(needs_probe(false, false, true));
        assert!(!needs_probe(false, true, true), "asked already");
        assert!(!needs_probe(true, false, true), "see-through already");
        assert!(!needs_probe(false, false, false));
    }

    #[test]
    fn settings_controls() {
        let off = Appearance { background_opacity: 60, ..Default::default() };
        let c = controls(Os::Windows, &off, false, None);
        assert!(c.switch && !c.slider_enabled, "Windows: the slider waits for the switch");
        assert_eq!(c.note, Note::None);
        let sw = Appearance { background_transparency: true, ..off.clone() };
        assert_eq!(controls(Os::Windows, &sw, false, None), Controls { switch: true, slider_enabled: true, note: Note::Restart });
        for os in [Os::Linux, Os::MacOs] {
            let c = controls(os, &off, false, None);
            assert!(!c.switch && c.slider_enabled, "{os:?}");
            assert_eq!(c.note, Note::Restart);
        }
        assert_eq!(controls(Os::Linux, &off, false, Some(Blocked::NoCompositor)).note, Note::Blocked(Blocked::NoCompositor));
        let mut failed = Appearance { background_transparency_failed: true, ..Default::default() };
        assert_eq!(controls(Os::Linux, &failed, false, None).note, Note::Failed);
        control_changed(&mut failed);
        assert!(!failed.background_transparency_failed);
        assert_eq!(controls(Os::Linux, &failed, false, None).note, Note::None);
    }

    #[test]
    fn only_a_transparent_start_that_never_drew_is_undone() {
        use Outcome::*;
        assert_eq!(after_run(true, false, Failed), After::RetryOpaque);
        assert_eq!(after_run(true, false, Panicked), After::SwitchOffAndExit);
        assert_eq!(after_run(true, false, Closed), After::Done);
        for outcome in [Closed, Failed, Panicked] {
            assert_eq!(after_run(true, true, outcome), After::Done, "it drew: {outcome:?} is not about transparency");
            assert_eq!(after_run(false, false, outcome), After::Done, "opaque: {outcome:?}");
            assert_eq!(after_run(false, true, outcome), After::Done);
        }
    }

    #[test]
    fn restart_only_to_switch_on() {
        assert!(restart_needed(false, true), "created opaque, wanted see-through");
        assert!(!restart_needed(true, false), "created see-through, wanted opaque: drawn opaque at once");
        assert!(!restart_needed(true, true));
        assert!(!restart_needed(false, false));
        assert_eq!(note(false, true, None, false), Note::Restart);
        assert_eq!(note(true, false, None, false), Note::None);
        assert_eq!(note(true, true, None, false), Note::None);
        assert_eq!(note(false, false, None, false), Note::None);
        assert_eq!(note(false, true, Some(Blocked::NoCompositor), false), Note::Blocked(Blocked::NoCompositor));
        assert_eq!(note(true, true, Some(Blocked::SoftwareGl), false), Note::Blocked(Blocked::SoftwareGl));
        assert_eq!(note(false, false, Some(Blocked::NoCompositor), false), Note::None, "nothing asked, nothing to say");
        assert_eq!(note(false, false, None, true), Note::Failed);
        assert_eq!(note(false, true, None, true), Note::Failed);
        assert_eq!(note_text(Note::None), None);
        assert!(note_text(Note::Restart).unwrap().contains("next time TMOP starts"));
    }

    #[test]
    fn opacity_applies_at_once_only_in_a_window_created_see_through() {
        assert_eq!(shown_opacity(Os::Linux, true, false, false, 60), 60);
        assert_eq!(shown_opacity(Os::Linux, false, false, false, 60), 100, "an opaque window would only look darker");
        assert_eq!(shown_opacity(Os::Linux, true, false, false, 100), 100);
        assert_eq!(shown_opacity(Os::Linux, true, true, false, 60), 60, "Mesa on Linux keeps alpha");
        assert_eq!(shown_opacity(Os::MacOs, true, false, false, 45), 45);
        assert_eq!(shown_opacity(Os::Windows, true, false, true, 60), 60);
        assert_eq!(shown_opacity(Os::Windows, true, false, false, 60), 100, "switch off applies at once");
        assert_eq!(shown_opacity(Os::Windows, true, true, true, 60), 100, "GDI ignores alpha");
        assert_eq!(shown_opacity(Os::Linux, true, false, false, 5), OPACITY_MIN, "clamped");
    }

    #[test]
    fn opacity_is_clamped_and_garbage_is_the_default() {
        use serde_json::json;
        assert_eq!(opacity_from_json(&json!(60)), 60);
        assert_eq!(opacity_from_json(&json!(100)), 100);
        assert_eq!(opacity_from_json(&json!(30)), 30);
        assert_eq!(opacity_from_json(&json!(29)), 30);
        assert_eq!(opacity_from_json(&json!(0)), 30);
        assert_eq!(opacity_from_json(&json!(-5)), 30);
        assert_eq!(opacity_from_json(&json!(101)), 100);
        assert_eq!(opacity_from_json(&json!(1e12)), 100);
        assert_eq!(opacity_from_json(&json!(59.6)), 60);
        assert_eq!(opacity_from_json(&json!("60")), 100);
        assert_eq!(opacity_from_json(&json!(null)), 100);
        assert_eq!(opacity_from_json(&json!(true)), 100);
        assert_eq!(opacity_from_json(&json!([60])), 100);
    }

    #[test]
    fn rounded_only_where_the_system_composites_alpha() {
        assert_eq!(popout_corners(&facts(Display::Windows, false)), Corners::Rounded);
        assert_eq!(popout_corners(&Facts { software_gl: true, ..facts(Display::Windows, false) }), Corners::Square, "llvmpipe presents through GDI");
        assert_eq!(popout_corners(&facts(Display::MacOs, true)), Corners::Rounded);
        assert_eq!(popout_corners(&facts(Display::MacOs, false)), Corners::Square);
        assert_eq!(popout_corners(&facts(Display::Wayland, false)), Corners::Rounded);
        assert_eq!(popout_corners(&Facts { software_gl: true, ..facts(Display::Wayland, false) }), Corners::Rounded, "Mesa on Wayland keeps alpha");
        assert_eq!(popout_corners(&facts(Display::Other, true)), Corners::Square);
    }

    #[test]
    fn x11_needs_an_argb_config_and_a_compositor() {
        assert_eq!(popout_corners(&facts(Display::X11 { compositor: Some(true) }, true)), Corners::Rounded);
        assert_eq!(popout_corners(&facts(Display::X11 { compositor: Some(true) }, false)), Corners::Square, "the main window's popout has no ARGB visual");
        assert_eq!(popout_corners(&facts(Display::X11 { compositor: Some(false) }, true)), Corners::Square);
        assert_eq!(popout_corners(&facts(Display::X11 { compositor: None }, true)), Corners::Square);
    }

    #[test]
    fn the_variable_overrides() {
        assert_eq!(forced(Some(" Rounded ")), Some(Corners::Rounded));
        assert_eq!(forced(Some("square")), Some(Corners::Square));
        assert_eq!(forced(Some("bogus")), None);
        assert_eq!(forced(None), None);
        assert_eq!(popout_corners(&Facts { forced: Some(Corners::Rounded), ..facts(Display::X11 { compositor: Some(false) }, false) }), Corners::Rounded);
        assert_eq!(popout_corners(&Facts { forced: Some(Corners::Square), ..facts(Display::Wayland, true) }), Corners::Square);
    }
}
