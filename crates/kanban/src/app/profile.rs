//! The two profiles, "This computer" and "Cloud": the switcher that heads the boards list, and joining a team.
use super::cloud::Place;
use super::menus::{self, MenuId};
use super::panels::{STRIP, Which, fold_button, grip};
use super::{App, Message, Modal, top_bar};
use crate::cloud::key::Kept;
use crate::cloud::line::{self, State};
use crate::theme::{self, SEMIBOLD, SOFT, mix, on, resolve, tok, ts};
use crate::widgets::controls::{Badge, Strip, action, well};
use crate::widgets::live::{glyph, live};
use crate::widgets::popup::At;
use iced::widget::{Space, column, container, mouse_area, row, stack, text, text_input};
use iced::{Alignment, Color, Element, Fill, Padding, Point, Task};
use kanban_core::cloud::{Account, Session, Stopped};

pub const LINK: &str = "join-link";
const NAME: &str = "join-name";

/// What's typed on the joining screen.
#[derive(Default)]
pub struct Join {
    pub link: String,
    pub name: String,
    /// The server was asked.
    pub busy: bool,
    /// Why it didn't work.
    pub why: Option<String>,
}

impl Join {
    fn ready(&self) -> bool {
        !self.busy && !self.name.trim().is_empty() && matches!(judge(&self.link), Some(Ok(_)))
    }
}

#[derive(Debug, Clone)]
pub enum Msg {
    /// Shows Cloud (`true`) or this computer.
    Show(bool),
    Link(String),
    Name(String),
    /// Enter in the first box.
    Next,
    Join,
    /// Asks for a link again, after a board was looked at.
    NewLink,
    Joined(Result<(), String>),
}

fn msg(m: Msg) -> Message {
    Message::Profile(m)
}

/// The server an invite link leads to, or what's wrong with it.
pub fn judge(link: &str) -> Option<Result<String, String>> {
    if link.trim().is_empty() {
        return None;
    }
    let host = |(address, _): (String, _)| address.split_once("://").map_or(address.clone(), |a| a.1.to_string());
    Some(Session::join(link, "", "").map(host).map_err(|e| format!("{e}.")))
}

pub fn cloud_color() -> Color {
    Color::from_rgb8(0x34, 0x70, 0xc4)
}

/// Icon, color and name of a profile.
fn look(cloud: bool) -> (&'static str, Color, &'static str) {
    if cloud { ("cloud", cloud_color(), "Cloud") } else { ("laptop", resolve("slate"), "This computer") }
}

/// Such as "You, Sam and Mika".
fn names(a: &Account) -> String {
    let mut all = vec!["You"];
    all.extend(a.team.people.iter().filter(|p| !p.gone && p.id != a.me).map(|p| p.name.as_str()));
    match all.split_last() {
        Some((last, rest)) if !rest.is_empty() => format!("{} and {last}", rest.join(", ")),
        _ => "Only you so far".into(),
    }
}

impl App {
    /// Cloud is showing, joined or not.
    pub fn in_cloud(&self) -> bool {
        self.prefs.cloud
    }

    /// The joining screen is in the board's place.
    pub fn asks_for_link(&self) -> bool {
        self.in_cloud() && (!self.shows_cloud() || self.cloud.is_none() || self.forgotten() && self.join.is_some())
    }

    /// The server doesn't know this computer any more.
    pub(super) fn forgotten(&self) -> bool {
        self.shows_cloud() && self.cloud.as_ref().is_some_and(|c| c.state == State::Stopped(Stopped::UnknownKey))
    }

    /// Its boxes are there as long as the screen is.
    pub(super) fn settle_join(&mut self) {
        if self.join.is_none() && (self.asks_for_link() || self.forgotten()) {
            if matches!(self.modal, Modal::Team(_)) {
                self.shut();
            }
            let name = self.account.as_ref().and_then(|a| a.team.people.iter().find(|p| p.id == a.me)).map(|p| p.name.clone());
            self.join = Some(Join { name: name.unwrap_or_default(), ..Join::default() });
        }
    }

