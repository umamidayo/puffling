//! The Docs tab layout: the open page over the whole area, and the list of pages and files under it.
use super::{FIND_ID, Msg, PAGE_ID, RENAME_ID, Row, editor, msg, same_folder};
use crate::app::drag::{Event as DragEvent, Item, Target as Drop};
use crate::app::menus::Target;
use crate::app::people::faces;
use crate::app::{App, Message, PickTarget};
use crate::icons::{self, IconHandle};
use crate::theme::{self, SEMIBOLD, SOFT, alpha, mix, resolve, tok, ts};
use crate::widgets::aside::aside;
use crate::widgets::carry::carry;
use crate::widgets::controls::{action, hint, nothing, round, well};
use crate::widgets::cut::cut;
use crate::widgets::live::{glyph, live};
use crate::widgets::scroll::scroll;
use iced::border::radius;
use iced::widget::{MouseArea, Space, button, column, container, mouse_area, row, scrollable, text, text_input, tooltip};
use iced::{Alignment, Color, Element, Fill, Padding, Point, Rectangle};
use kanban_core::markdown::{MediaKind, media_kind};
use kanban_core::ops::docs::{folder, folder_key, own_name};
use std::time::Instant;

/// Every row of the list, so the light knows where to glide.
const ROW_H: f32 = 42.0;
const BADGE: f32 = 28.0;

/// A page in the hand.
pub fn held<'a>(app: &App, title: &str) -> Element<'a, Message> {
    row_face(face(app, title, "file-text"), own_name(title), None, None)
}

/// An icon with its color; `None` is the theme's.
struct Face(Option<IconHandle>, Option<Color>);

impl From<&str> for Face {
    fn from(icon: &str) -> Face {
        Face(glyph(icon), None)
    }
}

/// How a page looks, or a folder by its `folder_key`. An icon that isn't on this computer is the plain one.
fn face(app: &App, name: &str, plain: &str) -> Face {
    let look = app.doc_look(name);
    Face(look.icon.and_then(|i| icons::handle(&i, app.store.data_dir())).or_else(|| glyph(plain)), look.color.map(|c| resolve(&c)))
}

/// A small line of the list: a heading of the open page, or a line that was found.
fn small_line<'a>(words: String, indent: f32, press: Message) -> Element<'a, Message> {
    let words = container(text(words).size(ts(12.0)).wrapping(text::Wrapping::None)).width(Fill).clip(true);
    live(container(words).padding(Padding::from([5, 8]).left(indent)), |p, l| p.fill(p.bounds, 9.0, alpha(tok().text, 0.06 * l.hover)))
        .ink(|l| mix(SOFT, tok().text, l.hover))
        .on_press(press)
        .into()
}

/// The pages that have the searched words, in their name or their text.
fn found(app: &App) -> Element<'_, Message> {
    let d = &app.docs;
    let words = d.find.trim().to_lowercase();
    let mut list = column![];
    let mut none = true;
    for p in &d.pages {
        let hits: Vec<_> = d.hits.iter().filter(|h| h.title == *p).collect();
        if hits.is_empty() && !p.to_lowercase().contains(&words) {
            continue;
        }
        none = false;
        list = list.push(row_face(face(app, p, "file-text"), p, None, Some(msg(Msg::Open(p.clone())))));
        list = list.extend(hits.into_iter().map(|h| small_line(h.text.clone(), 45.0, msg(Msg::OpenAt(p.clone(), h.line)))));
    }
    if none {
        list = list.push(container(text("Nothing found").size(ts(13.0)).color(tok().muted)).padding([10, 8]));
    }
    list.into()
}

/// A round badge and a name; `light` is how many rows away its light still is, if it has it.
fn row_face<'a>(face: impl Into<Face>, name: impl Into<String>, light: Option<f32>, press: Option<Message>) -> Element<'a, Message> {
    let Face(g, color) = face.into();
    let (h, d, name) = (ts(ROW_H), ts(BADGE), name.into());
    // One line: a long name is cut off, not wrapped.
    let name = cut(container(text(name.clone()).size(ts(13.0)).wrapping(text::Wrapping::None)).width(Fill).clip(true), name, ts(13.0), iced::Font::with_name("Segoe UI"));
    let body = row![Space::new().width(d), name].spacing(10).align_y(Alignment::Center).padding([0, 7]).height(h);
    let on = light.is_some();
    live(body, move |p, l| {
        let t = tok();
        let c = color.unwrap_or(t.accent);
        if let Some(rows) = light {
            p.fill(Rectangle::new(Point::new(p.bounds.x, p.bounds.y + rows * h), p.bounds.size()), 14.0, alpha(c, 0.25));
        }
        p.fill(p.bounds, 14.0, alpha(t.text, 0.05 * l.hover));
        let (at, lit) = (Point::new(p.bounds.x + 7.0 + d / 2.0, p.bounds.center_y()), if on { 1.0 } else { l.hover });
        p.circle(at, d, mix(mix(t.bg, c, 0.3), c, lit));
        p.icon(&g, at, d * 0.52, mix(mix(c, t.text, 0.5), theme::on(c), lit), 0.0);
    })
    .ink(move |l| mix(SOFT, tok().text, if on { 1.0 } else { 0.4 + 0.6 * l.hover }))
    .on_press_maybe(press)
    .into()
}

