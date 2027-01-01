//! The board's top line: its icon and name, the view switcher, and one three-dot button whose tools slide out.
use super::menus::{self, MenuId};
use super::{App, BoardTab, Message, PickTarget, keys};
use crate::icons;
use crate::theme::{self, SEMIBOLD, resolve, tok, ts};
use crate::widgets::controls::{Place, hint, marked, switcher, tool, well};
use crate::widgets::cut::cut;
use crate::widgets::live::live;
use crate::widgets::popup::At;
use iced::widget::{Space, button, container, mouse_area, row, stack, text, text_input, tooltip::Position};
use iced::{Alignment, Element, Fill, Padding, Task};
use kanban_core::model::Board;
use std::time::Duration;

/// The tools stay out this long after the pointer leaves them.
const LINGER: Duration = Duration::from_millis(350);

#[derive(Debug, Default)]
pub struct Bar {
    pointed: bool,
    /// Clicked open: stays out until clicked again.
    pub pinned: bool,
    /// Counts visits, so an old timer can't fold a bar that was pointed at again.
    visit: u32,
}

#[derive(Debug, Clone)]
pub enum Msg {
    Enter,
    Leave,
    Fold(u32),
    Pin,
}

impl App {
    pub(super) fn bar_msg(&mut self, m: Msg) -> Task<Message> {
        match m {
            Msg::Enter => {
                self.bar.pointed = true;
                self.bar.visit += 1;
            }
            Msg::Leave => {
                let visit = self.bar.visit;
                return Task::perform(async { tokio::time::sleep(LINGER).await }, move |_| Message::Bar(Msg::Fold(visit)));
            }
            Msg::Fold(visit) if visit == self.bar.visit => self.bar.pointed = false,
            Msg::Fold(_) => {}
            Msg::Pin => {
                self.bar.pinned = !self.bar.pinned;
                // Unpinning folds at once, although the pointer is still there.
                self.bar.pointed = self.bar.pinned;
                self.menu = None;
            }
        }
        Task::none()
    }

    fn searching(&self) -> bool {
        self.search_focused || self.filter.text.is_some()
    }

    /// The tools are out.
    pub fn bar_open(&self) -> bool {
        self.bar.pointed || self.bar.pinned || self.searching() || [MenuId::View, MenuId::Filter, MenuId::Messages, MenuId::Settings].iter().any(|m| self.menu_open(m))
    }
}

/// The number on the three dots: messages come before filters. With the tools out, each has its own.
pub fn mark(app: &App) -> (usize, iced::Color) {
    match app.said().len() {
        _ if app.bar_open() => (0, tok().accent),
        0 => (super::filter_bar::active_count(&app.filter), tok().accent),
        n => (n, super::messages::amber()),
    }
}

/// The three-dot button with its tools (board tools only on the Board tab).
pub fn tools(app: &App) -> Element<'_, Message> {
    let open = app.bar_open();
    let count = super::filter_bar::active_count(&app.filter);
    let on_board = app.tab == BoardTab::Board && app.ctx.is_some();
    let toggle = |id| Message::Menu(menus::Msg::Toggle(id));
    let mut r = row![].spacing(5).align_y(Alignment::Center);
    if on_board {
        let view = tool("columns-3", "View", 0, resolve("violet"), app.menu_open(&MenuId::View), toggle(MenuId::View));
        r = r.push(container(app.with_menu(MenuId::View, At::BelowEnd, view)).id("tool-view"));
        let filter = tool("funnel", "Filter", count, resolve("yellow"), app.menu_open(&MenuId::Filter) || count > 0, toggle(MenuId::Filter));
        r = r.push(container(app.with_menu(MenuId::Filter, At::BelowEnd, filter)).id("tool-filter"));
    }
    if app.ctx.is_some() {
        let search: Element<'_, Message> = if app.searching() {
            let input = text_input("Search cards", app.filter.text.as_deref().unwrap_or(""))
                .id(super::board_view::SEARCH_ID)
                .on_input(Message::SearchChanged)
                .size(ts(13.0))
                .padding([9, 12])
                .width(ts(if app.main_width() < 560.0 { 130.0 } else { 220.0 }))
                .style(theme::text_input_style);
            well(input, false)
        } else {
            tool("search", "Search  Ctrl+F", 0, resolve("green"), false, Message::Key(keys::Action::Search))
        };
        r = r.push(container(search).id("tool-search"));
        r = r.push(container(tool("activity", "Activity", 0, resolve("pink"), app.activity_open, Message::Activity(super::activity_panel::Msg::Toggle))).id("tool-activity"));
    }
    if app.shows_cloud() {
        let (n, amber) = (app.said().len(), super::messages::amber());
        let bell = marked("bell", "Messages", (n, amber), amber, n > 0 || app.menu_open(&MenuId::Messages), toggle(MenuId::Messages));
        r = r.push(container(app.with_menu(MenuId::Messages, At::BelowEnd, bell)).id("tool-messages"));
    }
    let settings = tool("settings", "Settings", 0, resolve("blue"), app.menu_open(&MenuId::Settings), toggle(MenuId::Settings));
    r = r.push(container(app.with_menu(MenuId::Settings, At::BelowEnd, settings)).id("tool-settings"));
    // The tools float over the board's name when there's little room, so they bring their own background.
    let d = ts(38.0);
    let out = live(container(r).padding(Padding::ZERO.right(5).left(5)), move |p, l| {
        if l.on > 0.0 {
            p.fill(p.bounds, d / 2.0, tok().bg);
        }
    })
    .ms(0, 120)
    .on(open)
    .collapsed(0.0)
    .show_end();
    let dots = marked("ellipsis", "", mark(app), tok().accent, app.bar.pinned, Message::Bar(Msg::Pin));
    let dots = mouse_area(container(dots).id("menu-dots")).on_enter(Message::Bar(Msg::Enter));
    let tools = mouse_area(row![out, dots].align_y(Alignment::Center)).on_enter(Message::Bar(Msg::Enter)).on_exit(Message::Bar(Msg::Leave));
    row![].push(app.here_faces().map(|f| f.0)).push(tools).spacing(4).align_y(Alignment::Center).into()
}

