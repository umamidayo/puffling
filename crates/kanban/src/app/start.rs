//! The screen without a board: floating cards, and one button that stretches into the templates.
use super::anim::Glide;
use super::{App, Editing, Message, board_view, top_bar};
use crate::theme::{MEDIUM, SEMIBOLD, SOFT, mix, on, resolve, tok, ts};
use crate::widgets::away::away;
use crate::widgets::floaters::floaters;
use crate::widgets::live::{glyph, live};
use iced::widget::{Space, column, container, mouse_area, row, stack, text};
use iced::{Alignment, Color, Element, Fill, Point, Task};
use kanban_core::presets::Template;
use std::time::Instant;

#[derive(Debug, Clone)]
pub enum Msg {
    /// The button was clicked.
    Open,
    Close,
    /// The pointer is on a template, or left it.
    Point(Template),
    Unpoint(Template),
    /// An arrow key: one to the left or right.
    Step(bool),
    /// Make the board the arrow keys stopped at.
    MakeLit,
    Make(Template),
    /// Picked under the name box in the boards list.
    Choose(Template),
}

#[derive(Debug, Default)]
pub struct Start {
    pub open: bool,
    pub lit: Option<Template>,
    glide: Glide,
}

impl Start {
    pub fn is_animating(&self, now: Instant) -> bool {
        self.glide.is_animating(now)
    }
}

/// A template's icon and color.
pub fn look(t: Template) -> (&'static str, &'static str) {
    match t {
        Template::Empty => ("plus", "slate"),
        Template::Simple => ("columns-3", "blue"),
        Template::Bugs => ("bug", "red"),
        Template::Week => ("calendar", "yellow"),
        Template::Ideas => ("lightbulb", "pink"),
    }
}

/// What a board made without a name is called.
pub fn first_name(t: Template) -> &'static str {
    match t {
        Template::Empty | Template::Simple => "New board",
        t => t.name(),
    }
}

fn msg(m: Msg) -> Message {
    Message::Start(m)
}

impl App {
    pub(super) fn start_msg(&mut self, m: Msg) -> Task<Message> {
        match m {
            Msg::Open => self.start.open = true,
            Msg::Close => (self.start.open, self.start.lit) = (false, None),
            Msg::Point(t) => self.start.lit = Some(t),
            Msg::Unpoint(t) => {
                if self.start.lit == Some(t) {
                    self.start.lit = None;
                }
            }
            Msg::Step(forward) => {
                let n = Template::ALL.len();
                let at = self.start.lit.and_then(|t| Template::ALL.iter().position(|x| *x == t));
                let to = match at {
                    Some(i) if forward => (i + 1) % n,
                    Some(i) => (i + n - 1) % n,
                    None => 1,
                };
                self.start.lit = Some(Template::ALL[to]);
            }
            Msg::MakeLit => {
                let t = self.start.lit.unwrap_or_default();
                return self.start_msg(Msg::Make(t));
            }
            Msg::Make(t) if self.in_cloud() => {
                self.start = Start::default();
                return self.new_shared(first_name(t), t);
            }
            Msg::Make(t) => {
                let Some(id) = self.make_board(first_name(t), t) else { return Task::none() };
                // Its name is ready to be typed over.
                self.edits += 1;
                self.editing = Editing::BoardName { board_id: id, value: first_name(t).into() };
                return Task::batch([iced::widget::operation::focus(board_view::EDIT_ID), iced::widget::operation::select_all(board_view::EDIT_ID)]);
            }
            Msg::Choose(t) => {
                if let Editing::NewBoard { template, .. } = &mut self.editing {
                    *template = t;
                }
                return iced::widget::operation::focus(board_view::EDIT_ID);
            }
        }
        self.start.glide.go(if self.start.open { 1.0 } else { 0.0 }, 210, Instant::now());
        Task::none()
    }

