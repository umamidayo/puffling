//! The icon beside the clock, and its menu: a small window of our own, because Windows' menus can't be styled.
//! The window waits hidden, so it is there at once when it is asked for. Hidden, not off the screen: iced draws every
//! visible window after each message, and while the mouse moves fast only the first of two gets its turn.
use super::{App, Message, alerts, titlebar};
use crate::theme::{self, SEMIBOLD, resolve, tok, ts};
use crate::widgets::controls::{Badge, Strip, strip, strip_height};
use crate::widgets::puffling::puffling;
use iced::keyboard::{Key, key::Named};
use iced::widget::{column, container, row, text};
use iced::{Alignment, Element, Fill, Size, Subscription, Task, window};
pub use native::{quit_running, wake};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Msg {
    /// The icon was clicked, or the app was started again.
    Open,
    Quit,
    /// The icon was right-clicked, with the pointer here (in pixels).
    Menu(i32, i32),
    CloseMenu,
    /// Hides the menu's window, now that it has drawn itself without its strips.
    Hide,
}

#[derive(Debug, Default)]
pub struct State {
    /// The menu's window, while the icon is there.
    pub menu: Option<window::Id>,
    pub open: bool,
    /// The strip the arrow keys are on.
    lit: Option<usize>,
    /// The app's own window is hidden.
    pub hidden: bool,
}

const CHOICES: [(&str, &str, Msg); 2] = [("app-window", "Open Puffling", Msg::Open), ("power", "Quit", Msg::Quit)];
const PAD: f32 = 10.0;
const GAP: f32 = 6.0;

fn head() -> f32 {
    ts(44.0)
}

fn size() -> Size {
    Size::new(ts(190.0) + 2.0 * PAD, head() + CHOICES.len() as f32 * (strip_height() + GAP) + 2.0 * PAD)
}

impl App {
    /// Makes or closes the menu's window, as the preference says.
    pub(super) fn settle_tray(&mut self) -> Task<Message> {
        match (self.prefs.tray, self.tray.menu) {
            (true, None) => {
                let (id, open) = window::open(window::Settings {
                    size: size(),
                    resizable: false,
                    decorations: false,
                    visible: false,
                    exit_on_close_request: false,
                    level: window::Level::AlwaysOnTop,
                    ..Default::default()
                });
                self.tray.menu = Some(id);
                open.discard()
            }
            (false, Some(id)) => {
                (self.tray.menu, self.tray.open) = (None, false);
                window::close(id)
            }
            _ => Task::none(),
        }
    }

    pub(super) fn tray_msg(&mut self, m: Msg) -> Task<Message> {
        if m == Msg::Hide {
            return match self.tray.menu {
                Some(id) if !self.tray.open => window::run(id, |w| native::hide(w)).discard(),
                _ => Task::none(),
            };
        }
        let was_open = std::mem::replace(&mut self.tray.open, matches!(m, Msg::Menu(..)));
        self.tray.lit = None;
        let away = match self.tray.menu {
            Some(id) if was_open && !self.tray.open => put_away(id),
            _ => Task::none(),
        };
        let then = match m {
            Msg::Menu(x, y) => {
                let size = size();
                self.tray.menu.map_or_else(Task::none, |id| window::run(id, move |w| native::place(w, (x, y), size)).discard())
            }
            Msg::CloseMenu | Msg::Hide => Task::none(),
            Msg::Open => self.show(),
            Msg::Quit if self.can_leave() => {
                native::remove();
                iced::exit()
            }
            Msg::Quit => {
                self.error("Something isn't saved yet. Quit again to quit without it.");
                self.show()
            }
        };
        Task::batch([away, then])
    }