pub fn view<'a>(app: &'a App, b: &'a Board) -> Element<'a, Message> {
    let ctx = app.ctx.as_ref();
    let dir = app.store.data_dir();
    let d = ts(38.0);
    let mut left = row![].spacing(8).align_y(Alignment::Center).height(d);
    let icon = icons::view(b.icon.as_deref(), dir, 20.0, tok().text).unwrap_or_else(|| icons::ui("image-plus", 18.0, tok().muted));
    left = left.push(hint(button(icon).padding(4).style(theme::button_ghost).on_press(Message::OpenPicker(PickTarget::Board(b.id.clone()))), "Board color and icon", Position::Bottom));
    let shared = app.shows_cloud();
    if shared {
        left = left.push(hint(icons::ui("cloud", 17.0, super::profile::cloud_color()), "Your team sees this", Position::Bottom));
    }
    let place = |t: BoardTab, icon, name: &str, n: usize| Place { icon, name: if n > 0 { format!("{name} {n}") } else { name.into() }, on: app.tab == t, press: Message::Tab(t) };
    let project = app.project().is_some();
    let mut places = vec![
        place(BoardTab::Board, "kanban", "Board", 0),
        place(BoardTab::Archive, "archive", "Archive", ctx.map_or(0, |c| c.archive.len())),
        place(BoardTab::Docs, "file-text", "Docs", app.docs.pages.len()),
    ];
    if project {
        places.push(place(BoardTab::Branches, "git-branch", "Branches", 0));
    }
    let places = switcher(places);
    // A long name gives way before the switcher does.
    let others = app.here_faces().map_or(0.0, |f| f.1);
    let room = (app.main_width() - ts(if shared { 325.0 } else { 300.0 } + if project { 42.0 } else { 0.0 }) - others).max(60.0);
    left = left.push(cut(container(text(&b.name).size(ts(19.0)).font(SEMIBOLD).wrapping(text::Wrapping::None)).max_width(room).clip(true), &b.name, ts(19.0), SEMIBOLD)).push(container(places).id("tabs"));
    if app.tab == BoardTab::Board && app.filter.is_active() {
        let (shown, total) = super::board_view::shown_counts(app);
        left = left.push(text(format!("Showing {shown} of {total}")).size(ts(12.0)).color(theme::SOFT).wrapping(text::Wrapping::None));
    }
    // Names under the tools need a little room below.
    stack![container(left).clip(true).padding(Padding::ZERO.right(d + 8.0 + others)).width(Fill), container(tools(app)).align_right(Fill)].push(Space::new()).into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::tests::{add_card, test_app};

    fn bar(app: &mut App, m: Msg) {
        let _ = app.update(Message::Bar(m));
    }

    #[test]
    fn tools_fold_after_leaving_unless_visited_again() {
        let (_d, mut app) = test_app();
        assert!(!app.bar_open());
        bar(&mut app, Msg::Enter);
        assert!(app.bar_open());
        bar(&mut app, Msg::Leave);
        let left_at = app.bar.visit;
        assert!(app.bar_open(), "they linger");
        bar(&mut app, Msg::Enter);
        bar(&mut app, Msg::Fold(left_at));
        assert!(app.bar_open(), "pointed at again");
        bar(&mut app, Msg::Fold(left_at + 1));
        assert!(!app.bar_open());
    }

    #[test]
    fn a_click_a_menu_or_a_search_keeps_them_out() {
        let (_d, mut app) = test_app();
        add_card(&mut app, 0, "a");
        bar(&mut app, Msg::Pin);
        assert!(app.bar_open());
        bar(&mut app, Msg::Pin);
        assert!(!app.bar_open());
        let _ = app.update(Message::Menu(menus::Msg::Toggle(MenuId::View)));
        assert!(app.bar_open());
        let _ = app.update(Message::Menu(menus::Msg::Close));
        let _ = app.update(Message::SearchChanged("a".into()));
        assert!(app.bar_open());
        let _ = app.update(Message::Key(keys::Action::Escape));
        assert!(!app.bar_open());
        let _ = app.update(Message::Key(keys::Action::Search));
        assert!(app.bar_open(), "/ opens the search");
    }
}
