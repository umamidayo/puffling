//! The Activity panel: every change by you or Claude, newest first, each with Undo.
use super::panels::{Which, head};
use super::people::face;
use super::{App, BoardTab, Message};
use super::docs::editor::changed;
use crate::theme::{self, tok, SEMIBOLD, SOFT, resolve, ts};
use crate::widgets::controls::round;
use crate::widgets::scroll::scroll;
use iced::widget::{Space, button, column, container, mouse_area, rich_text, row, scrollable, span, text};
use iced::{Alignment, Element, Fill, Padding, Task, mouse};
use kanban_core::activity::ActivityEntry;
use kanban_core::model::Author;
use kanban_core::ops::lines::{Lines, edited};
use std::ops::Range;
use std::time::Instant;

/// shortcut: only the newest entries are listed; page through older ones if someone needs them.
pub const SHOWN: usize = 300;

#[derive(Debug, Clone)]
pub enum Msg {
    Toggle,
    Undo(String),
    UndoLast,
    Open(String),
    /// Shows what an edit of a page changed, or hides it.
    Look(String),
    Page(String),
}

fn msg(m: Msg) -> Message {
    Message::Activity(m)
}

/// The newest entries, newest first.
pub fn rows(app: &App) -> Vec<&ActivityEntry> {
    app.log.iter().rev().take(SHOWN).collect()
}

/// The newest entry that can be undone now: one's own or one's AI's.
pub fn last_undoable(app: &App) -> Option<&ActivityEntry> {
    rows(app).into_iter().find(|e| app.log_undoable.contains(&e.id) && e.who.as_deref() == app.me())
}

/// Ids among the shown entries that can be undone (computed once per reload, not per frame).
pub fn undoable_ids(log: &[ActivityEntry]) -> std::collections::HashSet<String> {
    let shown: std::collections::HashSet<&str> = log.iter().rev().take(SHOWN).map(|e| e.id.as_str()).collect();
    kanban_core::undo::undoable_ids(log).into_iter().filter(|id| shown.contains(id.as_str())).collect()
}

impl App {
    pub(super) fn activity_msg(&mut self, m: Msg) -> Task<Message> {
        match m {
            Msg::Toggle => self.activity_open = !self.activity_open,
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
            Msg::Look(id) => {
                let was = self.activity_look.take();
                if was.is_none_or(|l| l.id != id) {
                    let e = self.log.iter().find(|e| e.id == id);
                    self.activity_look = e.and_then(|e| edited(&e.op, e.inverse.as_ref())).map(|(page, lines)| Look { id, page, lines });
                }
            }
            Msg::Page(title) => return self.update(Message::Docs(super::docs::Msg::Open(title))),
            Msg::Open(card) => {
                let Some(ctx) = &self.ctx else { return Task::none() };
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
        Task::none()
    }
}

/// The page edit that's looked at.
pub struct Look {
    id: String,
    page: String,
    lines: Vec<Lines>,
}

/// Lines that are drawn. shortcut: a longer edit is cut, until it can be drawn in parts.
const LINES: usize = 60;

/// A line cut to what's around the changed part `at`, and that part's place in it.
fn around(line: &str, at: Range<usize>) -> (String, Range<usize>) {
    const BESIDE: usize = 40;
    const MOST: usize = 600;
    let from = line[..at.start].char_indices().rev().nth(BESIDE).map_or(0, |c| c.0);
    let part: String = line[at.clone()].chars().take(MOST).collect();
    let cut = part.len() < at.len();
    let to = line[at.end..].char_indices().nth(BESIDE).map_or(line.len(), |c| at.end + c.0);
    let lead = if from > 0 { format!("…{}", &line[from..at.start]) } else { line[..at.start].into() };
    let tail = if cut { "…" } else { &line[at.end..to] };
    let here = lead.len()..lead.len() + part.len();
    (format!("{lead}{part}{tail}{}", if !cut && to < line.len() { "…" } else { "" }), here)
}

/// The changed lines, old ones red and new ones green, with what differs in them brighter.
fn changed_lines<'a>(look: &Look) -> Element<'a, Message> {
    let t = tok();
    let mut out = column![].spacing(1);
    let (mut drawn, mut all) = (0, 0);
    for l in &look.lines {
        // The lines kept only for their place aren't news.
        let same = l.old.iter().zip(&l.new).take_while(|(a, b)| a == b).count();
        let (old, new) = (&l.old[same..], &l.new[same..]);
        let tail = old.iter().rev().zip(new.iter().rev()).take_while(|(a, b)| a == b).count();
        let (old, new) = (&old[..old.len() - tail], &new[..new.len() - tail]);
        all += old.len() + new.len();
        if drawn < LINES {
            out = out.push(container(text(format!("Line {}", l.at + same + 1)).size(ts(10.0)).color(t.muted)).padding(Padding::ZERO.top(4)));
        }
        for (sign, mine, other) in [("−", old, new), ("+", new, old)] {
            let c = resolve(if sign == "+" { "green" } else { "red" });
            for (i, line) in mine.iter().enumerate().take(LINES.saturating_sub(drawn)) {
                let line = line.trim_end_matches(['\r', '\n']);
                let at = other.get(i).filter(|_| old.len() == new.len()).map_or(0..line.len(), |o| changed(o.trim_end_matches(['\r', '\n']), line));
                let whole = at.len() == line.len();
                let (words, at) = around(line, at);
                let spans: Vec<text::Span<'a, ()>> = vec![
                    span(format!("{sign} ")).color(c),
                    span(words[..at.start].to_string()).color(SOFT),
                    span(words[at.clone()].to_string()).color_maybe((!whole).then_some(c)),
                    span(words[at.end..].to_string()).color(SOFT),
                ];
                let words = rich_text(spans).size(ts(11.0)).wrapping(text::Wrapping::WordOrGlyph);
                out = out.push(container(words).width(Fill).padding([2, 6]).style(theme::fill(theme::alpha(c, 0.13), 4.0)));
                drawn += 1;
            }
        }
    }
    if all == 0 {
        out = out.push(text("No lines changed").size(ts(11.0)).color(t.muted));
    } else if drawn < all {
        out = out.push(text(format!("… and {} more lines", all - drawn)).size(ts(11.0)).color(t.muted));
    }
    let open = button(text("Open the page").size(ts(11.0))).padding([2, 8]).style(theme::button_ghost).on_press(msg(Msg::Page(look.page.clone())));
    container(out.push(open)).padding(Padding::new(8.0).top(0).left(48)).into()
}

pub fn view(app: &App, strip: bool) -> Element<'_, Message> {
    let close = round("x", "Close", Some(msg(Msg::Toggle)));
    let head = column![Space::new().height(6), head(app, Which::Activity, "activity", "Activity", strip, Some(close))];
    if strip {
        let latest = rows(app).into_iter().take(24).map(|e| face(&app.signed(e), ts(30.0)));
        return head.push(container(column(latest).spacing(8)).center_x(Fill).padding([8, 0]).height(Fill).clip(true)).into();
    }
    let undo_label = last_undoable(app).map(|e| format!("Undo: {}", e.text));
    let undo = button(text(undo_label.clone().unwrap_or_else(|| "Nothing to undo".into())).size(ts(12.0)))
        .padding([4, 10])
        .style(theme::button_ghost)
        .on_press_maybe(undo_label.map(|_| msg(Msg::UndoLast)));

