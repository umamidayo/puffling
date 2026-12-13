//! The app's own title bar (the window has no Windows decorations).
//!
//! Moving and resizing are left to Windows: a hook answers `WM_NCHITTEST` with "caption"
//! over the bar and "edge" on the border (see `hit_test`), which also gives Aero Snap and
//! double-click maximize. Asking winit to start a drag from an iced press didn't work.
use super::Message;
use crate::icons;
use crate::theme::{self, tok, SEMIBOLD, SOFT, ts};
use crate::widgets::controls::hint;
use iced::widget::{button, container, row, text, tooltip::Position};
use iced::{Alignment, Element, Fill, Task, window};

pub const HEIGHT: f32 = 34.0;
/// Width of the resize border, in logical pixels.
const EDGE: f32 = 5.0;
/// Width of one window button; the three of them stay clickable at the bar's right end.
const BUTTON_W: f32 = 46.0;

#[derive(Debug, Clone, Copy)]
pub enum Msg {
    /// The window opened: install the hit-test hook.
    Opened(window::Id),
    ToggleMaximize,
    Minimize,
    Close,
    /// The window opened or was resized (its new size): ask whether it is maximized now.
    Resized(iced::Size),
    Maximized(bool),
}

/// The window command for a message; `Maximized` is state and handled by the app.
pub fn task(msg: Msg) -> Task<Message> {
    match msg {
        Msg::Opened(id) => window::run(id, |w| native::install(w)).discard(),
        Msg::ToggleMaximize => window::latest().and_then(window::toggle_maximize),
        Msg::Minimize => window::latest().and_then(|id| window::minimize(id, true)),
        Msg::Close => iced::exit(),
        Msg::Resized(_) => window::latest().and_then(window::is_maximized).map(|m| Message::Window(Msg::Maximized(m))),
        Msg::Maximized(_) => Task::none(),
    }
}

/// Restores the window and brings it to the front. Only works when Windows allows it, such as right
/// after a click on the app's notification; otherwise Windows flashes the taskbar button.
/// Not iced's `gain_focus`: it fakes a key press first, which uses up that permission.
pub fn bring_to_front() -> Task<Message> {
    window::latest().and_then(|id| window::minimize(id, false).chain(window::run(id, |w| native::to_front(w)).discard()))
}

/// What part of the window a point is, as Windows' `WM_NCHITTEST` asks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hit {
    Client,
    Caption,
    Left,
    Right,
    Top,
    Bottom,
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

/// `x`, `y`, `w`, `h` in physical pixels of the client area; `scale` = DPI / 96.
/// Maximized windows have no resize border.
pub fn hit_test(x: f32, y: f32, w: f32, h: f32, scale: f32, maximized: bool) -> Hit {
    if !maximized {
        let e = EDGE * scale;
        let corner = 2.0 * e;
        let (left, right, top, bottom) = (x < e, x >= w - e, y < e, y >= h - e);
        let (near_left, near_right, near_top, near_bottom) = (x < corner, x >= w - corner, y < corner, y >= h - corner);
        match () {
            _ if (top && near_left) || (left && near_top) => return Hit::TopLeft,
            _ if (top && near_right) || (right && near_top) => return Hit::TopRight,
            _ if (bottom && near_left) || (left && near_bottom) => return Hit::BottomLeft,
            _ if (bottom && near_right) || (right && near_bottom) => return Hit::BottomRight,
            _ if left => return Hit::Left,
            _ if right => return Hit::Right,
            _ if top => return Hit::Top,
            _ if bottom => return Hit::Bottom,
            _ => {}
        }
    }
    if y < HEIGHT * scale && x < w - 3.0 * BUTTON_W * scale { Hit::Caption } else { Hit::Client }
}

#[cfg(windows)]
mod native {
    use super::{Hit, hit_test};
    use iced::window::raw_window_handle::RawWindowHandle;
    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
    use windows_sys::Win32::Graphics::Gdi::ScreenToClient;
    use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
    use windows_sys::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
    use windows_sys::Win32::UI::WindowsAndMessaging::*;

    unsafe extern "system" fn subclass(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM, _: usize, _: usize) -> LRESULT {
        if msg == WM_NCHITTEST {
            // SAFETY: plain Win32 calls on our own live window, with out-params we own.
            unsafe {
                let mut p = POINT { x: (lp & 0xffff) as i16 as i32, y: ((lp >> 16) & 0xffff) as i16 as i32 };
                let mut r = RECT { left: 0, top: 0, right: 0, bottom: 0 };
                if ScreenToClient(hwnd, &mut p) != 0 && GetClientRect(hwnd, &mut r) != 0 {
                    let scale = GetDpiForWindow(hwnd).max(96) as f32 / 96.0;
                    let hit = hit_test(p.x as f32, p.y as f32, r.right as f32, r.bottom as f32, scale, IsZoomed(hwnd) != 0);
                    return match hit {
                        Hit::Client => HTCLIENT,
                        Hit::Caption => HTCAPTION,
                        Hit::Left => HTLEFT,
                        Hit::Right => HTRIGHT,
                        Hit::Top => HTTOP,
                        Hit::Bottom => HTBOTTOM,
                        Hit::TopLeft => HTTOPLEFT,
                        Hit::TopRight => HTTOPRIGHT,
                        Hit::BottomLeft => HTBOTTOMLEFT,
                        Hit::BottomRight => HTBOTTOMRIGHT,
                    } as LRESULT;
                }
            }
        }
        // SAFETY: forwarding the message we were given to the next handler in the chain.
        unsafe { DefSubclassProc(hwnd, msg, wp, lp) }
    }

