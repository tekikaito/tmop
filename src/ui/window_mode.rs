//! The main window's two modes (#441): the full view and the compact mode, each with a size and a
//! place of its own. One window shows both; [`WindowModes`] says what to ask of the system when
//! the mode changes, and what of the window's state belongs to which mode.
//!
//! The system applies a new size, a new place or the end of "maximized" some frames after it was
//! asked. Until the window is where it was sent, nothing it reports is remembered, so the size of
//! one mode can never be saved as that of the other. What the system gives instead of what was
//! asked (a tiling window manager, a smaller screen) is not remembered either: only what changes
//! after that is.
//!
//! What was asked before a change of mode may also take effect after it, and look like an arrival or
//! like something the person did. So where something could still be under way, the window counts as
//! arrived only once it has stayed there for a while ([`HOLD`]).
//!
//! Maximized belongs to the full view. Maximizing the compact window opens the full view
//! maximized; its normal size is then set when it is un-maximized, as the system would go back to
//! the compact one. Full screen counts as maximized, and is left before a change of mode. On macOS
//! nothing says that a window was zoomed, so its zoom button is off in the compact mode.

use super::placement::{command_position, current_position, current_size, native_scale, Placement};
use super::MaximizedMemory;
use crate::settings::WindowPos;
use eframe::egui::{vec2, Vec2, ViewportCommand, ViewportInfo};

/// The full view's inner size until it has one of its own, and its smallest one.
pub const FULL_SIZE: [f32; 2] = [1320.0, 860.0];
pub const FULL_MIN: [f32; 2] = [900.0, 600.0];

/// How long the window may take to leave maximized or full screen (seconds).
const LEAVE_LIMIT: f64 = 3.0;
/// When a size and place that have not been reached are asked for once more: on a monitor with
/// another scale the first ones were converted with the scale of the monitor before.
const ASK_AGAIN: f64 = 0.25;
/// How long the window may take to reach its size and place.
const ARRIVE_LIMIT: f64 = 1.5;
/// How long it must have stayed there when something asked earlier may still take effect.
const HOLD: f64 = 0.8;
/// How long a window must be seen un-maximized before its normal size is set.
const RESTORED: f64 = 0.1;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Full,
    Compact,
}

/// The place and the inner size (points at zoom 1) of one mode's window.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Spot {
    pub position: Option<WindowPos>,
    pub size: Option<[f32; 2]>,
}

/// What one frame of [`WindowModes::frame`] asks for.
#[derive(Debug, Default, PartialEq)]
pub struct Frame {
    pub commands: Vec<ViewportCommand>,
    /// To remember for the mode shown ([`WindowModes::mode`], after the call).
    pub seen: Spot,
    /// To remember as the full view's maximized state.
    pub maximized: Option<bool>,
}

/// Where the window is sent.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Trip {
    want: Spot,
    /// Maximize it when it is there.
    maximize: bool,
    /// Something asked before may still take effect.
    unsure: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Step {
    Settled,
    /// Waits for the window to be neither maximized nor full screen (`asked`: since when).
    Leave { trip: Trip, asked: Option<f64> },
    /// The size and place were asked for at `since`; the window has them since `there`.
    Arrive { trip: Trip, since: f64, again: bool, there: Option<f64> },
}

/// The window as one frame sees it.
#[derive(Clone, Copy)]
struct Now<'a> {
    info: &'a ViewportInfo,
    ppp: f32,
    time: f64,
}

/// Which mode the window is in, and what of it is remembered.
#[derive(Debug)]
pub struct WindowModes {
    mode: Mode,
    step: Step,
    placement: Placement,
    maximized: MaximizedMemory,
    /// What the system gave instead of the size or place asked for.
    refused: Spot,
    /// The window was maximized in the compact mode: its normal size is still the compact one.
    /// Holds since when it has been seen un-maximized.
    borrowed: Option<Option<f64>>,
    /// The scale the smallest size was last sent at; `None` while the one the window was created
    /// with counts, which follows the monitor by itself.
    min_sent: Option<f32>,
    compact_min: [f32; 2],
    /// Nothing reports a zoomed window ([`Self::zoom_button`]).
    zoom_unseen: bool,
    zoom_off: bool,
}