    pub fn show_profile(&mut self, cloud: bool) -> Task<Message> {
        if cloud == self.in_cloud() {
            return Task::none();
        }
        let said = self.toasts.items.len();
        if !(self.finish_typing() & self.leave_edit() & self.leave_doc()) {
            if self.toasts.items.len() == said {
                self.error("Something isn't saved yet");
            }
            return Task::none();
        }
        if !cloud {
            self.show_local();
        } else if Place::of(&self.prefs_dir).is_some() {
            self.show_folder(crate::paths::cloud_dir(&self.prefs_dir));
        } else {
            self.prefs.cloud = true;
            self.modal = Modal::None;
            self.select_fallback();
        }
        self.save_prefs();
        self.anims.start_turn(if cloud { 1.0 } else { -1.0 }, std::time::Instant::now());
        self.settle_join();
        if self.asks_for_link() { iced::widget::operation::focus(LINK) } else { Task::none() }
    }

    pub(super) fn profile_msg(&mut self, m: Msg) -> Task<Message> {
        match (m, &mut self.join) {
            (Msg::Show(cloud), _) => return self.show_profile(cloud),
            (Msg::Link(l), Some(j)) if !j.busy => (j.link, j.why) = (l, None),
            (Msg::Name(n), Some(j)) if !j.busy => (j.name, j.why) = (n, None),
            (Msg::Next, Some(j)) if !j.ready() => return iced::widget::operation::focus(NAME),
            (Msg::Next | Msg::Join, Some(j)) if j.ready() => {
                (j.busy, j.why) = (true, None);
                let (link, name) = (j.link.clone(), j.name.clone());
                // Only one at a time uses the folder.
                self.cloud = None;
                let (folder, aside) = (crate::paths::cloud_dir(&self.prefs_dir), crate::paths::aside_dir(&self.prefs_dir));
                let computer = std::env::var("COMPUTERNAME").unwrap_or_else(|_| "Computer".into());
                let joined = async move {
                    let keys = Kept::of(&folder);
                    line::join(folder, aside, &link, &name, &computer, &keys).await
                };
                return Task::perform(joined, |r| msg(Msg::Joined(r)));
            }
            (Msg::NewLink, _) => {
                self.menu = None;
                self.settle_join();
                return iced::widget::operation::focus(LINK);
            }
            (Msg::Joined(r), _) => self.joined(r),
            _ => {}
        }
        Task::none()
    }

    fn joined(&mut self, r: Result<(), String>) {
        self.cloud = Place::of(&self.prefs_dir);
        self.read_account();
        match r {
            Ok(()) => {
                self.join = None;
                if self.in_cloud() && !self.shows_cloud() {
                    self.show_folder(crate::paths::cloud_dir(&self.prefs_dir));
                }
                self.toasts.push("You're in. Your team's boards are on their way".into(), None, false, std::time::Instant::now());
            }
            Err(why) => {
                if let Some(j) = &mut self.join {
                    (j.busy, j.why) = (false, Some(why.clone()));
                }
                if !self.in_cloud() {
                    self.error(why);
                }
            }
        }
    }

    pub(super) fn profile_strips(&self) -> Vec<Strip<Message>> {
        let strip = |cloud: bool, note: String| {
            let (icon, color, name) = look(cloud);
            Strip::new(name, Badge::new(icon, color), menus::pick(msg(Msg::Show(cloud)))).note(note).on(cloud == self.in_cloud())
        };
        vec![strip(false, "Only you".into()), strip(true, self.account.as_ref().map_or_else(|| "Join your team".into(), names))]
    }
}

