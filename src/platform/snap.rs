//! Windows 11's snap layouts for TMOP's own title bar: the choice of window arrangements that Windows
//! shows while the pointer rests on a window's maximize button.
//!
//! Windows shows them where the window answers `WM_NCHITTEST` with `HTMAXBUTTON`, and winit answers
//! for the whole window that it is content. [`install`] therefore puts a window procedure in front of
//! winit's. From then on the mouse messages over the button are those of a window frame, which winit
//! does not read and for which Windows would draw a button of its own. They are handed on as the ones
//! for content, so the button that egui draws lights up and is clicked as before.
//!
//! Everything here runs on the thread of the window. Without [`install`], and on other systems,
//! [`show_button`] only notes the place.

use std::cell::Cell;

/// Left, top, right and bottom in pixels of the window's content.
pub type Place = [i32; 4];

thread_local! {
    static BUTTON: Cell<Option<Place>> = const { Cell::new(None) };
    static INSTALLED: Cell<bool> = const { Cell::new(false) };
}

/// Where the maximize button was drawn.
pub fn show_button(place: Option<Place>) {
    BUTTON.set(place);
}

/// Whether the system shows its snap layouts at the button.
pub fn installed() -> bool {
    INSTALLED.get()
}

/// Whether the button is at (`x`, `y`).
#[cfg_attr(not(windows), allow(dead_code))]
fn on_button(x: i32, y: i32) -> bool {
    BUTTON.get().is_some_and(|[l, t, r, b]| (l..r).contains(&x) && (t..b).contains(&y))
}

#[cfg(not(windows))]
pub fn install(_hwnd: isize) {}

/// Has Windows 11 show its snap layouts at the maximize button of the window `hwnd` (0: none).
/// Earlier versions have none, and there nothing is changed.
#[cfg(windows)]
pub fn install(hwnd: isize) {
    use crate::pro::winutil::{Key, View};
    use windows::Win32::System::Registry::HKEY_LOCAL_MACHINE;
    let build = || Key::open(HKEY_LOCAL_MACHINE, r"SOFTWARE\Microsoft\Windows NT\CurrentVersion", View::Default)?.string("CurrentBuild")?.parse::<u32>().ok();
    if hwnd != 0 && build().is_some_and(|b| b >= 22000) {
        win::attach(hwnd);
    }
}

#[cfg(windows)]
mod win {
    use super::{on_button, INSTALLED};
    use std::cell::Cell;
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
    use windows::Win32::Graphics::Gdi::ScreenToClient;
    use windows::Win32::UI::Input::KeyboardAndMouse::{TrackMouseEvent, TME_LEAVE, TME_NONCLIENT, TRACKMOUSEEVENT, TRACKMOUSEEVENT_FLAGS};
    use windows::Win32::UI::WindowsAndMessaging::{
        CallWindowProcW, DefWindowProcW, GetWindowLongPtrW, SetWindowLongPtrW, GWLP_WNDPROC, HTCLIENT, HTMAXBUTTON, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_NCHITTEST, WM_NCLBUTTONDBLCLK, WM_NCLBUTTONDOWN,
        WM_NCLBUTTONUP, WM_NCMOUSELEAVE, WM_NCMOUSEMOVE, WM_NCRBUTTONDBLCLK, WM_NCRBUTTONDOWN, WM_NCRBUTTONUP, WM_RBUTTONDOWN, WM_RBUTTONUP, WNDPROC,
    };

    /// In `Win32::UI::Controls`, a module TMOP needs nothing else of.
    pub const WM_MOUSELEAVE: u32 = 0x02A3;

    thread_local! {
        static BEFORE: Cell<WNDPROC> = const { Cell::new(None) };
        /// The pointer is over the button, as far as the messages so far tell.
        static OVER: Cell<bool> = const { Cell::new(false) };
    }

    pub fn attach(hwnd: isize) {
        let h = HWND(hwnd as *mut _);
        // SAFETY: a window of this thread. Its procedure is kept before `proc` takes its place, and
        // `proc` hands it everything it does not answer itself.
        unsafe {
            let before = GetWindowLongPtrW(h, GWLP_WNDPROC);
            if before == 0 || INSTALLED.get() {
                return;
            }
            BEFORE.set(std::mem::transmute::<isize, WNDPROC>(before));
            INSTALLED.set(SetWindowLongPtrW(h, GWLP_WNDPROC, proc as *const () as isize) != 0);
        }
    }

