//! The board list on the left.
use super::drag::{Event as DragEvent, Item, Target};
use super::{App, Editing, Message, board_view::EDIT_ID};
use crate::icons;
use crate::theme::{self, tok, SEMIBOLD, SOFT, ts};
use iced::widget::{Space, button, column, container, mouse_area, row, text, text_input};
use iced::{Alignment, Element, Fill, Padding, mouse};
use std::time::Instant;

pub const ROW_H: f32 = 32.0;
const ROW_GAP: f32 = 3.0;
const CONNECTED: &str = "Claude connected";

/// The sidebar's Claude pill: connected when a Claude app used the server in the last 15 minutes.
/// shortcut: re-evaluated on redraw, so it can stay "connected" a while past 15 min on an idle window.
pub fn claude_pill_label(s: &crate::mcp::status::McpStatus, now: jiff::Timestamp) -> &'static str {
    if crate::mcp::status::connected_recently(s, now).is_some() { CONNECTED } else { "Connect Claude" }
}
pub const WIDTH: f32 = 200.0;

/// One board row's content (also used for the floating copy while dragging).
pub fn row_content<'a>(app: &'a App, id: &'a str, name: &'a str, selected: bool) -> Element<'a, Message> {
    let icon_ref = if selected { app.ctx.as_ref().and_then(|c| c.board.icon.as_deref()) } else { None };
    let dir = app.store.data_dir();
    let mut label = row![].spacing(8).align_y(Alignment::Center);
    label = label.push(icons::view(icon_ref, dir, 14.0, SOFT).unwrap_or_else(|| icons::ui("layout-dashboard", 14.0, SOFT)));
    label = label.push(text(name).size(ts(13.0)).width(Fill));
    if selected && app.drag.is_idle() {
        label = label.push(button(icons::ui("trash-2", 13.0, tok().muted)).style(theme::button_ghost).padding(2).on_press(Message::DeleteBoard(id.to_string())));
    }
    label.into()
}

pub fn view(app: &App) -> Element<'_, Message> {
    let now = Instant::now();
    let gap = |idx: usize| -> Element<'_, Message> {
        let h = app.anims.slot_size(&Target::BoardSlot(idx), ROW_H + ROW_GAP, now);
        if h < 0.5 {
            return Space::new().height(0).into();
        }
        container(container(Space::new().width(Fill).height((h - ROW_GAP).max(0.0))).style(theme::slot)).padding(Padding::ZERO.bottom(h.min(ROW_GAP))).into()
    };
    let dragged = match app.drag.item() {
        Some(Item::Board { id, .. }) => Some(id.as_str()),
        _ => None,
    };

    let mut list = column![text("BOARDS").size(ts(11.0)).font(SEMIBOLD).color(tok().muted), Space::new().height(9)];
    for (i, (id, name)) in app.boards.iter().enumerate() {
        list = list.push(gap(i));
        let selected = app.current.as_deref() == Some(id.as_str());
        if let Editing::BoardName { board_id, value } = &app.editing
            && board_id == id
        {
            let input = text_input("Board name", value)
                .id(EDIT_ID)
                .on_input(Message::EditChanged)
                .on_submit(Message::CommitEdit)
                .size(ts(13.0))
                .padding([8, 12])
                .style(theme::text_input_style);
            list = list.push(container(crate::widgets::controls::well(input, false)).padding(Padding::ZERO.bottom(ROW_GAP)));
            continue;
        }
        let row_box: Element<'_, Message> = if dragged == Some(id.as_str()) {
            container(Space::new().width(Fill).height(ROW_H)).style(theme::placeholder).into()
        } else {
            let hovered = app.hovered.as_deref() == Some(id.as_str());
            container(row_content(app, id, name, selected))
                .padding([0, 8])
                .height(ROW_H)
                .width(Fill)
                .align_y(Alignment::Center)
                .style(theme::side_row(selected, hovered))
                .into()
        };
        let mut area = mouse_area(row_box)
            .on_press(Message::Drag(DragEvent::Press(Item::Board { id: id.clone(), from_idx: i })))
            .on_release(Message::Drag(DragEvent::Release))
            .on_double_click(Message::StartEdit(Editing::BoardName { board_id: id.clone(), value: name.clone() }))
            .on_right_press(Message::Context(super::menus::Target::Board(id.clone())))
            .on_enter(Message::Hover(id.clone()))
            .on_exit(Message::Unhover(id.clone()))
            .interaction(mouse::Interaction::Pointer);
        if !app.drag.is_idle() {
            area = area.on_move(move |p| Message::Drag(DragEvent::HoverBoard { idx: i, y: p.y, height: ROW_H }));
        }
        list = list.push(container(area).padding(Padding::ZERO.bottom(ROW_GAP)));
    }
    list = list.push(gap(app.boards.len()));
    list = list.push(Space::new().height(4));
    list = list.push(button(text("+ New board").size(ts(13.0)).color(SOFT)).style(theme::button_ghost).width(Fill).on_press(Message::AddBoard));
    list = list.push(Space::new().height(Fill));
    let label = claude_pill_label(&app.mcp_status, jiff::Timestamp::now());
    let dot = if label == CONNECTED { tok().accent } else { tok().muted };
    let pill = row![container(Space::new().width(7).height(7)).style(theme::dot(dot)), text(label).size(ts(12.0))].spacing(8).align_y(Alignment::Center);
    let prefs = button(icons::ui("sliders-horizontal", 15.0, SOFT)).padding([6, 8]).style(theme::button_ghost).on_press(Message::OpenPrefs);
    let pill = button(pill).padding([6, 12]).style(theme::choice(tok().accent, label == CONNECTED)).on_press(Message::OpenConnect);
    list = list.push(row![pill, Space::new().width(Fill), prefs].align_y(Alignment::Center));
    container(list).width(WIDTH).height(Fill).padding([18, 12]).style(theme::sidebar).into()
}
