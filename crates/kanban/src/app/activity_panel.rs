//! The Activity panel: every change by you or Claude, newest first, each with Undo.
use super::{App, BoardTab, Message};
use crate::theme::{self, tok, SEMIBOLD, SOFT, ts};
use crate::widgets::scroll::scroll;
use iced::widget::{button, column, container, mouse_area, row, scrollable, text};
use iced::{Alignment, Element, Fill, mouse};
use kanban_core::activity::ActivityEntry;
use kanban_core::model::Author;
use std::time::Instant;

pub const WIDTH: f32 = 340.0;
/// shortcut: only the newest entries are listed; page through older ones if someone needs them.
pub const SHOWN: usize = 300;

#[derive(Debug, Clone)]
pub enum Msg {
    Toggle,
    Undo(String),
    UndoLast,
    Open(String),
}

fn msg(m: Msg) -> Message {
    Message::Activity(m)
}

/// The newest entries, newest first.
pub fn rows(app: &App) -> Vec<&ActivityEntry> {
    app.log.iter().rev().take(SHOWN).collect()
}

/// The newest entry anyone can undo now.
pub fn last_undoable(app: &App) -> Option<&ActivityEntry> {
    rows(app).into_iter().find(|e| app.log_undoable.contains(&e.id))
}

/// Ids among the shown entries that can be undone (computed once per reload, not per frame).
pub fn undoable_ids(log: &[ActivityEntry]) -> std::collections::HashSet<String> {
    let shown: std::collections::HashSet<&str> = log.iter().rev().take(SHOWN).map(|e| e.id.as_str()).collect();
    kanban_core::undo::undoable_ids(log).into_iter().filter(|id| shown.contains(id.as_str())).collect()
}

impl App {
    pub(super) fn activity_msg(&mut self, m: Msg) {
        match m {
            Msg::Toggle => {
                self.activity_open = !self.activity_open;
                self.anims.set_panel(self.activity_open, Instant::now());
            }
            Msg::Undo(entry) => {
                if let Some(b) = self.current.clone() {
                    self.undo_entry(b, entry);
                }
            }
            Msg::UndoLast => {
                if let (Some(b), Some(e)) = (self.current.clone(), last_undoable(self).map(|e| e.id.clone())) {
                    self.undo_entry(b, e);
                }
            }
            Msg::Open(card) => {
                let Some(ctx) = &self.ctx else { return };
                if ctx.board.find_card(&card).is_some() {
                    self.tab = BoardTab::Board;
                    self.open_card(card);
                } else if ctx.archive.iter().any(|a| a.card.id == card) {
                    self.tab = BoardTab::Archive;
                } else {
                    self.toasts.push("That card no longer exists".into(), None, false, Instant::now());
                }
            }
        }
    }
}