    /// What happens to the menu's window; the app's own window never hears of it.
    pub(super) fn tray_event(&mut self, m: Message) -> Task<Message> {
        let n = CHOICES.len();
        match m {
            Message::Window(titlebar::Msg::Close) | Message::Alerts(alerts::Msg::Focus(false)) if self.tray.open => return self.tray_msg(Msg::CloseMenu),
            Message::RawKey(Key::Named(key), _) if self.tray.open => match (key, self.tray.lit) {
                (Named::Escape, _) => return self.tray_msg(Msg::CloseMenu),
                (Named::Enter, Some(i)) => return self.tray_msg(CHOICES[i].2),
                (Named::ArrowDown, i) => self.tray.lit = Some(i.map_or(0, |i| (i + 1) % n)),
                (Named::ArrowUp, i) => self.tray.lit = Some(i.map_or(n - 1, |i| (i + n - 1) % n)),
                _ => {}
            },
            _ => {}
        }
        Task::none()
    }

    /// Shows the window again, in front.
    pub(super) fn show(&mut self) -> Task<Message> {
        self.tray.hidden = false;
        titlebar::bring_to_front()
    }

    /// Hides the window; the icon stays.
    pub(super) fn hide(&mut self) -> Task<Message> {
        self.tray.hidden = true;
        self.alerts.focused = false;
        (self.docs.audio, self.docs.video) = (None, None);
        titlebar::hide()
    }
}

/// Takes the menu's window off the screen and hides it once it is drawn, so that it opens without a flash.
pub fn put_away(id: window::Id) -> Task<Message> {
    let drawn = async { tokio::time::sleep(std::time::Duration::from_millis(100)).await };
    window::run(id, |w| native::put_away(w)).discard().chain(Task::perform(drawn, |()| Message::Tray(Msg::Hide)))
}

/// The menu. Its strips are made afresh each time it opens, so they come in like those of other menus.
pub fn view(app: &App) -> Element<'_, Message> {
    let open = app.tray.open;
    let title = row![puffling(ts(38.0), false, open, false), text("Puffling").size(ts(14.0)).font(SEMIBOLD).color(tok().text)].spacing(6).align_y(Alignment::Center).height(head());
    let mut col = column![title].spacing(GAP);
    if open {
        for (i, (icon, word, m)) in CHOICES.into_iter().enumerate() {
            let color = if m == Msg::Quit { resolve("red") } else { tok().accent };
            col = col.push(strip(Strip::new(word, Badge::new(icon, color), Some(Message::Tray(m))), app.tray.lit == Some(i), i));
        }
    }
    container(col).padding(PAD).width(Fill).height(Fill).style(theme::fill(tok().dialog, 0.0)).into()
}

/// The icon is there while this runs.
pub fn subscription() -> Subscription<Msg> {
    Subscription::run(native::icon)
}

/// Where the menu's top left corner goes: up and left of the pointer, inside `work` (left, top, right, bottom).
fn corner(at: (i32, i32), size: (i32, i32), work: (i32, i32, i32, i32), gap: i32) -> (i32, i32) {
    let put = |at: i32, len: i32, from: i32, to: i32| (at - len).min(to - len - gap).max(from + gap);
    (put(at.0, size.0, work.0, work.2), put(at.1, size.1, work.1, work.3))
}