/// While a page is dragged, being over `area` means going to folder `f`.
fn over<'a>(drags: bool, area: MouseArea<'a, Message>, f: Option<&str>) -> MouseArea<'a, Message> {
    let f = f.map(String::from);
    if drags { area.on_move(move |_| Message::Drag(DragEvent::HoverFolder(f.clone()))) } else { area }
}

fn list(app: &App) -> Element<'_, Message> {
    let d = &app.docs;
    let now = Instant::now();
    let line = |r| container(r).height(ts(ROW_H)).align_y(Alignment::Center);
    let mut list = column![];
    let held = if let Some(Item::Page { id }) = app.drag.item() { Some(id.as_str()) } else { None };
    // Where the page in the hand would go, if that isn't where it is.
    let goes = match app.effective_target() {
        Some(Drop::Folder(f)) => Some(f),
        _ => None,
    };
    let drags = held.is_some();
    for (n, r) in d.rows(app.current.as_ref().and_then(|b| app.prefs.shut.get(b))).into_iter().enumerate() {
        let (p, of) = match r {
            Row::Folder { name, count, shut } => {
                if let Some((_, v)) = d.naming.as_ref().filter(|(from, _)| same_folder(from, &name)) {
                    list = list.push(line(well(text_input("Folder name", v)
                        .id(RENAME_ID)
                        .on_input(|v| msg(Msg::RenameInput(v)))
                        .on_submit(msg(Msg::CommitRename))
                        .size(ts(13.0))
                        .padding([8, 12])
                        .style(theme::text_input_style), false)));
                    continue;
                }
                let light = goes.as_ref().is_some_and(|g| g.as_deref().is_some_and(|g| same_folder(g, &name))).then_some(0.0);
                let face = row_face(face(app, &folder_key(&name), if shut { "folder" } else { "folder-open" }), name.clone(), light, Some(msg(Msg::Shut(name.clone()))));
                let count = container(text(count).size(ts(12.0)).color(tok().muted)).padding([0, 10]);
                let area = mouse_area(row![face, count].align_y(Alignment::Center)).on_right_press(Message::Context(Target::Folder(name.clone())));
                list = list.push(line(over(drags, area, Some(&name)).into()));
                continue;
            }
            Row::Page { title, folder } => (title, folder),
        };
        let open = d.open.as_ref().is_some_and(|e| e.title == *p);
        let shown = own_name(p);
        let item: Element<'_, Message> = if let Some((_, v)) = d.rename.as_ref().filter(|(from, _)| from == p) {
            well(text_input("Page name", v)
                .id(RENAME_ID)
                .on_input(|v| msg(Msg::RenameInput(v)))
                .on_submit(msg(Msg::CommitRename))
                .size(ts(13.0))
                .padding([8, 12])
                .style(theme::text_input_style), false)
        } else if d.delete_ask.as_deref() == Some(p) {
            row![
                container(text("Delete?").size(ts(12.0)).color(resolve("red")).wrapping(text::Wrapping::None)).width(Fill).clip(true).padding(Padding::ZERO.left(8)),
                action("trash-2", "Delete").danger().done("Deleted").on_press(msg(Msg::Delete)),
                round("x", "Keep it", Some(msg(Msg::CancelDelete))),
            ]
            .spacing(4)
            .align_y(Alignment::Center)
            .into()
        } else {
            // It has two versions, and nobody has chosen yet.
            let two = app.said().iter().any(|s| s.page.as_deref() == Some(p) && s.notice.board == app.current).then(|| {
                let dot = live(Space::new().width(16).height(16), |p, _| p.circle(p.bounds.center(), 8.0, crate::app::messages::amber()));
                hint(dot, "Two versions: look at Messages", tooltip::Position::Bottom)
            });
            let here = app.at_page(p);
            let light = open.then(|| d.lit.map_or(0.0, |l| l.at(now) - n as f32));
            row![
                mouse_area(carry(row_face(face(app, p, "file-text"), shown, light, None), |g| Message::Grab(g, false)).key(p))
                    .on_press(Message::Drag(DragEvent::Press(Item::Page { id: p.into() })))
                    .on_release(Message::Drag(DragEvent::Release))
                    .on_double_click(msg(Msg::StartRename(p.into())))
                    .on_right_press(Message::Context(Target::Page(p.into())))
                    .interaction(iced::mouse::Interaction::Pointer),
            ]
            .push(two)
            .push((!here.is_empty()).then(|| faces(&here, ts(20.0))))
            .extend([
                round("pencil", "Rename", Some(msg(Msg::StartRename(p.into())))),
                round("trash-2", "Delete", Some(msg(Msg::AskDelete(p.into())))),
            ])
            .align_y(Alignment::Center)
            .into()
        };
        let inset = if of.is_some() { 14.0 } else { 0.0 };
        let row = container(line(item)).padding(Padding::ZERO.left(inset));
        list = list.push(over(drags, mouse_area(row), of.as_deref()));
        // The open page's headings, to go to them.
        let heads = d.open.as_ref().filter(|_| open).map(|e| e.outline()).filter(|h| h.len() > 1).unwrap_or_default();
        if !heads.is_empty() {
            let words = if d.folded { format!("Show {} headings", heads.len()) } else { "Hide headings".into() };
            let top = heads.iter().map(|h| h.1).min().unwrap_or(1);
            let shown = heads.into_iter().filter(|_| !d.folded);
            list = list.extend(shown.map(|(i, level, words)| small_line(words, inset + 45.0 + 12.0 * f32::from((level - top).min(3)), msg(Msg::Jump(i)))));
            list = list.push(small_line(words, inset + 45.0, msg(Msg::Fold)));
        }
    }
    if held.is_some_and(|p| folder(p).is_some()) {
        list = list.push(over(drags, mouse_area(row_face("folder-output", "No folder", (goes == Some(None)).then_some(0.0), None)), None));
    } else {
        let new = round("folder-plus", "New folder", Some(msg(Msg::NewFolder(None))));
        list = list.push(over(drags, mouse_area(row![row_face("plus", "New page", None, Some(msg(Msg::New))), new].align_y(Alignment::Center)), None));
    }
    if !d.files.is_empty() {
        list = list.push(container(text("Files").size(ts(12.0)).color(tok().muted)).padding(Padding::from([4, 8]).top(12)));
    }
    for f in &d.files {
        let kind = media_kind(f);
        let icon = match kind {
            Some(MediaKind::Image) => "image",
            Some(MediaKind::Video) => "film",
            Some(MediaKind::Audio) => "music",
            None => "file",
        };
        let open = mouse_area(row_face(icon, f, None, kind.map(|_| msg(Msg::OpenFile(f.clone()))))).on_right_press(Message::Context(Target::File(f.clone())));
        list = list.push(row![open, round("trash-2", "Delete", Some(msg(Msg::RemoveFile(f.clone()))))].align_y(Alignment::Center));
    }
    let find = well(text_input("Search the pages", &d.find).id(FIND_ID).on_input(|v| msg(Msg::Find(v))).size(ts(13.0)).padding([8, 12]).style(theme::text_input_style), false);
    let list = if d.find.trim().is_empty() { list.into() } else { found(app) };
    let list = column![find, list].spacing(6);
    let list = scroll(scrollable(container(list).padding(Padding::new(8.0).left(0).right(14))).auto_scroll(true).height(Fill));
    let list = mouse_area(list).on_right_press(Message::Context(Target::Pages));
    if held.is_some() { list.on_exit(Message::Drag(DragEvent::LeaveFolders)).into() } else { list.into() }
}

