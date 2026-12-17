//! The Docs tab layout: the open page over the whole area, and the list of pages and files under it.
use super::{Msg, RENAME_ID, editor, msg};
use crate::app::menus::Target;
use crate::app::people::faces;
use crate::app::{App, Message};
use crate::icons;
use crate::theme::{self, SEMIBOLD, SOFT, alpha, mix, resolve, tok, ts};
use crate::widgets::aside::aside;
use crate::widgets::controls::{action, hint, nothing, round, well};
use crate::widgets::cut::cut;
use crate::widgets::live::{glyph, live};
use crate::widgets::scroll::scroll;
use iced::border::radius;
use iced::widget::{Space, button, column, container, mouse_area, row, scrollable, text, text_input, tooltip};
use iced::{Alignment, Element, Fill, Padding, Point, Rectangle};
use kanban_core::markdown::{MediaKind, media_kind};
use std::time::Instant;

/// Every row of the list, so the light knows where to glide.
const ROW_H: f32 = 42.0;
const BADGE: f32 = 28.0;

/// A round badge and a name; `light` is how many rows away its light still is, if it has it.
fn row_face<'a>(icon: &str, name: &'a str, light: Option<f32>, press: Option<Message>) -> Element<'a, Message> {
    let (h, d, g) = (ts(ROW_H), ts(BADGE), glyph(icon));
    // One line: a long name is cut off, not wrapped.
    let name = cut(container(text(name).size(ts(13.0)).wrapping(text::Wrapping::None)).width(Fill).clip(true), name, ts(13.0), iced::Font::with_name("Segoe UI"));
    let body = row![Space::new().width(d), name].spacing(10).align_y(Alignment::Center).padding([0, 7]).height(h);
    let on = light.is_some();
    live(body, move |p, l| {
        let t = tok();
        if let Some(rows) = light {
            p.fill(Rectangle::new(Point::new(p.bounds.x, p.bounds.y + rows * h), p.bounds.size()), 14.0, alpha(t.accent, 0.25));
        }
        p.fill(p.bounds, 14.0, alpha(t.text, 0.05 * l.hover));
        let (at, lit) = (Point::new(p.bounds.x + 7.0 + d / 2.0, p.bounds.center_y()), if on { 1.0 } else { l.hover });
        p.circle(at, d, mix(mix(t.bg, t.accent, 0.3), t.accent, lit));
        p.icon(&g, at, d * 0.52, mix(mix(t.accent, t.text, 0.5), theme::on(t.accent), lit), 0.0);
    })
    .ink(move |l| mix(SOFT, tok().text, if on { 1.0 } else { 0.4 + 0.6 * l.hover }))
    .on_press_maybe(press)
    .into()
}

fn list(app: &App) -> Element<'_, Message> {
    let d = &app.docs;
    let now = Instant::now();
    let line = |r| container(r).height(ts(ROW_H)).align_y(Alignment::Center);
    let mut list = column![];
    for (n, p) in d.pages.iter().enumerate() {
        let item: Element<'_, Message> = if let Some((_, v)) = d.rename.as_ref().filter(|(from, _)| from == p) {
            well(text_input("Page name", v)
                .id(RENAME_ID)
                .on_input(|v| msg(Msg::RenameInput(v)))
                .on_submit(msg(Msg::CommitRename))
                .size(ts(13.0))
                .padding([8, 12])
                .style(theme::text_input_style), false)
        } else if d.delete_ask.as_deref() == Some(p.as_str()) {
            row![
                container(text("Delete?").size(ts(12.0)).color(resolve("red")).wrapping(text::Wrapping::None)).width(Fill).clip(true).padding(Padding::ZERO.left(8)),
                action("trash-2", "Delete").danger().done("Deleted").on_press(msg(Msg::Delete)),
                round("x", "Keep it", Some(msg(Msg::CancelDelete))),
            ]
            .spacing(4)
            .align_y(Alignment::Center)
            .into()
        } else {
            let open = d.open.as_ref().is_some_and(|e| e.title == *p);
            // It has two versions, and nobody has chosen yet.
            let two = app.said().iter().any(|s| s.page.as_ref() == Some(p) && s.notice.board == app.current).then(|| {
                let dot = live(Space::new().width(16).height(16), |p, _| p.circle(p.bounds.center(), 8.0, crate::app::messages::amber()));
                hint(dot, "Two versions: look at Messages", tooltip::Position::Bottom)
            });
            let here = app.at_page(p);
            let light = open.then(|| d.lit.map_or(0.0, |l| l.at(now) - n as f32));
            row![
                mouse_area(row_face("file-text", p, light, Some(msg(Msg::Open(p.clone()))))).on_double_click(msg(Msg::StartRename(p.clone()))).on_right_press(Message::Context(Target::Page(p.clone()))),
            ]
            .push(two)
            .push((!here.is_empty()).then(|| faces(&here, ts(20.0))))
            .extend([
                round("pencil", "Rename", Some(msg(Msg::StartRename(p.clone())))),
                round("trash-2", "Delete", Some(msg(Msg::AskDelete(p.clone())))),
            ])
            .align_y(Alignment::Center)
            .into()
        };
        list = list.push(line(item));
    }
    list = list.push(row_face("plus", "New page", None, Some(msg(Msg::New))));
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
    let list = scroll(scrollable(container(list).padding(Padding::new(8.0).left(0).right(14))).auto_scroll(true).height(Fill));
    mouse_area(list).on_right_press(Message::Context(Target::Pages)).into()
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
            let body = column![title, column![linked_from(app, &e.title), slot, editor::view(app, e)]].spacing(10).max_width(1000);
            let right = if app.main_width() < 700.0 { 20.0 } else { 44.0 };
            scroll(scrollable(container(body).padding(Padding::new(20.0).left(44).right(right))).auto_scroll(true).height(Fill).width(Fill))
        }
        None => nothing("No page open", Some(action("plus", "New page").on_press(msg(Msg::New)).into())),
    };
    // The page ends at the window's edges; a panel beside it leaves a gap.
    let corners = radius(0.0).top_left(22.0).top_right(if app.side_width(true) > 0.0 { 22.0 } else { 0.0 });
    let here = d.open.as_ref().map_or(Target::Pages, |e| Target::Page(e.title.clone()));
    let page = mouse_area(container(page).width(Fill).height(Fill)).on_right_press(Message::Context(here));
    aside(list(app), page, d.list_open, corners, |open| msg(Msg::List(open)))
}
