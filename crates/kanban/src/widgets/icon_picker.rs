//! The icon half of the picker: the built-in Lucide set with search, and the user's own icons.
use crate::app::Message;
use super::controls::{Place, action, heading, round_in, switcher, well};
use super::scroll::scroll;
use super::live::live;
use crate::icons::{self, IconHandle};
use crate::theme::{self, SOFT, accent_light, accent_soft, alpha, mix, resolve, tok, ts};
use iced::widget::{Space, column, container, row, scrollable, text, text_input};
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
    /// The icon in use now.
    pub current: Option<String>,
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
}

impl State {
    pub fn new(mine: Vec<String>, current: Option<String>) -> State {
        State { tab: Tab::BuiltIn, query: String::new(), results: icons::search("", SHOWN), mine, error: None, current }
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

fn grid<'a>(cells: Vec<Element<'a, Message>>) -> Element<'a, Message> {
    let mut rows = column![].spacing(6);
    let mut cells = cells.into_iter().peekable();
    while cells.peek().is_some() {
        rows = rows.push(row(cells.by_ref().take(PER_ROW)).spacing(6));
    }
    rows.into()
}

fn cell<'a>(r: String, icon: Option<IconHandle>, s: &State) -> Element<'a, Message> {
    let chosen = s.current.as_deref() == Some(&r);
    live(Space::new().width(38).height(38), move |p, l| {
        let t = tok();
        p.fill(p.bounds, 12.0, if chosen { accent_soft() } else { alpha(t.text, 0.1 * l.hover) });
        p.icon(&icon, p.bounds.center(), 20.0 + 2.0 * l.hover, if chosen { accent_light() } else { mix(SOFT, t.text, l.hover) }, 0.0);
    })
    .on_press(msg(Msg::Pick(r)))
    .into()
}

pub fn view<'a>(s: &'a State, data_dir: &'a Path) -> Element<'a, Message> {
    let place = |t: Tab, icon, name: &str| Place { icon, name: name.into(), on: s.tab == t, press: msg(Msg::Tab(t)) };
    let tabs = switcher(vec![place(Tab::BuiltIn, "shapes", "Built-in"), place(Tab::Mine, "image", "My icons")]);
    let head = row![tabs, Space::new().width(Fill), action("ban", "No icon").on_press_maybe(s.current.is_some().then(|| msg(Msg::NoIcon)))].spacing(8).align_y(Alignment::Center);

    let scrolls = |e| scroll(scrollable(container(e).padding(iced::Padding::ZERO.right(16))).auto_scroll(true).height(230));
    let body: Element<'a, Message> = match s.tab {
        Tab::BuiltIn => {
            let cells = s.results.iter().map(|name| cell(format!("builtin:{name}"), icons::builtin(name), s)).collect();
            let find = well(text_input("Find an icon (bug, rocket, star…)", &s.query).on_input(|q| msg(Msg::Query(q))).size(ts(13.0)).padding([8, 12]).style(theme::text_input_style), false);
            let found: Element<'a, Message> = if s.results.is_empty() { text("No icons match").size(ts(13.0)).color(SOFT).into() } else { scrolls(grid(cells)) };
            column![find, found].spacing(10).into()
        }
        Tab::Mine => {
            let cells = s
                .mine
                .iter()
                .map(|r| column![cell(r.clone(), icons::handle(r, data_dir), s), round_in("trash-2", tok().muted, 20.0, Some(msg(Msg::DeleteMine(r.clone()))))].align_x(Alignment::Center).into())
                .collect();
            let upload = row![action("upload", "Upload").main().on_press(msg(Msg::Upload)), text("PNG, JPG, ICO or SVG, up to 2 MB").size(ts(12.0)).color(SOFT)].spacing(10).align_y(Alignment::Center);
            let error = s.error.as_ref().map(|e| text(e).size(ts(12.0)).color(resolve("red")));
            let found: Element<'a, Message> = if s.mine.is_empty() { text("No icons yet").size(ts(13.0)).color(SOFT).into() } else { scrolls(grid(cells)) };
            column![upload].push(error).push(found).spacing(10).into()
        }
    };
    column![heading("Icon"), head, body].spacing(10).width(368).into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::tests::{board, test_app};
    use crate::app::{Message, Modal, PickTarget};
    use kanban_core::model::EntryKind;

    #[test]
    fn query_filters_results() {
        let mut s = State::new(Vec::new(), None);
        assert_eq!(s.results.len(), SHOWN);
        s.update(Msg::Query("bug".into()));
        assert!(s.results.contains(&"bug"));
    }

    #[test]
    fn pick_sets_entry_icon() {
        let (_d, mut app) = test_app();
        let id = board(&app).settings.types[0].id.clone();
        let _ = app.update(Message::OpenPicker(PickTarget::Entry(EntryKind::Type, id)));
        let _ = app.view();
        let _ = app.update(Message::Icon(Msg::Pick("builtin:rocket".into())));
        assert_eq!(board(&app).settings.types[0].icon.as_deref(), Some("builtin:rocket"));
        assert!(matches!(app.modal, Modal::Picker { .. }), "stays open for the color");
    }

    #[test]
    fn board_icon_set_and_cleared() {
        let (_d, mut app) = test_app();
        let id = app.current.clone().unwrap();
        let _ = app.update(Message::OpenPicker(PickTarget::Board(id.clone())));
        let _ = app.update(Message::Icon(Msg::Pick("builtin:rocket".into())));
        assert_eq!(board(&app).icon.as_deref(), Some("builtin:rocket"));
        let _ = app.update(Message::OpenPicker(PickTarget::Board(id)));
        let _ = app.update(Message::Icon(Msg::NoIcon));
        assert_eq!(board(&app).icon, None);
    }

    #[test]
    fn failed_upload_shows_error_in_picker() {
        let (d, mut app) = test_app();
        let fake = d.path().join("fake.png");
        std::fs::write(&fake, b"nope").unwrap();
        let id = app.current.clone().unwrap();
        let _ = app.update(Message::OpenPicker(PickTarget::Board(id)));
        let _ = app.update(Message::Icon(Msg::Chosen(Some(fake))));
        let Modal::Picker { icon: Some(picker), .. } = &app.modal else { panic!() };
        assert!(picker.error.is_some());
        assert!(picker.mine.is_empty());
    }

    #[test]
    fn icon_in_use_is_not_deleted() {
        let (d, mut app) = test_app();
        let src = d.path().join("a.png");
        ::image::RgbaImage::from_pixel(8, 8, ::image::Rgba([1, 2, 3, 255])).save_with_format(&src, ::image::ImageFormat::Png).unwrap();
        let id = app.current.clone().unwrap();
        let _ = app.update(Message::OpenPicker(PickTarget::Board(id.clone())));
        let _ = app.update(Message::Icon(Msg::Chosen(Some(src))));
        let Modal::Picker { icon: Some(picker), .. } = &app.modal else { panic!() };
        let r = picker.mine[0].clone();
        let _ = app.update(Message::Icon(Msg::Pick(r.clone())));
        let _ = app.update(Message::OpenPicker(PickTarget::Board(id)));
        let _ = app.update(Message::Icon(Msg::DeleteMine(r.clone())));
        let Modal::Picker { icon: Some(picker), .. } = &app.modal else { panic!() };
        assert!(picker.error.is_some());
        assert_eq!(picker.mine, std::slice::from_ref(&r));
        assert_eq!(crate::icons::list_custom(d.path()), [r]);
    }
}