/// Maximized or full screen.
fn filled(info: &ViewportInfo) -> bool {
    info.maximized == Some(true) || info.fullscreen == Some(true)
}

impl WindowModes {
    /// The window as it was created: in `mode`, at `restore` (see [`Placement::new`]), `maximized`
    /// when that was asked for. `compact_min`: the smallest inner size of the compact mode.
    pub fn new(mode: Mode, restore: Option<WindowPos>, maximized: bool, compact_min: [f32; 2]) -> Self {
        Self { mode, step: Step::Settled, placement: Placement::new(restore), maximized: MaximizedMemory::new(maximized), refused: Spot::default(), borrowed: None, min_sent: None, compact_min, zoom_unseen: cfg!(target_os = "macos"), zoom_off: false }
    }

    pub fn mode(&self) -> Mode {
        self.mode
    }

    /// Whether frames must follow at once: the window is on its way.
    pub fn moving(&self) -> bool {
        self.step != Step::Settled || matches!(self.borrowed, Some(Some(_)))
    }

    /// Whether the compact page is drawn in a window of `size` (points at zoom 1). On the way to
    /// the full view, also from maximized, it stays until there is room: the pages need the full
    /// view's smallest size.
    pub fn draws_compact(&self, size: Vec2) -> bool {
        self.mode == Mode::Compact || (self.moving() && (size.x < FULL_MIN[0] - 1.0 || size.y < FULL_MIN[1] - 1.0))
    }

    /// Changes to mode `to`, whose window belongs at `want`; `maximize` it when it is there.
    /// Returns the last size and place of the mode left, settled or not.
    pub fn switch(&mut self, to: Mode, want: Spot, maximize: bool) -> Spot {
        if to == self.mode {
            return Spot::default();
        }
        let last = self.latest();
        self.mode = to;
        // The last move is not over, was not done in time, or the window is still to be maximized.
        let unsure = self.moving() || self.refused != Spot::default() || self.maximized.waiting;
        self.step = Step::Leave { trip: Trip { want, maximize, unsure }, asked: None };
        self.placement = Placement::default();
        self.maximized = MaximizedMemory::new(maximize);
        self.refused = Spot::default();
        self.borrowed = None;
        last
    }

    /// The last size and place seen of the mode shown, settled or not; nothing while the window
    /// is on its way, or has not been seen in its own size since it was maximized in the compact mode.
    pub fn latest(&self) -> Spot {
        if self.step != Step::Settled {
            return Spot::default();
        }
        let (position, size) = self.placement.latest();
        Spot { position: position.filter(|p| self.refused.position != Some(*p)), size: size.filter(|s| self.refused.size != Some(*s)) }
    }

    /// The smallest inner size as a command. The full view's does not depend on egui's zoom, as
    /// at the start; the compact one grows with it, so that its page always fits.
    fn minimum(&self, info: &ViewportInfo, ppp: f32) -> ViewportCommand {
        ViewportCommand::MinInnerSize(match self.mode {
            Mode::Full => points(FULL_MIN, info, ppp),
            Mode::Compact => self.compact_min.into(),
        })
    }

    /// One frame of the window at `time` (seconds, any origin). `spot`: where the window of a
    /// mode belongs, asked only when it is needed.
    pub fn frame(&mut self, info: &ViewportInfo, ppp: f32, time: f64, spot: impl FnOnce(Mode) -> Spot) -> Frame {
        let mut out = Frame::default();
        if info.minimized == Some(true) || ppp <= 0.0 {
            // It says nothing about its size, and the time does not count.
            if let Step::Arrive { since, .. } = &mut self.step {
                *since = time;
            }
            return out;
        }
        let now = Now { info, ppp, time };
        match self.step {
            Step::Leave { trip, asked } => match asked {
                None if filled(info) => {
                    out.commands = vec![ViewportCommand::Fullscreen(false), ViewportCommand::Maximized(false)];
                    self.step = Step::Leave { trip, asked: Some(time) };
                }
                Some(since) if filled(info) && time - since < LEAVE_LIMIT => {}
                _ => {
                    self.send(&trip, now, &mut out);
                    self.step = Step::Arrive { trip, since: time, again: false, there: None };
                }
            },
            Step::Arrive { trip, since, again, there } => self.arrive(trip, since, again, there, now, &mut out),
            Step::Settled => self.settled(now, spot, &mut out),
        }
        self.zoom_button(&mut out);
        out
    }