/// The panel at its current (sliding) width; `None` when fully closed.
pub fn view(app: &App) -> Option<Element<'_, Message>> {
    let w = app.anims.panel_width(WIDTH, Instant::now());
    if w < 0.5 {
        return None;
    }
    let undo_label = last_undoable(app).map(|e| format!("Undo: {}", e.text));
    let undo = button(text(undo_label.clone().unwrap_or_else(|| "Nothing to undo".into())).size(ts(12.0)))
        .padding([4, 10])
        .style(theme::button_ghost)
        .on_press_maybe(undo_label.map(|_| msg(Msg::UndoLast)));
    let head = row![
        text("Activity").size(ts(15.0)).font(SEMIBOLD).width(Fill),
        button(crate::icons::ui("x", 15.0, SOFT)).padding(4).style(theme::button_ghost).on_press(msg(Msg::Toggle)),
    ]
    .align_y(Alignment::Center);

    let mut list = column![].spacing(4);
    for e in rows(app) {
        let (name, color) = match e.by {
            Author::User => ("You", tok().text),
            Author::Claude => ("Claude", tok().accent),
        };
        let line = column![
            row![text(name).size(ts(11.0)).font(SEMIBOLD).color(color), text(super::card_editor::ago(e.at)).size(ts(11.0)).color(tok().muted)].spacing(8),
            text(&e.text).size(ts(12.0)),
        ]
        .spacing(2)
        .width(Fill);
        let mut r = row![line].spacing(6).align_y(Alignment::Center);
        if app.log_undoable.contains(&e.id) {
            r = r.push(button(text("Undo").size(ts(11.0))).padding([2, 8]).style(theme::button_ghost).on_press(msg(Msg::Undo(e.id.clone()))));
        }
        let mut area = mouse_area(container(r).padding([6, 8]).width(Fill));
        if let Some(card) = &e.card_id {
            area = area.on_press(msg(Msg::Open(card.clone()))).interaction(mouse::Interaction::Pointer);
        }
        list = list.push(area);
    }
    if app.log.len() > SHOWN {
        list = list.push(text("Older entries are in activity.jsonl").size(ts(11.0)).color(tok().muted));
    }
    let body = column![head, undo, scroll(scrollable(list).auto_scroll(true).height(Fill))].spacing(10).padding([16, 14]);
    Some(container(container(body).width(WIDTH)).width(w).height(Fill).clip(true).style(theme::sidebar).into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::tests::{add_card, card_ids, test_app};
    use crate::app::{App, BoardTab, Message, Modal};
    use kanban_core::model::Author;
    use kanban_core::ops::Op;

    fn send(app: &mut App, m: Msg) {
        let _ = app.update(Message::Activity(m));
    }
    fn claude(app: &App) -> kanban_core::store::Store {
        kanban_core::store::Store::open(app.store.data_dir().to_path_buf(), Author::Claude).unwrap()
    }
    fn disk(app: &mut App) {
        let id = app.current.clone().unwrap();
        let _ = app.update(Message::Disk(vec![crate::app::watch::DiskEvent::Board(id)]));
    }

    #[test]
    fn toggle_opens_panel() {
        let (_d, mut app) = test_app();
        send(&mut app, Msg::Toggle);
        assert!(app.activity_open);
    }

    #[test]
    fn panel_lists_newest_first() {
        let (_d, mut app) = test_app();
        add_card(&mut app, 0, "first");
        add_card(&mut app, 0, "second");
        let r = rows(&app);
        assert!(r[0].text.contains("second") && r[1].text.contains("first"), "{:?}", r.iter().map(|e| &e.text).collect::<Vec<_>>());
    }

    #[test]
    fn row_undo_reverts_that_entry_only() {
        let (_d, mut app) = test_app();
        let a = add_card(&mut app, 0, "a");
        let b = add_card(&mut app, 0, "b");
        let entry = rows(&app).iter().find(|e| e.card_id.as_deref() == Some(a.as_str())).unwrap().id.clone();
        assert!(app.log_undoable.contains(&entry));
        send(&mut app, Msg::Undo(entry.clone()));
        assert_eq!(card_ids(&app, 0), [b]);
        assert!(!app.log_undoable.contains(&entry));
    }

    #[test]
    fn undo_last_uses_any_author() {
        let (_d, mut app) = test_app();
        app.anims.enabled = false;
        let a = add_card(&mut app, 0, "a");
        let id = app.current.clone().unwrap();
        let doing = crate::app::tests::board(&app).columns[1].id.clone();
        claude(&app).execute(&id, Op::MoveCard { card_id: a.clone(), to_column: doing, to_index: 0 }).unwrap();
        disk(&mut app);
        assert!(last_undoable(&app).is_some_and(|e| e.by == Author::Claude));
        send(&mut app, Msg::UndoLast);
        assert_eq!(card_ids(&app, 0), [a]);
    }

    #[test]
    fn activity_click_on_missing_card_is_harmless() {
        let (_d, mut app) = test_app();
        let a = add_card(&mut app, 0, "a");
        app.run_op(Op::RemoveCard { card_id: a.clone() }).unwrap();
        let n = app.toasts.items.len();
        send(&mut app, Msg::Open(a));
        assert!(matches!(app.modal, Modal::None));
        assert_eq!(app.toasts.items.len(), n + 1);
        assert!(app.toasts.items.last().unwrap().text.contains("no longer exists"));
    }

    #[test]
    fn click_on_archived_card_opens_archive() {
        let (_d, mut app) = test_app();
        let a = add_card(&mut app, 0, "a");
        app.run_op(Op::ArchiveCard { card_id: a.clone() }).unwrap();
        send(&mut app, Msg::Open(a));
        assert_eq!(app.tab, BoardTab::Archive);
    }

    #[test]
    fn click_opens_card() {
        let (_d, mut app) = test_app();
        let a = add_card(&mut app, 0, "a");
        send(&mut app, Msg::Open(a));
        assert!(matches!(app.modal, Modal::CardEditor(_)));
    }

    #[test]
    fn log_refreshes_after_claude_write() {
        let (_d, mut app) = test_app();
        let id = app.current.clone().unwrap();
        let col = crate::app::tests::first_col(&app);
        let card = kanban_core::model::Card::new("from claude", jiff::Timestamp::now());
        claude(&app).execute(&id, Op::AddCard { column_id: col, index: 0, card }).unwrap();
        disk(&mut app);
        assert_eq!(rows(&app)[0].by, Author::Claude);
    }
}
