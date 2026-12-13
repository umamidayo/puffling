//! The icon picker dialog: the built-in Lucide set with search, and the user's own icons.
use crate::app::Message;
use crate::icons;
use crate::theme::{self, tok, SEMIBOLD, SOFT, resolve, ts};
use iced::widget::{Space, button, column, container, row, scrollable, text, text_input};
use iced::{Alignment, Element, Fill};
use std::path::{Path, PathBuf};

/// Built-in icons shown at once.
pub const SHOWN: usize = 120;
const PER_ROW: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    BuiltIn,
    Mine,
}

#[derive(Debug, Clone)]
pub struct State {
    pub tab: Tab,
    pub query: String,
    pub results: Vec<&'static str>,
    /// The user's icons (`custom:` refs), newest first.
    pub mine: Vec<String>,
    pub error: Option<String>,
}

#[derive(Debug, Clone)]
pub enum Msg {
    Tab(Tab),
    Query(String),
    Pick(String),
    NoIcon,
    Upload,
    /// The file dialog closed: the chosen file, if any.
    Chosen(Option<PathBuf>),
    DeleteMine(String),
    Cancel,
}

impl State {
    pub fn new(mine: Vec<String>) -> State {
        State { tab: Tab::BuiltIn, query: String::new(), results: icons::search("", SHOWN), mine, error: None }
    }

    /// Handles the in-dialog messages; picking, uploading and closing belong to the app.
    pub fn update(&mut self, msg: Msg) {
        match msg {
            Msg::Tab(t) => self.tab = t,
            Msg::Query(q) => {
                self.results = icons::search(&q, SHOWN);
                self.query = q;
            }
            _ => {}
        }
    }
}

fn msg(m: Msg) -> Message {
    Message::Icon(m)
}

fn tab_button(label: &str, on: bool, t: Tab) -> Element<'_, Message> {
    button(text(label).size(ts(13.0))).padding([4, 12]).style(theme::chip(tok().accent, on)).on_press(msg(Msg::Tab(t))).into()
}

fn grid<'a>(cells: Vec<Element<'a, Message>>) -> Element<'a, Message> {
    let mut rows = column![].spacing(6);
    let mut cells = cells.into_iter().peekable();
    while cells.peek().is_some() {
        rows = rows.push(row(cells.by_ref().take(PER_ROW)).spacing(6));
    }
    rows.into()
}