    /// The same press or release on content, for one on the button. A second press within the
    /// double-click time is a press like any other, as on the other buttons.
    fn on_content(msg: u32) -> Option<u32> {
        Some(match msg {
            WM_NCLBUTTONDOWN | WM_NCLBUTTONDBLCLK => WM_LBUTTONDOWN,
            WM_NCLBUTTONUP => WM_LBUTTONUP,
            WM_NCRBUTTONDOWN | WM_NCRBUTTONDBLCLK => WM_RBUTTONDOWN,
            WM_NCRBUTTONUP => WM_RBUTTONUP,
            _ => return None,
        })
    }

    /// The point of a frame message, which is on the screen, in the window's content.
    fn content_point(h: HWND, l: LPARAM) -> POINT {
        let mut p = POINT { x: l.0 as i16 as i32, y: (l.0 >> 16) as i16 as i32 };
        // SAFETY: `p` is valid; for a window that is gone it stays as it is.
        let _ = unsafe { ScreenToClient(h, &mut p) };
        p
    }

    fn packed(p: POINT) -> LPARAM {
        LPARAM(((p.y as u16 as u32) << 16 | p.x as u16 as u32) as isize)
    }

    /// Asks for the message that the pointer has left: at once where it is not there now.
    fn tell_of_leaving(h: HWND, part: TRACKMOUSEEVENT_FLAGS) {
        let mut t = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: part, hwndTrack: h, dwHoverTime: 0 };
        // SAFETY: a filled structure. Should it fail, the button stays lit until the pointer is back.
        let _ = unsafe { TrackMouseEvent(&mut t) };
    }

    unsafe extern "system" fn proc(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        // SAFETY: the window's own procedure with a message of its own; no borrow is held, as it
        // may send further messages and so come back here.
        let pass = |msg: u32, w: WPARAM, l: LPARAM| unsafe {
            match BEFORE.get() {
                Some(before) => CallWindowProcW(Some(before), h, msg, w, l),
                None => DefWindowProcW(h, msg, w, l),
            }
        };
        let button = w.0 == HTMAXBUTTON as usize;
        match msg {
            WM_NCHITTEST => {
                let hit = pass(msg, w, l);
                let p = content_point(h, l);
                if hit.0 == HTCLIENT as isize && on_button(p.x, p.y) { LRESULT(HTMAXBUTTON as isize) } else { hit }
            }
            WM_NCMOUSEMOVE if button => {
                if !OVER.replace(true) {
                    tell_of_leaving(h, TME_LEAVE | TME_NONCLIENT);
                }
                pass(WM_MOUSEMOVE, WPARAM(0), packed(content_point(h, l)));
                // Windows too: the layouts are its answer.
                pass(msg, w, l)
            }
            // From the button to the content or out of the window. winit's own request ended when
            // the pointer came onto the button, so it is made again; out of the window it is
            // answered at once.
            WM_NCMOUSELEAVE | WM_MOUSEMOVE => {
                if OVER.replace(false) {
                    tell_of_leaving(h, TME_LEAVE);
                }
                pass(msg, w, l)
            }
            // Left the content for the button, which is content to egui.
            WM_MOUSELEAVE if OVER.get() => LRESULT(0),
            _ => match on_content(msg).filter(|_| button) {
                // Not to Windows as well: it would draw and follow a button of its own.
                Some(as_content) => {
                    pass(as_content, WPARAM(0), packed(content_point(h, l)));
                    LRESULT(0)
                }
                None => pass(msg, w, l),
            },
        }
    }

    #[cfg(test)]
    mod tests {
        use super::super::show_button;
        use super::*;
        use std::cell::RefCell;
        use windows::core::w;
        use windows::Win32::Graphics::Gdi::ClientToScreen;
        use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, SendMessageW, HTCAPTION, WS_POPUP};

        thread_local! {
            static SEEN: RefCell<Vec<(u32, isize)>> = const { RefCell::new(Vec::new()) };
        }

        /// Stands in for winit: writes down what reaches it.
        unsafe extern "system" fn inner(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
            SEEN.with_borrow_mut(|s| s.push((msg, l.0)));
            unsafe { DefWindowProcW(h, msg, w, l) }
        }

        /// A window that is never shown, with the button at 200..240 x 10..50.
        #[test]
        fn the_button_is_a_frame_to_windows_and_content_to_winit() {
            // SAFETY: a window of this thread, destroyed at the end.
            unsafe {
                let h = CreateWindowExW(Default::default(), w!("STATIC"), w!("TMOP test"), WS_POPUP, 100, 100, 400, 300, None, None, None, None).unwrap();
                SetWindowLongPtrW(h, GWLP_WNDPROC, inner as *const () as isize);
                attach(h.0 as isize);
                assert!(INSTALLED.get());
                let screen = |x: i32, y: i32| {
                    let mut p = POINT { x, y };
                    assert!(ClientToScreen(h, &mut p).as_bool());
                    packed(p)
                };
                let send = |msg: u32, hit: u32, l: LPARAM| {
                    SEEN.take();
                    let r = SendMessageW(h, msg, Some(WPARAM(hit as usize)), Some(l)).0;
                    (r, SEEN.take())
                };
                let (on, at) = (screen(220, 30), packed(POINT { x: 220, y: 30 }).0);

                assert_eq!(send(WM_NCHITTEST, 0, on).0, HTCLIENT as isize, "no button yet");
                show_button(Some([200, 10, 240, 50]));
                assert_eq!(send(WM_NCHITTEST, 0, on).0, HTMAXBUTTON as isize);
                for (x, y) in [(199, 30), (240, 30), (220, 9), (220, 50)] {
                    assert_eq!(send(WM_NCHITTEST, 0, screen(x, y)).0, HTCLIENT as isize, "beside it at {x}, {y}");
                }

                // Onto the button: winit sees a move, and not that the pointer left the content.
                assert_eq!(send(WM_NCMOUSEMOVE, HTMAXBUTTON, on).1, [(WM_MOUSEMOVE, at), (WM_NCMOUSEMOVE, on.0)]);
                assert_eq!(send(WM_MOUSELEAVE, 0, LPARAM(0)).1, []);
                // A click, and a fast second one.
                assert_eq!(send(WM_NCLBUTTONDOWN, HTMAXBUTTON, on).1, [(WM_LBUTTONDOWN, at)]);
                assert_eq!(send(WM_NCLBUTTONUP, HTMAXBUTTON, on).1, [(WM_LBUTTONUP, at)]);
                assert_eq!(send(WM_NCLBUTTONDBLCLK, HTMAXBUTTON, on).1, [(WM_LBUTTONDOWN, at)]);
                // Away from it: the next leaving counts again.
                send(WM_NCMOUSELEAVE, 0, LPARAM(0));
                assert_eq!(send(WM_MOUSELEAVE, 0, LPARAM(0)).1, [(WM_MOUSELEAVE, 0)]);
                // The same when a pressed button kept the pointer's messages with the content.
                send(WM_NCMOUSEMOVE, HTMAXBUTTON, on);
                assert_eq!(send(WM_MOUSEMOVE, 0, LPARAM(at)).1, [(WM_MOUSEMOVE, at)]);
                assert_eq!(send(WM_MOUSELEAVE, 0, LPARAM(0)).1, [(WM_MOUSELEAVE, 0)]);
                // Other parts of a frame are none of its business: winit starts a drag this way.
                assert_eq!(send(WM_NCMOUSEMOVE, HTCAPTION, on).1, [(WM_NCMOUSEMOVE, on.0)]);

                DestroyWindow(h).unwrap();
            }
        }

        /// Screens left of or above the first one have negative places.
        #[test]
        fn places_keep_their_sign() {
            let p = packed(POINT { x: -1200, y: -7 });
            assert_eq!((p.0 as i16, (p.0 >> 16) as i16), (-1200, -7));
        }
    }
}