    fn arrive(&mut self, trip: Trip, since: f64, again: bool, there: Option<f64>, now: Now<'_>, out: &mut Frame) {
        let Now { info, ppp, time } = now;
        if filled(info) {
            // Maximized by something asked before: that is left once more. Else by the person.
            self.step = if trip.unsure { Step::Leave { trip: Trip { unsure: false, ..trip }, asked: None } } else { Step::Settled };
            return;
        }
        let size = current_size(info, ppp);
        let position = current_position(info, ppp);
        let sized = near_size(trip.want.size, size);
        // Where no place is reported (Wayland) there is none to wait for.
        let placed = near_position(trip.want.position, position);
        let there = (sized && placed).then(|| there.unwrap_or(time));
        let hold = if trip.unsure { HOLD } else { 0.0 };
        if there.is_some_and(|t| time - t >= hold) || (there.is_none() && time - since >= ARRIVE_LIMIT) {
            self.refused = Spot { position: position.filter(|_| !placed), size: size.filter(|_| !sized) };
            if trip.maximize {
                out.commands.push(ViewportCommand::Maximized(true));
            }
            self.step = Step::Settled;
            return;
        }
        let ask = there.is_none() && !again && time - since >= ASK_AGAIN;
        if ask {
            self.send(&trip, now, out);
        }
        self.step = Step::Arrive { trip, since, again: again || ask, there };
    }

    /// Sends the window to where `trip` goes. The size goes first: a move to a monitor with another
    /// scale keeps the size in points.
    fn send(&mut self, trip: &Trip, now: Now<'_>, out: &mut Frame) {
        let Now { info, ppp, .. } = now;
        out.commands.push(self.minimum(info, ppp));
        self.min_sent = Some(ppp);
        if let Some(size) = trip.want.size {
            out.commands.push(ViewportCommand::InnerSize(points(size, info, ppp)));
        }
        if let Some(p) = &trip.want.position {
            out.commands.push(ViewportCommand::OuterPosition(command_position(p, ppp)));
        }
    }

    /// Off in the compact mode where a zoomed window does not say so: its size would be taken for
    /// the compact one.
    fn zoom_button(&mut self, out: &mut Frame) {
        let off = self.zoom_unseen && self.mode == Mode::Compact;
        if off != self.zoom_off {
            self.zoom_off = off;
            // Before a command that maximizes.
            out.commands.insert(0, ViewportCommand::EnableButtons { close: true, minimized: true, maximize: !off });
        }
    }

    fn settled(&mut self, now: Now<'_>, spot: impl FnOnce(Mode) -> Spot, out: &mut Frame) {
        let Now { info, ppp, time } = now;
        if self.mode == Mode::Compact && filled(info) {
            self.mode = Mode::Full;
            self.placement = Placement::default();
            self.maximized = MaximizedMemory::new(false);
            self.refused = Spot::default();
            self.borrowed = Some(None);
            out.commands.push(self.minimum(info, ppp));
            self.min_sent = Some(ppp);
        }
        if let Some(free) = self.borrowed {
            if filled(info) {
                self.borrowed = Some(None);
            } else {
                let since = free.unwrap_or(time);
                if time - since >= RESTORED {
                    self.borrowed = None;
                    let trip = Trip { want: spot(Mode::Full), maximize: false, unsure: false };
                    self.send(&trip, now, out);
                    self.step = Step::Arrive { trip, since: time, again: false, there: None };
                } else {
                    self.borrowed = Some(Some(since));
                }
                return;
            }
        }
        // Sent in pixels, so again when the scale or egui's zoom changed.
        let zoomed = (ppp / native_scale(info, ppp) - 1.0).abs() > 1e-3;
        if self.min_sent.map_or(self.mode == Mode::Compact && zoomed, |at| (at - ppp).abs() > 1e-3) {
            out.commands.push(self.minimum(info, ppp));
            self.min_sent = Some(ppp);
        }
        if self.mode == Mode::Full {
            out.maximized = self.maximized.observe(info.maximized, time);
        }
        if self.borrowed.is_some() {
            return;
        }
        let frame = self.placement.frame(info, ppp, time);
        if let Some(p) = frame.move_to {
            out.commands.push(ViewportCommand::OuterPosition(p));
        }
        out.seen = Spot { position: changed(&mut self.refused.position, frame.position), size: changed(&mut self.refused.size, frame.size) };
    }
}

