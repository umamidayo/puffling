//! The Archive tab: archived cards, newest first, searchable, with Restore and Delete forever.
use super::{App, Message};
use crate::theme::{self, tok, SOFT, resolve, ts};
use super::filter_bar::clear_search;
use crate::widgets::controls::{action, nothing};
use crate::widgets::scroll::scroll;
use iced::widget::{column, container, row, scrollable, text};
use iced::{Alignment, Element, Fill, Padding};
use kanban_core::model::ArchivedCard;
use kanban_core::ops::Op;

#[derive(Debug, Clone)]
pub enum Msg {
    Restore(String),
    AskPurge(String),
    Purge(String),
    CancelPurge,
}

fn msg(m: Msg) -> Message {
    Message::Archive(m)
}

/// Archived cards matching the search text, newest first.
pub fn rows(app: &App) -> Vec<&ArchivedCard> {
    let Some(ctx) = &app.ctx else { return Vec::new() };
    let q = app.filter.text.as_deref().unwrap_or("");
    let mut out: Vec<&ArchivedCard> = ctx
        .archive
        .iter()
        .filter(|a| q.trim().is_empty() || kanban_core::search::matches(&a.card, &ctx.board.settings, &kanban_core::search::Filter { text: Some(q.into()), ..Default::default() }, jiff::ZonedDateTime::now().date()))
        .collect();
    out.sort_by_key(|a| std::cmp::Reverse(a.archived_at));
    out
}

impl App {
    pub(super) fn archive_msg(&mut self, m: Msg) {
        match m {
            Msg::Restore(card_id) => {
                self.run_op(Op::RestoreCard { card_id, to_column: None, to_index: None });
            }
            Msg::AskPurge(id) => self.purge_ask = Some(id),
            Msg::CancelPurge => self.purge_ask = None,
            Msg::Purge(card_id) => {
                self.purge_ask = None;
                self.run_op(Op::PurgeArchived { card_id });
            }
        }
    }
}

pub fn view(app: &App) -> Element<'_, Message> {
    let list = rows(app);
    if list.is_empty() {
        if app.ctx.as_ref().is_some_and(|c| c.archive.is_empty()) {
            return nothing("No archived cards", None);
        }
        return nothing("No archived cards match", Some(clear_search(app)));
    }
    let mut col = column![].spacing(6).padding(Padding::ZERO.right(18));
    for a in list {
        let id = &a.card.id;
        let actions: Element<'_, Message> = if app.purge_ask.as_deref() == Some(id.as_str()) {
            row![
                text("Delete forever? This can't be undone.").size(ts(12.0)).color(resolve("red")),
                action("trash-2", "Delete").danger().done("Deleted").on_press(msg(Msg::Purge(id.clone()))),
                action("x", "Cancel").on_press(msg(Msg::CancelPurge)),
            ]
            .spacing(8)
            .align_y(Alignment::Center)
            .into()
        } else {
            row![
                action("archive-restore", "Restore").done("Restored").on_press(msg(Msg::Restore(id.clone()))),
                action("trash-2", "Delete forever").danger().on_press(msg(Msg::AskPurge(id.clone()))),
            ]
            .spacing(4)
            .into()
        };
        let info = column![
            super::board_view::highlighted(app, &a.card.title, 14.0, theme::MEDIUM, tok().text),
            text(format!("from {} · archived {}", a.from_column_name, super::card_editor::ago(a.archived_at))).size(ts(12.0)).color(SOFT),
        ]
        .spacing(3);
        let line = crate::widgets::split::split(info, actions, 10.0);
        col = col.push(container(line).padding([11, 14]).style(|_| theme::card_style(None, false, 0.0, 0.0)));
    }
    scroll(scrollable(col).auto_scroll(true).height(Fill))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::tests::{add_card, board, card_ids, test_app};
    use crate::app::{App, BoardTab, Message};
    use kanban_core::ops::Op;

    fn send(app: &mut App, m: Msg) {
        let _ = app.update(Message::Archive(m));
    }
    fn titles(app: &App) -> Vec<String> {
        rows(app).iter().map(|a| a.card.title.clone()).collect()
    }

    #[test]
    fn archive_lists_newest_first_and_searches() {
        let (_d, mut app) = test_app();
        let a = add_card(&mut app, 0, "alpha");
        let b = add_card(&mut app, 0, "beta");
        app.run_op(Op::ArchiveCard { card_id: a }).unwrap();
        app.run_op(Op::ArchiveCard { card_id: b }).unwrap();
        let _ = app.update(Message::Tab(BoardTab::Archive));
        assert_eq!(titles(&app), ["beta", "alpha"]);
        let _ = app.update(Message::SearchChanged("alp".into()));
        assert_eq!(titles(&app), ["alpha"]);
    }

    #[test]
    fn restore_returns_to_original_column() {
        let (_d, mut app) = test_app();
        let a = add_card(&mut app, 1, "a");
        app.run_op(Op::ArchiveCard { card_id: a.clone() }).unwrap();
        send(&mut app, Msg::Restore(a.clone()));
        assert_eq!(card_ids(&app, 1), [a]);
        assert!(app.toasts.items.last().unwrap().undo.is_some());
    }

    #[test]
    fn restore_when_column_gone_goes_first() {
        let (_d, mut app) = test_app();
        let a = add_card(&mut app, 2, "a");
        app.run_op(Op::ArchiveCard { card_id: a.clone() }).unwrap();
        let gone = board(&app).columns[2].id.clone();
        app.run_op(Op::RemoveColumn { column_id: gone }).unwrap();
        send(&mut app, Msg::Restore(a.clone()));
        assert_eq!(card_ids(&app, 0), [a]);
    }

    #[test]
    fn purge_asks_then_deletes_without_undo() {
        let (_d, mut app) = test_app();
        let a = add_card(&mut app, 0, "a");
        app.run_op(Op::ArchiveCard { card_id: a.clone() }).unwrap();
        send(&mut app, Msg::AskPurge(a.clone()));
        assert_eq!(app.purge_ask.as_deref(), Some(a.as_str()));
        assert_eq!(rows(&app).len(), 1);
        send(&mut app, Msg::CancelPurge);
        assert!(app.purge_ask.is_none());
        send(&mut app, Msg::AskPurge(a.clone()));
        send(&mut app, Msg::Purge(a));
        assert!(rows(&app).is_empty());
        assert!(app.toasts.items.last().unwrap().undo.is_none());
    }

    #[test]
    fn switching_boards_returns_to_board_tab() {
        let (_d, mut app) = test_app();
        let _ = app.update(Message::Tab(BoardTab::Archive));
        crate::app::tests::new_board(&mut app);
        assert_eq!(app.tab, BoardTab::Board);
    }
}