/// The cards that link to this page.
fn linked_from<'a>(app: &'a App, title: &str) -> Element<'a, Message> {
    let Some(b) = app.ctx.as_ref().map(|c| &c.board) else { return Space::new().into() };
    let cards = b.columns.iter().flat_map(|col| col.cards.iter().map(move |c| (col, c))).filter(|(_, c)| c.links.iter().any(|l| l.eq_ignore_ascii_case(title)));
    let mut all = cards.map(|(col, c)| {
        let color = resolve(&col.color);
        let words = row![text(c.title.as_str()).size(ts(13.0)), text(col.name.as_str()).size(ts(12.0)).color(theme::mix(color, iced::Color::WHITE, 0.25))].spacing(8).align_y(Alignment::Center);
        live(container(words).padding(Padding::from([5, 12]).left(26)), move |p, l| {
            let t = tok();
            p.fill(p.bounds, ts(12.0), theme::alpha(t.text, 0.05 + 0.07 * l.hover));
            p.circle(iced::Point::new(p.bounds.x + 14.0, p.bounds.center_y()), 8.0, color);
        })
        .on_press(Message::OpenCard(c.id.clone()))
        .into()
    }).peekable();
    if all.peek().is_none() {
        return Space::new().into();
    }
    let first: Element<'_, Message> = text("Cards with this page").size(ts(12.0)).color(tok().muted).into();
    container(row(std::iter::once(first).chain(all)).spacing(8).align_y(Alignment::Center).wrap().vertical_spacing(6)).padding(Padding::ZERO.left(4).bottom(12)).into()
}