/// `size` (points at zoom 1) in the points of a command, which the zoom is part of.
fn points(size: [f32; 2], info: &ViewportInfo, ppp: f32) -> Vec2 {
    vec2(size[0], size[1]) * (native_scale(info, ppp) / ppp)
}

/// Whether the window has the size asked for, give or take the rounding to pixels.
fn near_size(want: Option<[f32; 2]>, now: Option<[f32; 2]>) -> bool {
    match (want, now) {
        (Some(w), Some(n)) => (w[0] - n[0]).abs() <= 1.5 && (w[1] - n[1]).abs() <= 1.5,
        (want, _) => want.is_none(),
    }
}

/// The same for the place; one that is not reported counts as reached.
fn near_position(want: Option<WindowPos>, now: Option<WindowPos>) -> bool {
    match (want, now) {
        (Some(w), Some(n)) => (w.x - n.x).abs() <= 1 && (w.y - n.y).abs() <= 1,
        _ => true,
    }
}

/// `value` unless it is still the one `refused`; another one ends that.
fn changed<T: Copy + PartialEq>(refused: &mut Option<T>, value: Option<T>) -> Option<T> {
    let value = value?;
    if *refused == Some(value) {
        return None;
    }
    *refused = None;
    Some(value)
}

/// Where a window `size` pixels large has to be to lie on the screen its top left corner `at` is
/// on, moved no further than needed. `screens`: work areas, `[left, top, right, bottom]`.
pub fn fit_on_screen(at: WindowPos, size: [i32; 2], screens: &[[i32; 4]]) -> WindowPos {
    // A window's frame reaches a few pixels past the work area on Windows.
    let gap = |v: i32, lo: i32, hi: i32| (lo - v).max(v - hi).max(0);
    let Some([l, t, r, b]) = screens.iter().copied().min_by_key(|s| gap(at.x, s[0], s[2]) + gap(at.y, s[1], s[3])) else { return at };
    WindowPos { x: at.x.min(r - size[0]).max(l), y: at.y.min(b - size[1]).max(t), ..at }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{pos2, Rect};

    const COMPACT_MIN: [f32; 2] = [360.0, 168.0];

    fn at(x: i32, y: i32) -> Option<WindowPos> {
        Some(WindowPos { x, y, scale: 1.0 })
    }

    /// A made-up window system: commands take effect `delay` frames later. Un-maximizing goes
    /// back to the normal rectangle it had, as Windows does.
    struct System {
        modes: WindowModes,
        full: Spot,
        full_maximized: bool,
        compact: Spot,
        normal: (WindowPos, [f32; 2]),
        maximized: bool,
        fullscreen: bool,
        min: [f32; 2],
        zoom_button: bool,
        /// A tiling window manager: sizes and places are not taken.
        tiled: bool,
        delay: usize,
        queue: Vec<Vec<ViewportCommand>>,
        time: f64,
    }

    impl System {
        fn new(delay: usize) -> Self {
            let full = Spot { position: at(100, 50), size: Some([1320.0, 860.0]) };
            Self {
                modes: WindowModes::new(Mode::Full, full.position, false, COMPACT_MIN),
                full,
                full_maximized: false,
                compact: Spot { position: at(900, 300), size: Some([380.0, 528.0]) },
                normal: (full.position.unwrap(), full.size.unwrap()),
                maximized: false,
                fullscreen: false,
                min: FULL_MIN,
                zoom_button: true,
                tiled: false,
                delay,
                queue: Vec::new(),
                time: 0.0,
            }
        }

        fn info(&self) -> ViewportInfo {
            let (pos, size) = if self.maximized || self.fullscreen { (WindowPos { x: -8, y: -8, scale: 1.0 }, [2560.0, 1400.0]) } else { self.normal };
            let min = pos2(pos.x as f32, pos.y as f32);
            ViewportInfo {
                native_pixels_per_point: Some(1.0),
                outer_rect: Some(Rect::from_min_size(min, vec2(size[0] + 16.0, size[1] + 39.0))),
                inner_rect: Some(Rect::from_min_size(min + vec2(8.0, 31.0), size.into())),
                maximized: Some(self.maximized),
                minimized: Some(false),
                fullscreen: Some(self.fullscreen),
                ..Default::default()
            }
        }

        fn apply(&mut self, c: ViewportCommand) {
            match c {
                ViewportCommand::Maximized(on) => self.maximized = on,
                ViewportCommand::Fullscreen(on) => self.fullscreen = on,
                ViewportCommand::MinInnerSize(s) => {
                    self.min = s.into();
                    if !self.tiled {
                        self.normal.1 = [self.normal.1[0].max(s.x), self.normal.1[1].max(s.y)];
                    }
                }
                ViewportCommand::InnerSize(s) if !self.tiled => {
                    self.maximized = false;
                    self.normal.1 = [s.x.max(self.min[0]), s.y.max(self.min[1])];
                }
                ViewportCommand::OuterPosition(p) if !self.tiled => (self.normal.0.x, self.normal.0.y) = (p.x as i32, p.y as i32),
                ViewportCommand::InnerSize(_) | ViewportCommand::OuterPosition(_) => {}
                ViewportCommand::EnableButtons { maximize, .. } => self.zoom_button = maximize,
                other => panic!("not expected: {other:?}"),
            }
        }

        fn frame(&mut self) {
            self.time += 0.016;
            let (full, compact) = (self.full, self.compact);
            let out = self.modes.frame(&self.info(), 1.0, self.time, |m| if m == Mode::Full { full } else { compact });
            let slot = if self.modes.mode() == Mode::Full { &mut self.full } else { &mut self.compact };
            slot.position = out.seen.position.or(slot.position);
            slot.size = out.seen.size.or(slot.size);
            self.full_maximized = out.maximized.unwrap_or(self.full_maximized);
            self.queue.push(out.commands);
            if self.queue.len() > self.delay {
                for c in self.queue.remove(0) {
                    self.apply(c);
                }
            }
        }

        fn run(&mut self, seconds: f64) {
            let end = self.time + seconds;
            while self.time < end {
                self.frame();
            }
        }

        fn switch(&mut self, to: Mode) {
            let from = self.modes.mode();
            let want = if to == Mode::Full { self.full } else { self.compact };
            let last = self.modes.switch(to, want, to == Mode::Full && self.full_maximized);
            let slot = if from == Mode::Full { &mut self.full } else { &mut self.compact };
            slot.position = last.position.or(slot.position);
            slot.size = last.size.or(slot.size);
        }
    }

    #[test]
    fn each_mode_keeps_its_own_size_and_place() {
        for delay in [0, 1, 5, 14] {
            let mut s = System::new(delay);
            let (full, compact) = (s.full, s.compact);
            s.run(1.0);
            for _ in 0..3 {
                s.switch(Mode::Compact);
                s.run(3.0);
                assert_eq!((s.normal, s.min), ((compact.position.unwrap(), compact.size.unwrap()), COMPACT_MIN), "delay {delay}");
                s.switch(Mode::Full);
                s.run(3.0);
                assert_eq!((s.normal, s.min), ((full.position.unwrap(), full.size.unwrap()), FULL_MIN), "delay {delay}");
                assert_eq!((s.full, s.compact), (full, compact), "delay {delay}");
            }
        }
    }

    /// Windows reports the maximized window's size and place a frame before it says "maximized", so
    /// for that frame they look like the window's own.
    #[test]
    fn the_maximized_size_is_never_kept_as_the_normal_one() {
        let mut s = System::new(1);
        let full = s.full;
        s.run(1.0);
        let maximize = |s: &mut System| {
            s.maximized = true;
            let early = ViewportInfo { maximized: Some(false), ..s.info() };
            s.time += 0.016;
            s.modes.frame(&early, 1.0, s.time, |_| full);
            s.run(1.0);
        };
        maximize(&mut s);
        assert_eq!(s.modes.latest(), full, "what an exit saves");
        s.switch(Mode::Compact);
        s.run(3.0);
        assert_eq!(s.full, full);
        s.switch(Mode::Full);
        s.run(3.0);
        assert!(s.maximized);
        s.maximized = false;
        s.run(1.0);
        assert_eq!((s.normal, s.full), ((full.position.unwrap(), full.size.unwrap()), full));
    }

    /// A resize the settle time has not saved yet is kept when the mode changes, for its own mode;
    /// on the way there is nothing to save (TMOP may end at any frame).
    #[test]
    fn a_switch_and_an_exit_keep_the_sizes_apart() {
        for delay in [0, 3, 12] {
            let mut s = System::new(delay);
            s.run(1.0);
            s.normal.1 = [1000.0, 700.0];
            s.frame();
            let compact = s.compact;
            s.switch(Mode::Compact);
            assert_eq!(s.full.size, Some([1000.0, 700.0]));
            for _ in 0..200 {
                s.frame();
                let last = s.modes.latest();
                assert!(last.size.is_none_or(|v| Some(v) == compact.size) && last.position.is_none_or(|v| Some(v) == compact.position), "delay {delay}: {last:?}");
            }
            assert_eq!(s.modes.latest(), compact);
            // Back and forth faster than the window can follow.
            for to in [Mode::Full, Mode::Compact, Mode::Full, Mode::Compact, Mode::Full] {
                s.switch(to);
                s.run(0.05);
            }
            s.run(3.0);
            assert_eq!((s.full.size, s.compact), (Some([1000.0, 700.0]), compact), "delay {delay}");
            assert_eq!(s.normal.1, [1000.0, 700.0]);
        }
    }

    /// Any switches at any pace, with answers up to half a second late: at no frame does an exit
    /// save one mode's size or place as the other's, and the window ends where its mode belongs.
    #[test]
    fn late_answers_are_not_taken_for_an_arrival() {
        let mut seed = 0x2545_F491_4F6C_DD1D_u64;
        let mut random = |n: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed % n
        };
        for run in 0..1500 {
            let mut s = System::new(random(31) as usize);
            s.run(1.0);
            let max = random(3) == 0;
            if max {
                s.maximized = true;
                s.run(1.0);
            }
            let (full, compact, delay) = (s.full, s.compact, s.delay);
            for step in 0..random(6) + 1 {
                let to = if s.modes.mode() == Mode::Full { Mode::Compact } else { Mode::Full };
                s.switch(to);
                for frame in 0..random(90) {
                    s.frame();
                    let (last, own) = (s.modes.latest(), if s.modes.mode() == Mode::Full { full } else { compact });
                    assert!(last.size.is_none_or(|v| Some(v) == own.size) && last.position.is_none_or(|v| Some(v) == own.position), "run {run}, delay {delay}, switch {step}, frame {frame}: {last:?}");
                    assert_eq!((s.full, s.compact, s.full_maximized, s.modes.mode()), (full, compact, max, to), "run {run}, delay {delay}, switch {step}, frame {frame}");
                }
            }
            s.run(8.0);
            let (at, big) = if s.modes.mode() == Mode::Full { (full, max) } else { (compact, false) };
            assert_eq!((s.full, s.compact, s.full_maximized), (full, compact, max), "run {run}, delay {delay}");
            assert_eq!((s.normal, s.maximized), ((at.position.unwrap(), at.size.unwrap()), big), "run {run}, delay {delay}");
        }
    }

    /// Where nothing reports a zoomed window (macOS) its button is off in the compact mode, also
    /// when TMOP starts in it, and on again in the full view.
    #[test]
    fn the_zoom_button_is_off_while_compact_on_macos() {
        for unseen in [false, true] {
            let mut s = System::new(1);
            s.modes.zoom_unseen = unseen;
            s.run(1.0);
            assert!(s.zoom_button);
            for (to, on) in [(Mode::Compact, !unseen), (Mode::Full, true), (Mode::Compact, !unseen)] {
                s.switch(to);
                s.run(0.1);
                assert_eq!(s.zoom_button, on, "{to:?}");
            }
            let mut m = WindowModes { zoom_unseen: unseen, ..WindowModes::new(Mode::Compact, None, false, COMPACT_MIN) };
            assert_eq!(m.frame(&s.info(), 1.0, 0.0, |_| Spot::default()).commands.len(), usize::from(unseen));
        }
    }

    #[test]
    fn leaving_a_maximized_full_view_keeps_what_it_was() {
        for fullscreen in [false, true] {
            let mut s = System::new(2);
            s.run(1.0);
            (s.maximized, s.fullscreen) = (true, fullscreen);
            s.run(1.0);
            let full = s.full;
            assert!(s.full_maximized);
            s.switch(Mode::Compact);
            s.run(3.0);
            assert!(!s.maximized && !s.fullscreen);
            assert_eq!(s.normal, (s.compact.position.unwrap(), s.compact.size.unwrap()));
            assert_eq!((s.full, s.full_maximized), (full, true));
            // The full view comes back as it was, and has its normal size below that.
            s.switch(Mode::Full);
            s.run(3.0);
            assert!(s.maximized && s.full_maximized);
            assert_eq!(s.normal, (full.position.unwrap(), full.size.unwrap()));
            s.maximized = false;
            s.run(3.0);
            assert_eq!((s.full, s.full_maximized), (full, false));
        }
    }

    #[test]
    fn maximizing_the_compact_window_opens_the_full_view() {
        for (delay, fullscreen) in [(0, false), (4, false), (4, true)] {
            let mut s = System::new(delay);
            s.run(1.0);
            s.switch(Mode::Compact);
            s.run(3.0);
            let (full, compact) = (s.full, s.compact);
            (s.maximized, s.fullscreen) = (!fullscreen, fullscreen);
            s.frame();
            assert_eq!(s.modes.mode(), Mode::Full);
            s.run(3.0);
            assert_eq!((s.maximized, s.fullscreen), (!fullscreen, fullscreen), "it stays as it is");
            assert_eq!((s.full, s.compact, s.min), (full, compact, FULL_MIN));
            assert_eq!(s.full_maximized, !fullscreen);
            assert_eq!(s.modes.latest(), Spot::default(), "an exit now keeps the full view's own size");
            // The system goes back to the compact rectangle; the full view gets its own.
            (s.maximized, s.fullscreen) = (false, false);
            s.run(3.0);
            assert_eq!(s.normal, (full.position.unwrap(), full.size.unwrap()));
            assert_eq!((s.full, s.compact, s.full_maximized), (full, compact, false));
        }
    }

    /// Where the system decides (a tiling window manager), its size is not taken for either mode
    /// until it changes.
    #[test]
    fn a_size_the_system_gives_instead_is_not_remembered() {
        let mut s = System::new(1);
        s.run(1.0);
        let (full, compact) = (s.full, s.compact);
        s.tiled = true;
        s.switch(Mode::Compact);
        s.run(5.0);
        assert!(!s.modes.moving());
        assert_eq!((s.full, s.compact, s.modes.latest()), (full, compact, Spot::default()));
        s.normal.1 = [640.0, 700.0];
        s.run(1.0);
        assert_eq!((s.full, s.compact.size), (full, Some([640.0, 700.0])));
    }

    /// The first time the compact mode has no place: the window stays where it is, and that is
    /// remembered as the compact place.
    #[test]
    fn a_mode_without_a_place_stays_where_the_window_is() {
        let mut s = System::new(1);
        s.compact.position = None;
        s.run(1.0);
        s.switch(Mode::Compact);
        s.run(3.0);
        assert_eq!((s.compact.position, s.normal.0), (at(100, 50), at(100, 50).unwrap()));
    }

    /// Sizes do not depend on egui's zoom; the compact minimum does, and follows it.
    #[test]
    fn commands_are_converted_with_the_zoom() {
        // Without the zoom button's own command, which only macOS gets (it has a test of its own).
        let modes = |mode| WindowModes { zoom_unseen: false, ..WindowModes::new(mode, None, false, COMPACT_MIN) };
        let mut m = modes(Mode::Full);
        let info = ViewportInfo { native_pixels_per_point: Some(1.25), inner_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(700.0, 500.0))), ..Default::default() };
        let want = Spot { position: at(200, 100), size: Some([380.0, 528.0]) };
        m.switch(Mode::Compact, want, false);
        // Zoom 2: 2.5 pixels per point.
        let out = m.frame(&info, 2.5, 0.0, |_| Spot::default());
        assert_eq!(out.commands, [ViewportCommand::MinInnerSize(COMPACT_MIN.into()), ViewportCommand::InnerSize(vec2(190.0, 264.0)), ViewportCommand::OuterPosition(pos2(80.0, 40.0))]);
        m.switch(Mode::Full, want, false);
        assert_eq!(m.frame(&info, 2.5, 0.1, |_| want).commands[0], ViewportCommand::MinInnerSize(vec2(450.0, 300.0)));
        // Created compact: the minimum is sent once the zoom is not 1, and again when it changes.
        let mut m = modes(Mode::Compact);
        assert!(m.frame(&info, 1.25, 0.0, |_| want).commands.is_empty());
        assert_eq!(m.frame(&info, 1.5, 0.1, |_| want).commands, [ViewportCommand::MinInnerSize(COMPACT_MIN.into())]);
        assert!(m.frame(&info, 1.5, 0.2, |_| want).commands.is_empty());
        assert_eq!(m.frame(&info, 1.25, 0.3, |_| want).commands.len(), 1);
    }

    /// The full view's pages are not drawn in a window too small for them.
    #[test]
    fn the_compact_page_stays_until_there_is_room() {
        let mut s = System::new(3);
        s.run(1.0);
        assert!(!s.modes.draws_compact(vec2(500.0, 300.0)), "a full view a tiling system made small stays one");
        s.switch(Mode::Compact);
        assert!(s.modes.draws_compact(vec2(1320.0, 860.0)));
        s.run(3.0);
        s.switch(Mode::Full);
        assert!(s.modes.draws_compact(vec2(380.0, 528.0)) && !s.modes.draws_compact(vec2(900.0, 600.0)));
        s.run(3.0);
        assert!(!s.modes.draws_compact(vec2(1320.0, 860.0)));
        // The compact window maximized and back: no page of the full view in the compact size.
        s.switch(Mode::Compact);
        s.run(3.0);
        s.maximized = true;
        s.run(1.0);
        assert!(!s.modes.draws_compact(vec2(2560.0, 1400.0)));
        // The system may go back to the old rectangle, below the new smallest size.
        (s.maximized, s.normal.1) = (false, [380.0, 528.0]);
        let mut small = 0;
        while s.normal.1[0] < FULL_MIN[0] {
            s.frame();
            assert!(s.modes.draws_compact(vec2(380.0, 528.0)), "frame {small}");
            small += 1;
        }
        assert!(small > 5 && small < 60, "{small} frames");
        s.run(1.0);
        assert_eq!(s.normal.1, [1320.0, 860.0]);
    }

    #[test]
    fn a_window_is_moved_onto_its_screen() {
        let screens = [[0, 0, 1920, 1040], [1920, 0, 3840, 1040]];
        let p = |x, y| WindowPos { x, y, scale: 1.0 };
        assert_eq!(fit_on_screen(p(1500, 600), [1320, 860], &screens), p(600, 180));
        assert_eq!(fit_on_screen(p(3400, 100), [1320, 860], &screens), p(2520, 100));
        assert_eq!(fit_on_screen(p(100, 50), [1320, 860], &screens), p(100, 50), "it fits: not moved");
        assert_eq!(fit_on_screen(p(-8, -8), [2500, 1400], &screens), p(0, 0), "too large: the title bar stays in view");
        assert_eq!(fit_on_screen(p(5, 5), [10, 10], &[]), p(5, 5));
    }
}
