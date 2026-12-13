//! Right-click menus for cards, column headers and sidebar boards.
use super::{App, ColorTarget, Editing, IconTarget, Message};
use crate::icons;
use crate::theme::{self, tok, resolve, ts};
use iced::widget::{Space, button, column, container, mouse_area, pin, row, stack, text};
use iced::{Alignment, Element, Fill, Point, Size};

pub const WIDTH: f32 = 210.0;

/// What was right-clicked.
#[derive(Debug, Clone, PartialEq)]
pub enum Target {
    Card(String),
    Column(String),
    Board(String),
}

/// One menu row; `msg` is `None` when the item is disabled.
pub struct Item {
    pub label: String,
    pub icon: &'static str,
    pub msg: Option<Message>,
    pub danger: bool,
}

fn item(label: impl Into<String>, icon: &'static str, msg: Option<Message>) -> Item {
    Item { label: label.into(), icon, msg, danger: false }
}

fn danger(label: &str, icon: &'static str, msg: Option<Message>) -> Item {
    Item { danger: true, ..item(label, icon, msg) }
}

/// The menu for a target; empty if the target no longer exists.
pub fn items(app: &App, t: &Target) -> Vec<Item> {
    let Some(b) = app.ctx.as_ref().map(|c| &c.board) else { return Vec::new() };
    match t {
        Target::Card(id) => {
            let Some((ci, _)) = b.find_card(id) else { return Vec::new() };
            let mut v = vec![item("Open", "square-pen", Some(Message::OpenCard(id.clone())))];
            for (_, col) in b.columns.iter().enumerate().filter(|(i, _)| *i != ci) {
                v.push(item(format!("Move to {}", col.name), "arrow-right", Some(Message::MoveCardTo(id.clone(), col.id.clone()))));
            }
            v.push(item("Archive", "archive", Some(Message::ArchiveCard(id.clone()))));
            v.push(danger("Delete", "trash-2", Some(Message::DeleteCard(id.clone()))));
            v
        }
        Target::Column(id) => {
            let Some(col) = b.columns.iter().find(|c| c.id == *id) else { return Vec::new() };
            let empty = col.cards.is_empty();
            vec![
                item("Rename", "pencil", Some(Message::StartEdit(Editing::ColumnName { column_id: id.clone(), value: col.name.clone() }))),
                item("Color…", "palette", Some(Message::OpenColorPicker(ColorTarget::Column(id.clone())))),
                item("Icon…", "image-plus", Some(Message::OpenIconPicker(IconTarget::Column(id.clone())))),
                item("WIP limit…", "gauge", Some(Message::ColumnMenu(Some(id.clone())))),
                item("Archive all cards", "archive", (!empty).then(|| Message::ArchiveColumn(id.clone()))),
                danger("Delete column", "trash-2", empty.then(|| Message::DeleteColumn(id.clone()))),
            ]
        }
        Target::Board(id) => {
            let Some((_, name)) = app.boards.iter().find(|(b, _)| b == id) else { return Vec::new() };
            vec![
                item("Rename", "pencil", Some(Message::StartEdit(Editing::BoardName { board_id: id.clone(), value: name.clone() }))),
                item("Icon…", "image-plus", Some(Message::OpenIconPicker(IconTarget::Board(id.clone())))),
                danger("Delete board", "trash-2", Some(Message::DeleteBoard(id.clone()))),
            ]
        }
    }
}

/// Rows are text plus padding; borders and the menu's own padding come on top.
pub fn height(rows: usize) -> f32 {
    rows as f32 * (ts(13.0) * 1.3 + 11.0) + 10.0
}

/// Where a menu of `rows` opened at `at` goes so it stays inside the window.
pub fn place(at: Point, rows: usize, window: Size) -> Point {
    Point::new(at.x.min(window.width - WIDTH).max(0.0), at.y.min(window.height - height(rows)).max(0.0))
}