    fn hwnd(w: &dyn iced::window::Window) -> Option<HWND> {
        match w.window_handle().ok()?.as_raw() {
            RawWindowHandle::Win32(h) => Some(h.hwnd.get()),
            _ => None,
        }
    }

    /// Runs on the window's own thread (iced's `window::run`), as subclassing requires.
    pub fn install(w: &dyn iced::window::Window) -> bool {
        // SAFETY: the handle is our live window; the subclass proc lives for the program.
        hwnd(w).is_some_and(|h| unsafe { SetWindowSubclass(h, Some(subclass), 1, 0) != 0 })
    }

    pub fn to_front(w: &dyn iced::window::Window) -> bool {
        // SAFETY: the handle is our live window.
        hwnd(w).is_some_and(|h| unsafe { SetForegroundWindow(h) != 0 })
    }
}

#[cfg(not(windows))]
mod native {
    pub fn install(_: &dyn iced::window::Window) -> bool {
        false
    }
    pub fn to_front(_: &dyn iced::window::Window) -> bool {
        false
    }
}

fn win(m: Msg) -> Message {
    Message::Window(m)
}

fn control<'a>(icon: &'a str, name: &'a str, msg: Msg, close: bool) -> Element<'a, Message> {
    let b = button(container(icons::ui(icon, 14.0, SOFT)).center_x(46).center_y(HEIGHT))
        .padding(0)
        .style(theme::window_button(close))
        .on_press(win(msg));
    hint(b, name, Position::Bottom)
}

pub fn view<'a>(maximized: bool) -> Element<'a, Message> {
    let title = row![icons::ui("kanban", 15.0, tok().accent), text("Kanban").size(ts(12.0)).font(SEMIBOLD).color(SOFT)]
        .spacing(8)
        .align_y(Alignment::Center);
    // Presses here never reach iced: Windows treats this area as the caption.
    let grip = container(title).padding([0, 12]).width(Fill).height(HEIGHT).align_y(Alignment::Center);
    let bar = row![
        grip,
        control("minus", "Minimize", Msg::Minimize, false),
        control(if maximized { "copy" } else { "square" }, if maximized { "Restore" } else { "Maximize" }, Msg::ToggleMaximize, false),
        control("x", "Close", Msg::Close, true),
    ];
    container(bar).width(Fill).height(HEIGHT).style(theme::main_area).into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::Message;
    use crate::app::tests::test_app;

    #[test]
    fn window_controls_issue_tasks() {
        let (_d, mut app) = test_app();
        for m in [Msg::Opened(window::Id::unique()), Msg::Minimize, Msg::ToggleMaximize, Msg::Close, Msg::Resized(iced::Size::new(640.0, 480.0))] {
            assert!(app.update(Message::Window(m)).units() > 0, "{m:?}");
        }
    }

    #[test]
    fn maximized_state_tracks_window() {
        let (_d, mut app) = test_app();
        assert!(!app.maximized);
        let _ = app.update(Message::Window(Msg::Maximized(true)));
        assert!(app.maximized);
        let _ = app.view();
        let _ = app.update(Message::Window(Msg::Maximized(false)));
        assert!(!app.maximized);
        let _ = app.view();
    }

    #[test]
    fn hit_test_regions() {
        let t = |x, y| hit_test(x, y, 1280.0, 800.0, 1.0, false);
        assert_eq!(t(100.0, 10.0), Hit::Caption);
        assert_eq!(t(1260.0, 10.0), Hit::Client, "window buttons stay clickable");
        assert_eq!(t(100.0, 100.0), Hit::Client);
        assert_eq!(t(1278.0, 400.0), Hit::Right);
        assert_eq!(t(1.0, 400.0), Hit::Left);
        assert_eq!(t(600.0, 798.0), Hit::Bottom);
        assert_eq!(t(100.0, 2.0), Hit::Top);
        assert_eq!(t(1.0, 1.0), Hit::TopLeft);
        assert_eq!(t(1278.0, 798.0), Hit::BottomRight);
        assert_eq!(t(1278.0, 1.0), Hit::TopRight);
        assert_eq!(t(1.0, 798.0), Hit::BottomLeft);
    }

    #[test]
    fn hit_test_maximized_has_no_edges() {
        let t = |x, y| hit_test(x, y, 1280.0, 800.0, 1.0, true);
        assert_eq!(t(1278.0, 400.0), Hit::Client);
        assert_eq!(t(100.0, 2.0), Hit::Caption);
        assert_eq!(t(1.0, 1.0), Hit::Caption);
    }

    #[test]
    fn hit_test_scales_with_dpi() {
        let t = |x, y| hit_test(x, y, 1920.0, 1200.0, 1.5, false);
        assert_eq!(t(100.0, 45.0), Hit::Caption);
        assert_eq!(t(100.0, 55.0), Hit::Client);
        assert_eq!(t(1920.0 - 3.0 * 46.0 * 1.5 - 5.0, 20.0), Hit::Caption);
        assert_eq!(t(1920.0 - 3.0 * 46.0 * 1.5 + 5.0, 20.0), Hit::Client);
        assert_eq!(t(1914.0, 600.0), Hit::Right);
    }
}
