//! The board list on the left.
use super::{App, Editing, Message, board_view::EDIT_ID};
use crate::icons;
use crate::theme::{self, MIDNIGHT, SEMIBOLD, SOFT};
use iced::widget::{Space, button, column, container, mouse_area, row, text, text_input};
use iced::{Alignment, Element, Fill};

pub fn view(app: &App) -> Element<'_, Message> {
    let dir = app.store.data_dir();
    let mut list = column![text("BOARDS").size(11).font(SEMIBOLD).color(MIDNIGHT.muted)].spacing(3);
    list = list.push(Space::new().height(6));
    for (id, name) in &app.boards {
        let selected = app.current.as_deref() == Some(id.as_str());
        if let Editing::BoardName { board_id, value } = &app.editing
            && board_id == id
        {
            list = list.push(
                text_input("Board name", value)
                    .id(EDIT_ID)
                    .on_input(Message::EditChanged)
                    .on_submit(Message::CommitEdit)
                    .size(13)
                    .padding([5, 8])
                    .style(theme::text_input_style),
            );
            continue;
        }
        let icon_ref = if selected { app.ctx.as_ref().and_then(|c| c.board.icon.as_deref()) } else { None };
        let mut label = row![].spacing(8).align_y(Alignment::Center);
        label = label.push(icons::view(icon_ref, dir, 14.0, SOFT).unwrap_or_else(|| icons::ui("layout-dashboard", 14.0, SOFT)));
        label = label.push(text(name).size(13).width(Fill));
        if selected {
            label = label.push(
                button(icons::ui("trash-2", 13.0, MIDNIGHT.muted))
                    .style(theme::button_ghost)
                    .padding(2)
                    .on_press(Message::DeleteBoard(id.clone())),
            );
        }
        let row_btn = button(label).style(theme::side_row(selected)).width(Fill).padding([6, 8]).on_press(Message::SelectBoard(id.clone()));
        let rename = Message::StartEdit(Editing::BoardName { board_id: id.clone(), value: name.clone() });
        list = list.push(mouse_area(row_btn).on_double_click(rename));
    }
    list = list.push(Space::new().height(4));
    list = list.push(button(text("+ New board").size(13).color(SOFT)).style(theme::button_ghost).width(Fill).on_press(Message::AddBoard));
    container(list).width(200).height(Fill).padding([18, 12]).style(theme::sidebar).into()
}
