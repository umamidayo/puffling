//! The Docs tab layout: the page list on the left, the open page on the right.
use super::{Msg, RENAME_ID, editor, msg};
use crate::app::{App, Message};
use crate::icons;
use crate::theme::{self, SEMIBOLD, SOFT, resolve, tok, ts};
use crate::widgets::controls::{action, nothing, well};
use crate::widgets::scroll::scroll;
use iced::widget::{Space, button, column, container, mouse_area, row, scrollable, text, text_input};
use iced::{Alignment, Element, Fill, Padding};
use kanban_core::markdown::{MediaKind, media_kind};

pub fn view(app: &App) -> Element<'_, Message> {
    let d = &app.docs;
    let new = button(row![icons::ui("plus", 14.0, SOFT), text("New page").size(ts(13.0)).color(SOFT)].spacing(6).align_y(Alignment::Center))
        .padding([5, 8])
        .style(theme::button_ghost)
        .on_press(msg(Msg::New));
    let mut list = column![new].spacing(2);
    for p in &d.pages {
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
                text("Delete page?").size(ts(12.0)).color(resolve("red")),
                Space::new().width(Fill),
                action("trash-2", "Delete").danger().done("Deleted").on_press(msg(Msg::Delete)),
                action("x", "Cancel").on_press(msg(Msg::CancelDelete)),
            ]
            .spacing(6)
            .align_y(Alignment::Center)
            .padding([4, 8])
            .into()
        } else {
            let open = d.open.as_ref().is_some_and(|e| e.title == *p);
            let name = button(text(p.as_str()).size(ts(13.0))).width(Fill).padding([5, 8]).style(theme::choice(tok().accent, open)).on_press(msg(Msg::Open(p.clone())));
            let icon_btn = |name: &'static str, m: Msg| button(icons::ui(name, 13.0, SOFT)).padding(4).style(theme::button_ghost).on_press(msg(m));
            row![
                mouse_area(name).on_double_click(msg(Msg::StartRename(p.clone()))),
                icon_btn("pencil", Msg::StartRename(p.clone())),
                icon_btn("trash-2", Msg::AskDelete(p.clone())),
            ]
            .spacing(2)
            .align_y(Alignment::Center)
            .into()
        };
        list = list.push(item);
    }
    if !d.files.is_empty() {
        list = list.push(container(text("Files").size(ts(12.0)).color(tok().muted)).padding(Padding::from([4, 8]).top(14)));
    }
    for f in &d.files {
        let kind = media_kind(f);
        let icon = match kind {
            Some(MediaKind::Image) => "image",
            Some(MediaKind::Video) => "film",
            Some(MediaKind::Audio) => "music",
            None => "file",
        };
        // One line: a long name is cut off, not wrapped.
        let name = container(text(f.as_str()).size(ts(13.0)).wrapping(text::Wrapping::None)).width(Fill).clip(true);
        let open = button(row![icons::ui(icon, 14.0, SOFT), name].spacing(6).align_y(Alignment::Center))
            .width(Fill)
            .padding([5, 8])
            .style(theme::button_ghost)
            .on_press_maybe(kind.map(|_| msg(Msg::OpenFile(f.clone()))));
        let remove = button(icons::ui("trash-2", 13.0, SOFT)).padding(4).style(theme::button_ghost).on_press(msg(Msg::RemoveFile(f.clone())));
        list = list.push(row![open, remove].spacing(2).align_y(Alignment::Center));
    }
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
                    text("Claude changed this page.").size(ts(13.0)),
                    Space::new().width(Fill),
                    action("sparkles", "Show Claude's version").main().on_press(msg(Msg::ShowTheirs)),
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
            let body = column![title, column![slot, editor::view(app, e)]].spacing(10).max_width(860);
            scroll(scrollable(container(body).padding(Padding::ZERO.right(18).bottom(24))).auto_scroll(true).height(Fill).width(Fill))
        }
        None => nothing("No page open", Some(action("plus", "New page").on_press(msg(Msg::New)).into())),
    };
    if app.docs_stacked() {
        let list = container(scroll(scrollable(container(list).padding(Padding::ZERO.right(18))).auto_scroll(true).width(Fill))).max_height(150);
        return column![list, page].spacing(14).height(Fill).into();
    }
    row![container(scroll(scrollable(container(list).padding(Padding::ZERO.right(14))).auto_scroll(true))).width(230), page].spacing(18).height(Fill).into()
}