/// The open menu at `at`, over a click-catcher that closes it.
pub fn view<'a>(app: &'a App, t: &Target, at: Point) -> Element<'a, Message> {
    let mut list = column![].spacing(1);
    let items = items(app, t);
    let at = place(at, items.len(), app.size);
    for it in items {
        let color = match (&it.msg, it.danger) {
            (None, _) => tok().muted,
            (Some(_), true) => resolve("red"),
            (Some(_), false) => tok().text,
        };
        let content = row![icons::ui(it.icon, 13.0, color), text(it.label).size(ts(13.0)).color(color)].spacing(9).align_y(Alignment::Center);
        list = list.push(button(content).width(Fill).padding([5, 10]).style(theme::button_ghost).on_press_maybe(it.msg.map(|m| Message::ContextAction(Box::new(m)))));
    }
    let menu = container(list).padding(4).width(WIDTH).style(theme::lifted);
    let catcher = mouse_area(Space::new().width(Fill).height(Fill)).on_press(Message::Context(None)).on_right_press(Message::Context(None));
    stack![catcher, pin(menu).x(at.x).y(at.y)].into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::tests::{add_card, board, test_app};
    use crate::app::{Editing, Message, Modal};

    fn enabled(app: &App, t: &Target, label: &str) -> bool {
        items(app, t).into_iter().find(|i| i.label == label).unwrap_or_else(|| panic!("no item {label}")).msg.is_some()
    }

    fn pick(app: &mut App, t: Target, label: &str) {
        let _ = app.update(Message::Context(Some(t.clone())));
        assert!(app.context.is_some());
        let _ = app.view();
        let msg = items(app, &t).into_iter().find(|i| i.label == label).unwrap().msg.unwrap();
        let _ = app.update(Message::ContextAction(Box::new(msg)));
        assert!(app.context.is_none());
    }

    #[test]
    fn card_menu_moves_card() {
        let (_d, mut app) = test_app();
        let id = add_card(&mut app, 0, "a");
        let to = board(&app).columns[1].name.clone();
        pick(&mut app, Target::Card(id.clone()), &format!("Move to {to}"));
        assert!(board(&app).columns[0].cards.is_empty());
        assert_eq!(board(&app).columns[1].cards.last().unwrap().id, id);
        assert!(items(&app, &Target::Card(id)).iter().all(|i| i.label != format!("Move to {to}")), "no move to its own column");
    }

    #[test]
    fn card_menu_archive_and_open() {
        let (_d, mut app) = test_app();
        let id = add_card(&mut app, 0, "a");
        pick(&mut app, Target::Card(id.clone()), "Open");
        assert!(matches!(app.modal, Modal::CardEditor(_)));
        let _ = app.update(Message::CloseModal);
        pick(&mut app, Target::Card(id), "Archive");
        assert!(board(&app).columns[0].cards.is_empty());
        assert!(app.toasts.items.last().unwrap().undo.is_some());
    }

    #[test]
    fn column_menu_enables_by_card_count() {
        let (_d, mut app) = test_app();
        let col = Target::Column(board(&app).columns[0].id.clone());
        assert!(enabled(&app, &col, "Delete column") && !enabled(&app, &col, "Archive all cards"));
        add_card(&mut app, 0, "a");
        assert!(!enabled(&app, &col, "Delete column") && enabled(&app, &col, "Archive all cards"));
        pick(&mut app, col, "Rename");
        assert!(matches!(app.editing, Editing::ColumnName { .. }));
    }

    #[test]
    fn board_menu_rename() {
        let (_d, mut app) = test_app();
        let id = app.current.clone().unwrap();
        pick(&mut app, Target::Board(id), "Rename");
        assert!(matches!(app.editing, Editing::BoardName { .. }));
    }

    #[test]
    fn escape_and_modal_close_or_block_menu() {
        let (_d, mut app) = test_app();
        let id = add_card(&mut app, 0, "a");
        let _ = app.update(Message::Context(Some(Target::Card(id.clone()))));
        let _ = app.update(Message::Key(crate::app::keys::Action::Escape));
        assert!(app.context.is_none());
        app.open_card(id.clone());
        let _ = app.update(Message::Context(Some(Target::Card(id))));
        assert!(app.context.is_none(), "no menu over a dialog");
    }
}