    let mut list = column![].spacing(4);
    for e in rows(app) {
        let who = app.signed(e);
        let color = if e.by == Author::Claude { tok().accent } else { tok().text };
        let back = if e.who.as_deref() == app.me() { "Undo" } else { "Put back" };
        let line = column![
            row![text(who.words()).size(ts(11.0)).font(SEMIBOLD).color(color), text(super::card_editor::ago(e.at)).size(ts(11.0)).color(tok().muted)].spacing(8),
            text(&e.text).size(ts(12.0)),
        ]
        .spacing(2)
        .width(Fill);
        let mut r = row![face(&who, ts(30.0)), line].spacing(10).align_y(Alignment::Center);
        if app.log_undoable.contains(&e.id) {
            r = r.push(button(text(back).size(ts(11.0))).padding([2, 8]).style(theme::button_ghost).on_press(msg(Msg::Undo(e.id.clone()))));
        }
        let mut area = mouse_area(container(r).padding([6, 8]).width(Fill));
        if let Some(card) = &e.card_id {
            area = area.on_press(msg(Msg::Open(card.clone()))).interaction(mouse::Interaction::Pointer);
        } else if e.op.page().is_some() {
            area = area.on_press(msg(Msg::Look(e.id.clone()))).interaction(mouse::Interaction::Pointer);
        }
        list = list.push(area).push(app.activity_look.as_ref().filter(|l| l.id == e.id).map(changed_lines));
    }
    if app.log.len() > SHOWN {
        list = list.push(text("Older entries are in activity.jsonl").size(ts(11.0)).color(tok().muted));
    }
    let list = scroll(scrollable(container(list).padding(Padding::ZERO.right(10))).auto_scroll(true).height(Fill));
    head.push(column![undo, list].spacing(8).padding(Padding::new(10.0).top(4))).into()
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
    fn a_page_edit_shows_its_lines_and_is_signed() {
        let (_d, mut app) = test_app();
        let id = app.current.clone().unwrap();
        let old: String = (0..50).map(|i| format!("line {i}\n")).collect();
        app.run_op(Op::WriteDoc { title: "P".into(), text: Some(old.clone()) }).unwrap();
        let ai = claude(&app);
        ai.sign_as("codex-mcp-client");
        ai.execute(&id, Op::WriteDoc { title: "P".into(), text: Some(old.replace("line 7\n", "line seven\n")) }).unwrap();
        disk(&mut app);
        let e = rows(&app)[0].clone();
        assert!(matches!(e.op, Op::PatchDoc { .. }));
        assert_eq!(app.signed(&e).words(), "Codex");
        assert!(app.toasts.items.last().is_some_and(|t| t.ai && t.text.starts_with("Codex: ")));
        send(&mut app, Msg::Look(e.id.clone()));
        assert_eq!(app.activity_look.as_ref().unwrap().lines, [Lines { at: 7, old: vec!["line 7\n".into()], new: vec!["line seven\n".into()] }]);
        let _ = view(&app, false);
        // Undoing it keeps what came after.
        app.run_op(Op::WriteDoc { title: "P".into(), text: Some(old.replace("line 7\n", "line seven\n") + "end\n") }).unwrap();
        send(&mut app, Msg::Undo(e.id));
        assert_eq!(kanban_core::ops::docs::read_doc(&app.ctx.as_ref().unwrap().docs_dir, "P").unwrap(), old + "end\n");
    }

    #[test]
    fn a_long_line_is_cut_around_its_change() {
        let line = format!("{}éX{}", "a".repeat(100), "b".repeat(100));
        let at = line.find('X').unwrap();
        let (words, here) = around(&line, at..at + 1);
        assert_eq!(&words[here], "X");
        assert!(words.starts_with('…') && words.ends_with('…') && words.chars().count() < 90);
        assert_eq!(around("ab", 0..0), ("ab".into(), 0..0));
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