    /// Makes a board and opens it.
    pub(super) fn make_board(&mut self, name: &str, t: Template) -> Option<String> {
        match self.store.create_from(name, t) {
            Ok(id) => {
                self.start = Start::default();
                self.end_welcome();
                self.refresh_boards();
                self.select_board(id.clone());
                Some(id)
            }
            Err(e) => {
                self.error(e);
                None
            }
        }
    }
}

pub fn view(app: &App) -> Element<'_, Message> {
    let t = app.start.glide.at(Instant::now());
    let why = app.in_cloud().then(|| app.cant_bring()).flatten();
    let room = (app.main_width() - 32.0).max(200.0);
    let (w, h) = (ts(146.0), ts(46.0));
    let (w, h) = (w + (room.min(ts(570.0)) - w) * t, h + (ts(100.0) - h) * t);
    let inside: Element<'_, Message> = if t > 0.35 {
        let cell = (room.min(ts(570.0)) - ts(16.0)) / 5.0;
        row(Template::ALL.map(|x| template(x, app.start.lit == Some(x), cell))).into()
    } else {
        let plus = glyph("plus");
        let body = row![Space::new().width(ts(28.0)), text("New board").size(ts(14.0)).font(MEDIUM)].spacing(9).align_y(Alignment::Center);
        live(container(body).center(Fill), move |p, l| {
            p.fill(p.bounds, ts(16.0), mix(tok().accent, Color::WHITE, 0.14 * l.hover));
            let at = Point::new(p.bounds.x + ts(26.0), p.bounds.center_y());
            p.circle(at, ts(28.0), crate::theme::alpha(Color::WHITE, 0.2));
            p.icon(&plus, at, ts(16.0), on(tok().accent), 0.0);
        })
        .ink(|_| on(tok().accent))
        .on_press_maybe(why.is_none().then(|| msg(Msg::Open)))
        .into()
    };
    let button = container(inside).width(w).height(h).center(iced::Length::Shrink).width(w).height(h).clip(true).style(move |_| container::Style {
        background: Some(mix(tok().accent, tok().strip, (t * 1.6).min(1.0)).into()),
        border: iced::border::rounded(ts(16.0) + ts(8.0) * t),
        ..Default::default()
    });
    let button: Element<'_, Message> = if app.start.open { away(button, msg(Msg::Close)) } else { button.into() };
    // The button stretches in a place that keeps its size.
    let button = container(container(button).id("start")).center_x(Fill).center_y(ts(104.0));
    let words = column![text("No board open").size(ts(22.0)).font(SEMIBOLD), text(why.unwrap_or("Make a new one, or open a board from the list.")).size(ts(13.0)).color(SOFT)].spacing(4).align_x(Alignment::Center);
    let left = app.size.height - super::titlebar::HEIGHT - ts(104.0) - ts(60.0) - 40.0;
    let middle = column![floaters(app.start.lit, room.min(560.0), left), words, button].spacing(10).align_x(Alignment::Center);
    stack![container(middle).center(Fill), container(top_bar::tools(app)).align_right(Fill).padding([18, 18])].into()
}