mod native {
    use super::{Msg, corner, titlebar::handle};
    use iced::Size;
    use iced::futures::channel::mpsc::{UnboundedSender, unbounded};
    use iced::futures::{Stream, StreamExt};
    use iced::window::Window;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicIsize, AtomicU32, Ordering::SeqCst};
    use windows_sys::Win32::Foundation::{CloseHandle, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
    use windows_sys::Win32::Graphics::Gdi::{CreateRoundRectRgn, GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint, SetWindowRgn};
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject};
    use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
    use windows_sys::Win32::UI::Shell::{NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW, Shell_NotifyIconW};
    use windows_sys::Win32::UI::WindowsAndMessaging::*;

    const CLASS: &str = "PufflingTray";
    const CLICKED: u32 = WM_APP + 1;
    const OPEN: u32 = WM_APP + 2;
    const QUIT: u32 = WM_APP + 3;

    static EVENTS: Mutex<Option<UnboundedSender<Msg>>> = Mutex::new(None);
    /// The invisible window that owns the icon.
    static OWNER: AtomicIsize = AtomicIsize::new(0);
    /// What Windows sends when the taskbar starts again and has forgotten the icon.
    static TASKBAR: AtomicU32 = AtomicU32::new(0);

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain([0]).collect()
    }

    /// Copies with other preferences (test runs) don't see each other.
    fn whose() -> Vec<u16> {
        wide(&crate::paths::prefs_dir().to_string_lossy())
    }

    fn data(owner: HWND) -> NOTIFYICONDATAW {
        // SAFETY: zeroes are valid for this plain struct.
        let mut d: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
        d.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
        (d.hWnd, d.uID) = (owner, 1);
        d
    }

    fn add(owner: HWND) {
        let mut d = data(owner);
        (d.uFlags, d.uCallbackMessage) = (NIF_ICON | NIF_MESSAGE | NIF_TIP, CLICKED);
        for (to, c) in d.szTip.iter_mut().zip("Puffling".encode_utf16()) {
            *to = c;
        }
        // SAFETY: plain Win32 calls; a name below 65536 is a resource's number, and shared icons need no freeing.
        unsafe {
            let side = GetSystemMetrics(SM_CXSMICON);
            d.hIcon = LoadImageW(GetModuleHandleW(std::ptr::null()), std::ptr::without_provenance(1), IMAGE_ICON, side, side, LR_SHARED);
            Shell_NotifyIconW(NIM_ADD, &d);
        }
    }

    /// Takes the icon away now: Windows would leave it there until the pointer passes over it.
    pub fn remove() {
        let owner = OWNER.swap(0, SeqCst);
        if owner != 0 {
            // SAFETY: plain Win32 calls; a window that is already gone only makes them fail.
            unsafe {
                Shell_NotifyIconW(NIM_DELETE, &data(owner));
                PostMessageW(owner, WM_CLOSE, 0, 0);
            }
        }
    }

    unsafe extern "system" fn owner_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        let say = |m| {
            if let Some(tx) = &*EVENTS.lock().unwrap() {
                let _ = tx.unbounded_send(m);
            }
        };
        match msg {
            CLICKED if lp as u32 == WM_LBUTTONUP => say(Msg::Open),
            CLICKED if lp as u32 == WM_RBUTTONUP => {
                let mut p = POINT { x: 0, y: 0 };
                // SAFETY: an out-param we own.
                unsafe { GetCursorPos(&mut p) };
                say(Msg::Menu(p.x, p.y));
            }
            CLICKED => {}
            OPEN => say(Msg::Open),
            QUIT => say(Msg::Quit),
            // SAFETY: ends this thread's own message loop.
            WM_DESTROY => unsafe { PostQuitMessage(0) },
            _ if msg != 0 && msg == TASKBAR.load(SeqCst) => add(hwnd),
            // SAFETY: passing on the message we were given.
            _ => return unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
        }
        0
    }

    /// Removes the icon when the subscription ends.
    struct Icon;
    impl Drop for Icon {
        fn drop(&mut self) {
            remove();
        }
    }

    pub fn icon() -> impl Stream<Item = Msg> {
        let (tx, rx) = unbounded();
        *EVENTS.lock().unwrap() = Some(tx);
        let (ready, made) = std::sync::mpsc::channel();
        // A window gets its messages on the thread that made it.
        std::thread::spawn(move || {
            let (class, name) = (wide(CLASS), whose());
            // SAFETY: plain Win32 calls; every string outlives its call. Registering the class twice only fails.
            unsafe {
                let module = GetModuleHandleW(std::ptr::null());
                let mut c: WNDCLASSW = std::mem::zeroed();
                c.lpfnWndProc = Some(owner_proc);
                (c.hInstance, c.lpszClassName) = (module, class.as_ptr());
                RegisterClassW(&c);
                TASKBAR.store(RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()), SeqCst);
                let owner = CreateWindowExW(0, class.as_ptr(), name.as_ptr(), 0, 0, 0, 0, 0, 0, 0, module, std::ptr::null());
                OWNER.store(owner, SeqCst);
                if owner != 0 {
                    add(owner);
                }
                let _ = ready.send(());
                let mut m: MSG = std::mem::zeroed();
                while owner != 0 && GetMessageW(&mut m, 0, 0, 0) > 0 {
                    DispatchMessageW(&m);
                }
            }
        });
        let _ = made.recv();
        let icon = Icon;
        rx.map(move |m| (&icon, m).1)
    }

    fn running() -> Option<HWND> {
        // SAFETY: both strings outlive the call.
        let owner = unsafe { FindWindowW(wide(CLASS).as_ptr(), whose().as_ptr()) };
        (owner != 0).then_some(owner)
    }

    /// Whether the app is in the tray already. `show`: opens its window.
    pub fn wake(show: bool) -> bool {
        let Some(owner) = running() else { return false };
        if show {
            let mut process = 0;
            // SAFETY: plain Win32 calls with an out-param we own.
            unsafe {
                GetWindowThreadProcessId(owner, &mut process);
                AllowSetForegroundWindow(process);
                PostMessageW(owner, OPEN, 0, 0);
            }
        }
        true
    }

    /// Asks the app in the tray to save and quit, and gives it a few seconds.
    pub fn quit_running() {
        let Some(owner) = running() else { return };
        let mut process = 0;
        // SAFETY: plain Win32 calls; the handle is closed after its last use.
        unsafe {
            GetWindowThreadProcessId(owner, &mut process);
            let handle = OpenProcess(PROCESS_SYNCHRONIZE, 0, process);
            PostMessageW(owner, QUIT, 0, 0);
            if handle != 0 {
                WaitForSingleObject(handle, 4000);
                CloseHandle(handle);
            }
        }
    }

    /// Off every screen but still drawn; out of Alt+Tab and the taskbar too.
    pub fn put_away(w: &dyn Window) {
        let Some(h) = handle(w) else { return };
        // SAFETY: plain Win32 calls on our own live window.
        unsafe {
            SetWindowLongW(h, GWL_EXSTYLE, (GetWindowLongW(h, GWL_EXSTYLE) as u32 & !WS_EX_APPWINDOW | WS_EX_TOOLWINDOW) as i32);
            SetWindowPos(h, 0, -20_000, -20_000, 0, 0, SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOZORDER | SWP_SHOWWINDOW);
        }
    }

    pub fn hide(w: &dyn Window) {
        if let Some(h) = handle(w) {
            // SAFETY: plain Win32 call on our own live window.
            unsafe { ShowWindow(h, SW_HIDE) };
        }
    }

    /// Opens the menu beside the pointer.
    pub fn place(w: &dyn Window, at: (i32, i32), size: Size) {
        let Some(h) = handle(w) else { return };
        // SAFETY: plain Win32 calls on our own live window, with out-params we own. The window owns the region.
        unsafe {
            let mut info: MONITORINFO = std::mem::zeroed();
            info.cbSize = size_of::<MONITORINFO>() as u32;
            GetMonitorInfoW(MonitorFromPoint(POINT { x: at.0, y: at.1 }, MONITOR_DEFAULTTONEAREST), &mut info);
            let RECT { left, top, right, bottom } = info.rcWork;
            // On that screen first: its scale may be another one.
            SetWindowPos(h, 0, right - 1, bottom - 1, 0, 0, SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOZORDER);
            let scale = GetDpiForWindow(h).max(96) as f32 / 96.0;
            let px = |v: f32| (v * scale).round() as i32;
            let (wide, high) = (px(size.width), px(size.height));
            let (x, y) = corner(at, (wide, high), (left, top, right, bottom), px(8.0));
            // shortcut: these round corners have hard edges, use a see-through window once iced can make one on every computer.
            SetWindowRgn(h, CreateRoundRectRgn(0, 0, wide + 1, high + 1, px(40.0), px(40.0)), 1);
            SetWindowPos(h, HWND_TOPMOST, x, y, wide, high, SWP_SHOWWINDOW);
            SetForegroundWindow(h);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::Editing;
    use crate::app::tests::{board, test_app};
    use iced::keyboard::Modifiers;

    fn tray_app() -> (tempfile::TempDir, App) {
        let (d, mut app) = test_app();
        app.prefs.tray = true;
        let _ = app.settle_tray();
        (d, app)
    }
    fn at_menu(app: &mut App, m: Message) {
        let id = app.tray.menu.unwrap();
        let _ = app.update(Message::At(id, Box::new(m)));
    }

    #[test]
    fn closing_hides_only_with_the_icon() {
        let close = || Message::Window(titlebar::Msg::Close);
        let (_d, mut app) = test_app();
        let _ = app.update(close());
        assert!(!app.tray.hidden, "without it, the app ends");
        let (_d, mut app) = tray_app();
        let col = board(&app).columns[0].id.clone();
        let _ = app.update(Message::StartEdit(Editing::NewCard { column_id: col, value: "typed".into(), lane: None }));
        let _ = app.update(close());
        assert!(app.tray.hidden && !app.alerts.focused, "so notifications come");
        assert_eq!(board(&app).columns[0].cards[0].title, "typed", "and it is saved");
        let _ = app.update(Message::Tray(Msg::Open));
        assert!(!app.tray.hidden);
    }

    #[test]
    fn the_menu_opens_closes_and_takes_keys() {
        let (_d, mut app) = tray_app();
        let key = |k| Message::RawKey(Key::Named(k), Modifiers::empty());
        let _ = app.update(Message::Tray(Msg::Menu(1900, 1060)));
        assert!(app.tray.open);
        let _ = view(&app);
        at_menu(&mut app, key(Named::ArrowDown));
        assert_eq!(app.tray.lit, Some(0));
        let _ = app.hide();
        at_menu(&mut app, key(Named::Enter));
        assert!(!app.tray.open && !app.tray.hidden, "opened the window");
        let _ = app.update(Message::Tray(Msg::Menu(0, 0)));
        let _ = app.update(Message::Tray(Msg::Hide));
        assert!(app.tray.open, "a late hide leaves it open");
        at_menu(&mut app, Message::Alerts(alerts::Msg::Focus(false)));
        assert!(!app.tray.open, "a click elsewhere closes it");
    }

    #[test]
    fn the_menus_window_leaves_the_app_alone() {
        let (_d, mut app) = tray_app();
        let (size, new) = (app.size, Size::new(700.0, 500.0));
        at_menu(&mut app, Message::Window(titlebar::Msg::Resized(new)));
        at_menu(&mut app, Message::Alerts(alerts::Msg::Focus(false)));
        assert!(app.size == size && app.alerts.focused);
        let _ = app.update(Message::At(window::Id::unique(), Box::new(Message::Window(titlebar::Msg::Resized(new)))));
        assert_eq!(app.size, new);
    }

    #[test]
    fn it_stays_on_the_screen() {
        let work = (0, 0, 1920, 1040);
        assert_eq!(corner((1800, 1070), (200, 150), work, 8), (1600, 882), "above a taskbar at the bottom");
        assert_eq!(corner((1919, 10), (200, 150), work, 8), (1712, 8));
        assert_eq!(corner((-1900, 500), (200, 150), (-1920, 0, 0, 1080), 8), (-1912, 350), "a screen on the left");
    }

    #[test]
    fn its_icons_exist() {
        for name in CHOICES.map(|c| c.0).into_iter().chain(["moon-star", "rocket"]) {
            assert!(crate::icons::builtin(name).is_some(), "{name}");
        }
    }
}