pub fn view<'a>(s: &'a State, data_dir: &'a Path) -> Element<'a, Message> {
    let tabs = row![
        tab_button("Built-in", s.tab == Tab::BuiltIn, Tab::BuiltIn),
        tab_button("My icons", s.tab == Tab::Mine, Tab::Mine),
        Space::new().width(Fill),
        button(text("No icon").size(ts(13.0))).style(theme::button_ghost).on_press(msg(Msg::NoIcon)),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    let body: Element<'a, Message> = match s.tab {
        Tab::BuiltIn => {
            let cells = s
                .results
                .iter()
                .map(|name| button(icons::ui(name, 20.0, SOFT)).padding(8).style(theme::button_ghost).on_press(msg(Msg::Pick(format!("builtin:{name}")))).into())
                .collect();
            let mut c = column![
                text_input("Search icons (bug, rocket, star…)", &s.query).on_input(|q| msg(Msg::Query(q))).size(ts(13.0)).padding([5, 8]).style(theme::text_input_style),
            ]
            .spacing(10);
            c = c.push(if s.results.is_empty() { Element::from(text("No icons match").size(ts(13.0)).color(tok().muted)) } else { scrollable(grid(cells)).auto_scroll(true).height(260).into() });
            c.into()
        }
        Tab::Mine => {
            let cells = s
                .mine
                .iter()
                .map(|r| {
                    let icon = icons::view(Some(r), data_dir, 24.0, SOFT).unwrap_or_else(|| Space::new().width(24).height(24).into());
                    column![
                        button(icon).padding(6).style(theme::button_ghost).on_press(msg(Msg::Pick(r.clone()))),
                        button(icons::ui("trash-2", 11.0, tok().muted)).padding(2).style(theme::button_ghost).on_press(msg(Msg::DeleteMine(r.clone()))),
                    ]
                    .align_x(Alignment::Center)
                    .into()
                })
                .collect();
            let mut c = column![
                row![
                    button(text("Upload…").size(ts(13.0))).style(theme::button_primary).padding([5, 14]).on_press(msg(Msg::Upload)),
                    text("PNG, JPG, ICO or SVG, up to 2 MB").size(ts(12.0)).color(tok().muted),
                ]
                .spacing(10)
                .align_y(Alignment::Center)
            ]
            .spacing(10);
            if let Some(e) = &s.error {
                c = c.push(text(e).size(ts(12.0)).color(resolve("red")));
            }
            c = c.push(if s.mine.is_empty() { Element::from(text("No icons yet").size(ts(13.0)).color(tok().muted)) } else { scrollable(grid(cells)).auto_scroll(true).height(220).into() });
            c.into()
        }
    };

    let actions = row![Space::new().width(Fill), button(text("Cancel").size(ts(13.0))).style(theme::button_ghost).on_press(msg(Msg::Cancel))];
    container(column![text("Icon").size(ts(15.0)).font(SEMIBOLD), tabs, body, actions].spacing(12)).padding(20).width(400).into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::tests::{board, test_app};
    use crate::app::{IconTarget, Message, Modal};
    use kanban_core::model::EntryKind;

    #[test]
    fn query_filters_results() {
        let mut s = State::new(Vec::new());
        assert_eq!(s.results.len(), SHOWN);
        s.update(Msg::Query("bug".into()));
        assert!(s.results.contains(&"bug"));
    }

    #[test]
    fn pick_sets_entry_icon() {
        let (_d, mut app) = test_app();
        let id = board(&app).settings.types[0].id.clone();
        let _ = app.update(Message::OpenIconPicker(IconTarget::Entry(EntryKind::Type, id)));
        let _ = app.view();
        let _ = app.update(Message::Icon(Msg::Pick("builtin:rocket".into())));
        assert_eq!(board(&app).settings.types[0].icon.as_deref(), Some("builtin:rocket"));
        assert!(matches!(app.modal, Modal::None));
    }

    #[test]
    fn board_icon_set_and_cleared() {
        let (_d, mut app) = test_app();
        let id = app.current.clone().unwrap();
        let _ = app.update(Message::OpenIconPicker(IconTarget::Board(id.clone())));
        let _ = app.update(Message::Icon(Msg::Pick("builtin:rocket".into())));
        assert_eq!(board(&app).icon.as_deref(), Some("builtin:rocket"));
        let _ = app.update(Message::OpenIconPicker(IconTarget::Board(id)));
        let _ = app.update(Message::Icon(Msg::NoIcon));
        assert_eq!(board(&app).icon, None);
    }

    #[test]
    fn failed_upload_shows_error_in_picker() {
        let (d, mut app) = test_app();
        let fake = d.path().join("fake.png");
        std::fs::write(&fake, b"nope").unwrap();
        let id = app.current.clone().unwrap();
        let _ = app.update(Message::OpenIconPicker(IconTarget::Board(id)));
        let _ = app.update(Message::Icon(Msg::Chosen(Some(fake))));
        let Modal::IconPicker { picker, .. } = &app.modal else { panic!() };
        assert!(picker.error.is_some());
        assert!(picker.mine.is_empty());
    }

    #[test]
    fn icon_in_use_is_not_deleted() {
        let (d, mut app) = test_app();
        let src = d.path().join("a.png");
        ::image::RgbaImage::from_pixel(8, 8, ::image::Rgba([1, 2, 3, 255])).save_with_format(&src, ::image::ImageFormat::Png).unwrap();
        let id = app.current.clone().unwrap();
        let _ = app.update(Message::OpenIconPicker(IconTarget::Board(id.clone())));
        let _ = app.update(Message::Icon(Msg::Chosen(Some(src))));
        let Modal::IconPicker { picker, .. } = &app.modal else { panic!() };
        let r = picker.mine[0].clone();
        let _ = app.update(Message::Icon(Msg::Pick(r.clone())));
        let _ = app.update(Message::OpenIconPicker(IconTarget::Board(id)));
        let _ = app.update(Message::Icon(Msg::DeleteMine(r.clone())));
        let Modal::IconPicker { picker, .. } = &app.modal else { panic!() };
        assert!(picker.error.is_some());
        assert_eq!(picker.mine, std::slice::from_ref(&r));
        assert_eq!(crate::icons::list_custom(d.path()), [r]);
    }
}