pub fn template<'a>(t: Template, lit: bool, width: f32) -> Element<'a, Message> {
    let (icon, color) = look(t);
    let (g, color, d) = (glyph(icon), resolve(color), ts(42.0));
    let body = column![Space::new().height(d), text(t.name()).size(ts(12.0)).wrapping(text::Wrapping::None)].spacing(6).align_x(Alignment::Center);
    let body = live(container(body).width(width).center_x(width).padding([9, 0]), move |p, l| {
        let k = tok();
        p.fill(p.bounds, 17.0, crate::theme::alpha(k.text, 0.07 * l.on));
        let at = Point::new(p.bounds.center_x(), p.bounds.y + 9.0 + d / 2.0);
        p.circle(at, d, mix(mix(k.card, color, 0.34), color, l.on));
        p.icon(&g, at, d * 0.5, mix(Color::WHITE, on(color), l.on), 0.0);
    })
    .on(lit)
    .ms(120, 120)
    .on_press(msg(Msg::Make(t)));
    mouse_area(body).on_enter(msg(Msg::Point(t))).on_exit(msg(Msg::Unpoint(t))).into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::tests::{board, test_app};
    use iced::keyboard::{Key, Modifiers, key::Named};

    fn key(app: &mut App, k: Named) {
        let _ = app.update(Message::RawKey(Key::Named(k), Modifiers::empty()));
    }
    fn empty() -> (tempfile::TempDir, App) {
        let d = tempfile::tempdir().unwrap();
        let app = App::open(d.path().to_path_buf(), d.path().to_path_buf()).0;
        (d, app)
    }

    #[test]
    fn a_first_start_shows_no_board_and_makes_one_from_a_template() {
        let (_d, mut app) = empty();
        assert!(app.boards.is_empty() && app.ctx.is_none());
        let _ = app.view();
        let _ = app.update(msg(Msg::Open));
        let _ = app.update(msg(Msg::Point(Template::Bugs)));
        let _ = app.view();
        let _ = app.update(msg(Msg::Make(Template::Bugs)));
        let names: Vec<_> = board(&app).columns.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["New", "Fixing", "Fixed"]);
        assert!(matches!(&app.editing, Editing::BoardName { value, .. } if value == "Bug list"), "its name can be typed over");
        assert!(!app.start.open);
    }

    #[test]
    fn arrow_keys_choose_enter_makes_and_escape_closes() {
        let (_d, mut app) = empty();
        key(&mut app, Named::ArrowRight);
        assert!(app.start.lit.is_none(), "nothing to choose from yet");
        let _ = app.update(msg(Msg::Open));
        key(&mut app, Named::Escape);
        assert!(!app.start.open);
        key(&mut app, Named::Enter);
        assert!(app.start.open);
        key(&mut app, Named::ArrowLeft);
        key(&mut app, Named::ArrowLeft);
        assert_eq!(app.start.lit, Some(Template::Empty));
        key(&mut app, Named::ArrowLeft);
        assert_eq!(app.start.lit, Some(Template::Ideas));
        key(&mut app, Named::Enter);
        assert_eq!(app.boards.len(), 1);
    }

    #[test]
    fn its_icons_exist() {
        for name in Template::ALL.map(|t| look(t).0).into_iter().chain(["pin", "pin-off", "layout-grid", "layout-dashboard", "palette", "ellipsis"]) {
            assert!(crate::icons::builtin(name).is_some(), "{name}");
        }
    }

    #[test]
    fn preferences_open_without_a_board() {
        let (_d, mut app) = empty();
        assert!(app.modal_layer().is_none());
        let _ = app.update(Message::OpenPrefs);
        assert!(app.modal_layer().is_some());
    }

    #[test]
    fn a_new_board_is_named_in_the_list() {
        let (_d, mut app) = test_app();
        let _ = app.update(Message::AddBoard);
        assert_eq!(app.boards.len(), 1, "made when Enter is pressed");
        let _ = app.view();
        let _ = app.update(msg(Msg::Choose(Template::Week)));
        let _ = app.update(Message::EditChanged(" July ".into()));
        let _ = app.update(Message::CommitEdit);
        assert_eq!(app.boards[1].1, "July");
        assert_eq!(board(&app).columns.len(), 6);
        assert_eq!(app.editing, Editing::None);
        let _ = app.update(Message::AddBoard);
        let _ = app.update(Message::CommitEdit);
        assert_eq!(app.boards[2].1, "New board");
        let _ = app.update(Message::AddBoard);
        let _ = app.update(Message::EditChanged("x".into()));
        let _ = app.update(Message::LeaveEdit(app.edits));
        assert_eq!(app.boards.len(), 3, "clicking away makes nothing");
    }
}