pub fn view(app: &App) -> Element<'_, Message> {
    let d = &app.docs;
    let page: Element<'_, Message> = match &d.open {
        Some(e) => {
            let draft = d.rename.as_ref().filter(|(from, _)| *from == e.title).map_or(e.title.as_str(), |(_, v)| v.as_str());
            let title = text_input("Page title", draft)
                .on_input(|v| msg(Msg::TitleInput(v)))
                .on_submit(msg(Msg::CommitRename))
                .font(SEMIBOLD)
                .size(ts(26.0))
                .padding([4, 4])
                .style(|_, _| text_input::Style {
                    background: iced::Color::TRANSPARENT.into(),
                    border: iced::Border::default(),
                    icon: tok().muted,
                    placeholder: tok().muted,
                    value: tok().text,
                    selection: theme::alpha(tok().accent, 0.4),
                });
            // The bar sits in a slot that is always there: inserting it would move the editor to a
            // new place in the widget tree, which rebuilds every block and drops typing focus.
            let mut slot: Element<'_, Message> = Space::new().into();
            if e.conflict.is_some() {
                let bar = row![
                    icons::ui("triangle-alert", 15.0, resolve("yellow")),
                    text(if e.id.is_some() { "Someone else changed the same part of this page." } else { "The AI changed this page." }).size(ts(13.0)),
                    Space::new().width(Fill),
                    if e.id.is_some() { action("users", "Show theirs") } else { action("sparkles", "Show the AI's version") }.main().on_press(msg(Msg::ShowTheirs)),
                    button(text("Keep mine").size(ts(12.0))).padding([4, 10]).style(theme::button_ghost).on_press(msg(Msg::KeepMine)),
                ]
                .spacing(10)
                .align_y(Alignment::Center);
                let bar = container(bar).padding([8, 12]).style(|_| container::Style {
                    background: Some(theme::alpha(resolve("yellow"), 0.12).into()),
                    border: iced::Border { color: theme::alpha(resolve("yellow"), 0.4), width: 1.0, radius: 8.0.into() },
                    ..Default::default()
                });
                slot = container(bar).padding(Padding::ZERO.bottom(10)).into();
            }
            let show = crate::widgets::controls::round("folder-open", "Show the file in Explorer", Some(msg(Msg::Show(e.title.clone()))));
            let Face(icon, color) = face(app, &e.title, "file-text");
            let badge = live(Space::new().width(ts(38.0)).height(ts(38.0)), move |p, l| {
                let t = tok();
                let c = color.unwrap_or(t.accent);
                p.circle(p.bounds.center(), p.bounds.width, mix(mix(t.bg, c, 0.3), c, l.hover));
                p.icon(&icon, p.bounds.center(), p.bounds.width * 0.52, mix(mix(c, t.text, 0.5), theme::on(c), l.hover), 0.0);
            });
            let badge = hint(badge.on_press(Message::OpenPicker(PickTarget::Doc(e.title.clone()))), "Color and icon", tooltip::Position::Bottom);
            let title = row![badge, title, show].spacing(8).align_y(Alignment::Center);
            let body = column![title, column![linked_from(app, &e.title), slot, editor::view(app, e)]].spacing(10).max_width(1000);
            let right = if app.main_width() < 700.0 { 20.0 } else { 44.0 };
            scroll(scrollable(container(body).padding(Padding::new(20.0).left(44).right(right))).id(PAGE_ID).auto_scroll(true).height(Fill).width(Fill))
        }
        None => nothing("No page open", Some(action("plus", "New page").on_press(msg(Msg::New)).into())),
    };
    // The page ends at the window's edges; a panel beside it leaves a gap.
    let corners = radius(0.0).top_left(22.0).top_right(if app.side_width(true) > 0.0 { 22.0 } else { 0.0 });
    let here = d.open.as_ref().map_or(Target::Pages, |e| Target::Page(e.title.clone()));
    let page = mouse_area(container(page).width(Fill).height(Fill)).on_right_press(Message::Context(here));
    aside(list(app), page, d.list_open, corners, |open| msg(Msg::List(open)))
}