/// What heads the boards list: which boards these are. A click opens the choice, dragging moves the panel.
pub fn head(app: &App, strip: bool) -> Element<'_, Message> {
    let (icon, color, name) = look(app.in_cloud());
    let (g, sort, across) = (glyph(icon), glyph("chevrons-up-down"), 34.0);
    let words = (!strip).then(|| container(text(name).size(ts(14.0)).font(SEMIBOLD).wrapping(text::Wrapping::None)).width(Fill).clip(true).padding(Padding::ZERO.right(ts(18.0))));
    let open = app.menu_open(&MenuId::Profile);
    let face = live(row![Space::new().width(STRIP).height(ts(42.0))].push(words).align_y(Alignment::Center), move |p, l| {
        let lit = l.hover.max(l.on);
        let b = p.bounds.shrink([0.0, 5.0]);
        p.fill(b, 14.0, theme::alpha(tok().text, if strip { 0.0 } else { 0.05 * lit }));
        let at = Point::new(p.bounds.x + STRIP / 2.0, p.bounds.center_y());
        p.circle(at, across * (1.0 + 0.06 * lit), color);
        p.icon(&g, at, across * 0.52, on(color), 0.0);
        if !strip {
            p.icon(&sort, Point::new(b.x + b.width - ts(11.0), at.y), ts(13.0), mix(SOFT, tok().text, lit), 0.0);
        }
    })
    .hoverable()
    .on(open);
    if strip {
        // Only one of the strip and the panel over it has the menu.
        let face: Element<'_, Message> = if app.peeking(Which::Boards) { face.into() } else { app.with_menu(MenuId::Profile, At::Below, face) };
        return mouse_area(face).on_press(Message::Menu(menus::Msg::Toggle(MenuId::Profile))).interaction(iced::mouse::Interaction::Pointer).into();
    }
    let face = grip(Which::Boards, container(app.with_menu(MenuId::Profile, At::Below, face)).id("profile").width(Fill));
    row![face].push(fold_button(app, Which::Boards)).align_y(Alignment::Center).padding(Padding::ZERO.right(8)).into()
}

/// Joining, in the board's place.
pub fn view(app: &App) -> Element<'_, Message> {
    let Some(j) = &app.join else { return Space::new().width(Fill).height(Fill).into() };
    let cloud = glyph("cloud");
    let badge = live(Space::new().width(ts(64.0)).height(ts(64.0)), move |p, _| {
        let color = cloud_color();
        p.circle(p.bounds.center(), p.bounds.width, color);
        p.icon(&cloud, p.bounds.center(), p.bounds.width * 0.52, on(color), 0.0);
    });
    let judged = judge(&j.link);
    let (said, color) = match (&j.why, &judged) {
        (Some(why), _) => (why.clone(), "red"),
        (None, Some(Err(why))) => (why.clone(), "red"),
        (None, Some(Ok(host))) => (format!("Your team's server: {host}"), "green"),
        (None, None) => (String::new(), "slate"),
    };
    let field = |hint: &'static str, value: &str, id: &'static str| text_input(hint, value).id(id).size(ts(14.0)).padding([11, 14]).style(theme::text_input_style);
    let link = field("Paste your invite link", &j.link, LINK).on_input(|l| msg(Msg::Link(l))).on_submit(msg(Msg::Next));
    let name = field("Your name", &j.name, NAME).on_input(|n| msg(Msg::Name(n))).on_submit(msg(Msg::Join));
    let soft = |t: &'static str, size: f32| text(t).size(ts(size)).color(SOFT).center();
    let body = column![
        badge,
        text("Work with your team").size(ts(24.0)).font(SEMIBOLD),
        soft("Ask your team's owner for an invite link.\nYour own boards stay on this computer.", 14.0).line_height(1.5),
        column![well(link, matches!(judged, Some(Err(_)))), text(said).size(ts(12.0)).color(resolve(color)).width(Fill)].spacing(6),
        well(name, false),
        action("log-in", if j.busy { "Joining…" } else { "Join" }).main().on_press_maybe(j.ready().then(|| msg(Msg::Join))),
        soft("Whoever runs your team's server can read the boards in it.", 12.0),
    ]
    .spacing(14)
    .max_width(ts(400.0))
    .align_x(Alignment::Center);
    let body = iced::widget::scrollable(container(body).center_x(Fill).padding([50, 24]));
    stack![container(crate::widgets::scroll::scroll(body)).center_y(Fill), container(top_bar::tools(app)).align_right(Fill).padding([18, 18])].into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::panels;
    use crate::app::tests::{add_card, test_app};
    use std::collections::BTreeMap;
    use std::path::{Path, PathBuf};

    fn send(app: &mut App, m: Msg) {
        let _ = app.update(msg(m));
    }

    /// Every file but the preferences.
    fn files(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
        let mut all = BTreeMap::new();
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            if e.path().is_dir() {
                all.extend(files(&e.path()));
            } else if !e.file_name().to_string_lossy().starts_with("prefs.json") {
                all.insert(e.path(), std::fs::read(e.path()).unwrap());
            }
        }
        all
    }

    #[test]
    fn a_link_is_judged_while_typing() {
        let host = |l: &str| judge(l).unwrap();
        assert_eq!(judge("  "), None);
        assert_eq!(host("https://boards.example.com/join/abc").as_deref(), Ok("boards.example.com"));
        assert_eq!(host("boards.example.com/join/abc").as_deref(), Ok("boards.example.com"));
        assert_eq!(host("https://example.com/x").unwrap_err(), "That isn't an invite link. It has “/join/” in it.");
        assert!(host("http://boards.example.com/join/abc").unwrap_err().contains("isn't encrypted"));
    }

    #[test]
    fn cloud_without_a_team_asks_for_a_link() {
        let (d, mut app) = test_app();
        add_card(&mut app, 0, "mine");
        let before = files(d.path());
        let _ = app.show_profile(true);
        assert!(app.in_cloud() && app.asks_for_link() && app.join.is_some());
        assert!(app.boards.is_empty() && app.ctx.is_none());
        // Keys and changes on the disk don't reach what's behind it.
        use iced::keyboard::{Key, Modifiers, key::Named};
        for k in [Named::Enter, Named::ArrowRight, Named::Enter, Named::Delete] {
            let _ = app.update(Message::RawKey(Key::Named(k), Modifiers::empty()));
        }
        let _ = app.update(Message::Disk(vec![crate::app::watch::DiskEvent::All]));
        assert!(app.boards.is_empty() && app.ctx.is_none());
        let _ = app.view();
        assert!(!crate::paths::cloud_dir(d.path()).exists());
        assert!(files(d.path()) == before);
        send(&mut app, Msg::Show(false));
        assert_eq!((app.boards.len(), app.in_cloud()), (1, false));
        assert!(files(d.path()) == before);
    }

    #[test]
    fn what_was_typed_stays_when_joining_fails() {
        let (_d, mut app) = test_app();
        let _ = app.show_profile(true);
        send(&mut app, Msg::Link("boards.example.com/join/abc".into()));
        send(&mut app, Msg::Join);
        assert!(!app.join.as_ref().unwrap().busy, "a name is missing");
        send(&mut app, Msg::Name("Robin".into()));
        send(&mut app, Msg::Join);
        assert!(app.join.as_ref().unwrap().busy);
        send(&mut app, Msg::Link("x".into()));
        send(&mut app, Msg::Joined(Err("Couldn't reach it".into())));
        let j = app.join.as_ref().unwrap();
        assert_eq!((j.link.as_str(), j.name.as_str(), j.busy, j.why.as_deref()), ("boards.example.com/join/abc", "Robin", false, Some("Couldn't reach it")));
    }

    #[test]
    fn the_choice_says_who_sees_the_boards() {
        let (_d, mut app) = test_app();
        let notes = |app: &App| app.profile_strips().into_iter().map(|s| (s.label, s.note, s.on)).collect::<Vec<_>>();
        assert_eq!(notes(&app), [("This computer".into(), "Only you".into(), true), ("Cloud".into(), "Join your team".into(), false)]);
        let click = |app: &mut App| {
            for m in [panels::Msg::GrabHeader(Which::Boards), panels::Msg::Release] {
                let _ = app.update(Message::Panel(m));
            }
        };
        click(&mut app);
        assert!(app.menu_open(&MenuId::Profile));
        app.menu = None;
        let _ = app.update(Message::Panel(panels::Msg::GrabHeader(Which::Boards)));
        for x in [100.0, 700.0] {
            let _ = app.update(Message::Panel(panels::Msg::Move(Point::new(x, 60.0))));
        }
        let _ = app.update(Message::Panel(panels::Msg::Release));
        assert!(!app.menu_open(&MenuId::Profile) && app.prefs.boards_panel.right, "dragged, not clicked");
        for icon in ["laptop", "cloud", "chevrons-up-down", "log-in"] {
            assert!(crate::icons::builtin(icon).is_some(), "{icon}");
        }
    }
}
