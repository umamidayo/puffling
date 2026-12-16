//! Undo and redo from the activity log. Each undo applies one entry's inverse and is itself logged,
//! so undoing an undo is a redo, and the history survives restarts.
use crate::activity::{self, ActivityEntry};
use crate::model::Author;
use crate::ops::Op;
use crate::storage::Lock;
use crate::store::{RootEntry, RootOp, Store, StoreError, UndoMeta};
use std::collections::{HashMap, HashSet};

/// Ids of entries that are currently undone (an un-undone entry points at them).
fn undone_ids<O>(entries: &[ActivityEntry<O>]) -> HashSet<String> {
    let mut undone = HashSet::new();
    for e in entries.iter().rev() {
        if !undone.contains(&e.id)
            && let Some(t) = &e.undoes
        {
            undone.insert(t.clone());
        }
    }
    undone
}

/// Whether each entry has a "do" effect: a normal change or a redo (as opposed to an undo).
fn do_flags<O>(entries: &[ActivityEntry<O>]) -> HashMap<String, bool> {
    let mut flags = HashMap::new();
    for e in entries {
        // An undo whose target was trimmed away is treated as an undo of a normal change.
        let is_do = e.undoes.as_ref().is_none_or(|t| !flags.get(t).copied().unwrap_or(true));
        flags.insert(e.id.clone(), is_do);
    }
    flags
}

/// The same for going back with Ctrl+Z: taking back what someone else did is a change of one's own.
fn own_flags<O>(entries: &[ActivityEntry<O>]) -> HashMap<String, bool> {
    let mut flags: HashMap<String, (bool, &Option<String>)> = HashMap::new();
    for e in entries {
        let is_do = e.undoes.as_ref().is_none_or(|t| flags.get(t).is_some_and(|(is_do, who)| !is_do || *who != &e.who));
        flags.insert(e.id.clone(), (is_do, &e.who));
    }
    flags.into_iter().map(|(id, f)| (id, f.0)).collect()
}

pub(crate) fn base_text(text: &str) -> &str {
    text.strip_prefix("Undid: ").or_else(|| text.strip_prefix("Redid: ")).unwrap_or(text)
}

/// What taking back the entry with this text is called.
pub(crate) fn undo_text(text: &str) -> String {
    let verb = if text.starts_with("Undid: ") { "Redid" } else { "Undid" };
    format!("{verb}: {}", base_text(text))
}

/// Which entry to reverse when the user asks to undo `entry_id`, and the new entry's text.
/// Undo links form a chain (change → undo → redo → …); reversing always acts on its newest
/// member, so undoing a change that was undone and redone reverses the redo.
fn check<'a, O>(entries: &'a [ActivityEntry<O>], entry_id: &str) -> Result<(&'a ActivityEntry<O>, String), StoreError> {
    let entry = entries.iter().find(|e| e.id == entry_id).ok_or_else(|| StoreError::NotUndoable(entry_id.into()))?;
    let mut head = entry;
    while let Some(next) = entries.iter().rev().find(|e| e.undoes.as_deref() == Some(&head.id)) {
        head = next;
    }
    let flags = do_flags(entries);
    // The request reverses `entry`'s effect; that effect is live only if the head has the same direction.
    if flags[&head.id] != flags[&entry.id] {
        return Err(StoreError::AlreadyUndone(entry_id.into()));
    }
    if head.inverse.is_none() {
        return Err(StoreError::NotUndoable(entry_id.into()));
    }
    let verb = if flags[&head.id] { "Undid" } else { "Redid" };
    Ok((head, format!("{verb}: {}", base_text(&head.text))))
}

/// Whether `Store::undo(entry_id)` would act (the entry exists, isn't already undone, and has an inverse).
/// Ids of every entry `can_undo` accepts, in one pass over the log (the panel asks for all of them).
pub fn undoable_ids<O>(entries: &[ActivityEntry<O>]) -> HashSet<String> {
    let flags = do_flags(entries);
    // The latest entry undoing each id, like `check`'s reverse search.
    let mut undoer: HashMap<&str, &ActivityEntry<O>> = HashMap::new();
    for e in entries {
        if let Some(t) = &e.undoes {
            undoer.insert(t.as_str(), e);
        }
    }
    entries
        .iter()
        .filter(|entry| {
            let mut head = *entry;
            while let Some(next) = undoer.get(head.id.as_str()) {
                head = next;
            }
            flags[&head.id] == flags[&entry.id] && head.inverse.is_some()
        })
        .map(|e| e.id.clone())
        .collect()
}

pub fn can_undo<O>(entries: &[ActivityEntry<O>], entry_id: &str) -> bool {
    check(entries, entry_id).is_ok()
}

fn last_undoable_in<O: Clone>(entries: &[ActivityEntry<O>], mine: impl Fn(&ActivityEntry<O>) -> bool) -> Option<ActivityEntry<O>> {
    let (undone, flags) = (undone_ids(entries), own_flags(entries));
    entries.iter().rev()
        .find(|e| mine(e) && e.inverse.is_some() && flags[&e.id] && !undone.contains(&e.id))
        .cloned()
}

fn last_redoable_in<O: Clone>(entries: &[ActivityEntry<O>], mine: impl Fn(&ActivityEntry<O>) -> bool) -> Option<ActivityEntry<O>> {
    let (undone, flags) = (undone_ids(entries), own_flags(entries));
    for e in entries.iter().rev().filter(|e| mine(e)) {
        // A fresh change since the last undo clears redo.
        if e.undoes.is_none() || entries.iter().any(|t| Some(&t.id) == e.undoes.as_ref() && t.who != e.who) {
            return None;
        }
        if !flags[&e.id] && !undone.contains(&e.id) {
            return Some(e.clone());
        }
    }
    None
}

/// Whether `op` brings a card onto the board: undoing that isn't a change to the card, it removes it.
fn adds_card(op: &Op) -> bool {
    match op {
        Op::AddCard { .. } | Op::RestoreCard { .. } => true,
        Op::Batch { ops } => ops.iter().any(adds_card),
        _ => false,
    }
}

/// `by`'s changes, on one card only when given. `me`: whose they are, on shared boards.
fn mine<'a>(me: Option<String>, by: Author, card: Option<&'a str>) -> impl Fn(&ActivityEntry) -> bool + 'a {
    move |e| e.by == by && e.who == me && card.is_none_or(|c| e.card_id.as_deref() == Some(c) && !adds_card(&e.op))
}

impl Store {
    /// Undo one entry by applying its inverse. Later, unrelated changes are kept.
    pub fn undo(&self, board_id: &str, entry_id: &str) -> Result<ActivityEntry, StoreError> {
        self.load_board(board_id)?;
        if let Some(cloud) = &self.cloud {
            let entries = cloud.activity(board_id)?;
            let (target, text) = check(&entries, entry_id)?;
            return cloud.undo(board_id, &target.id, text, self.by(), self.write_id());
        }
        let _lock = Lock::acquire(&self.board_lock(board_id))?;
        let entries = activity::read(&self.activity_path(board_id))?;
        let (target, text) = check(&entries, entry_id)?;
        if !crate::ops::still_current(&self.load_board(board_id)?, &target.op) {
            return Err(StoreError::ChangedSince(base_text(&target.text).into()));
        }
        let inverse = target.inverse.clone().expect("checked");
        self.commit(board_id, inverse, Some(UndoMeta { undoes: target.id.clone(), text }))
    }

    /// The change Ctrl+Z would undo: `by`'s newest change (or redo) that isn't undone. With `card`, only changes to that card.
    pub fn last_undoable(&self, board_id: &str, by: Author, card: Option<&str>) -> Result<Option<ActivityEntry>, StoreError> {
        Ok(last_undoable_in(&self.activity(board_id)?, mine(self.me()?, by, card)))
    }

    /// The undo Ctrl+Shift+Z would redo, unless `by` made a new change since.
    pub fn last_redoable(&self, board_id: &str, by: Author, card: Option<&str>) -> Result<Option<ActivityEntry>, StoreError> {
        Ok(last_redoable_in(&self.activity(board_id)?, mine(self.me()?, by, card)))
    }

    /// Undo a board-list change (create, delete, move).
    pub fn undo_root(&self, entry_id: &str) -> Result<RootEntry, StoreError> {
        let _lock = Lock::acquire(&self.root_lock())?;
        let entries = activity::read_as::<RootOp>(&self.root_activity_path())?;
        let (target, text) = check(&entries, entry_id)?;
        let (op, inv) = self.apply_root(target.inverse.as_ref().expect("checked"))?;
        self.log_root_undo(op, inv, text, target.id.clone())
    }
}

#[cfg(test)]
mod tests {
    use crate::model::{Author, Card};
    use crate::ops::{CardPatch, Op, OpError};
    use crate::presets::Preset;
    use crate::store::{Store, StoreError};
    use tempfile::TempDir;

    fn card(id: &str) -> Card {
        let mut c = Card::new(id, jiff::Timestamp::now());
        c.id = id.into();
        c
    }

    /// Software board with cards `a`, `b` in To Do, written by `by`.
    fn setup_as(by: Author) -> (TempDir, Store, String, Vec<String>) {
        let d = tempfile::tempdir().unwrap();
        let s = Store::open(d.path().into(), by).unwrap();
        let b = s.create_board("Proj", Preset::Software).unwrap();
        let cols: Vec<String> = s.load_board(&b).unwrap().board.columns.iter().map(|c| c.id.clone()).collect();
        for (i, id) in ["a", "b"].iter().enumerate() {
            s.execute(&b, Op::AddCard { column_id: cols[0].clone(), index: i, card: card(id) }).unwrap();
        }
        (d, s, b, cols)
    }
    fn setup() -> (TempDir, Store, String, Vec<String>) {
        setup_as(Author::User)
    }

    #[test]
    fn can_undo_tracks_undone() {
        let (_d, s, b, cols) = setup();
        let e = s.execute(&b, Op::MoveCard { card_id: "a".into(), to_column: cols[1].clone(), to_index: 0 }).unwrap();
        let log = |s: &Store| crate::activity::read(&s.activity_path(&b)).unwrap();
        assert!(super::can_undo(&log(&s), &e.id));
        let u = s.undo(&b, &e.id).unwrap();
        assert!(!super::can_undo(&log(&s), &e.id));
        assert!(super::can_undo(&log(&s), &u.id));
        assert!(!super::can_undo(&log(&s), "nope"));
    }

    #[test]
    fn undoable_ids_matches_can_undo() {
        let (_d, s, b, cols) = setup();
        let e1 = s.execute(&b, Op::MoveCard { card_id: "a".into(), to_column: cols[1].clone(), to_index: 0 }).unwrap();
        let u1 = s.undo(&b, &e1.id).unwrap();
        s.undo(&b, &u1.id).unwrap(); // redo
        let e2 = s.execute(&b, Op::MoveCard { card_id: "b".into(), to_column: cols[2].clone(), to_index: 0 }).unwrap();
        s.undo(&b, &e2.id).unwrap();
        let log = crate::activity::read(&s.activity_path(&b)).unwrap();
        let want: std::collections::HashSet<String> = log.iter().filter(|e| super::can_undo(&log, &e.id)).map(|e| e.id.clone()).collect();
        assert_eq!(super::undoable_ids(&log), want);
        assert!(!want.is_empty());
    }

    #[test]
    fn undoable_ids_is_fast_on_a_full_log() {
        let (_d, s, b, cols) = setup();
        s.execute(&b, Op::MoveCard { card_id: "a".into(), to_column: cols[1].clone(), to_index: 0 }).unwrap();
        let one = crate::activity::read(&s.activity_path(&b)).unwrap().pop().unwrap();
        let log: Vec<_> = (0..5000).map(|i| crate::activity::ActivityEntry { id: format!("e{i}"), ..one.clone() }).collect();
        let t = std::time::Instant::now();
        assert_eq!(super::undoable_ids(&log).len(), 5000);
        assert!(t.elapsed() < std::time::Duration::from_secs(2), "{:?}", t.elapsed());
    }

    #[test]
    fn claude_change_undone_by_user_after_restart() {
        let (d, claude, b, cols) = setup_as(Author::Claude);
        let e = claude.execute(&b, Op::MoveCard { card_id: "a".into(), to_column: cols[2].clone(), to_index: 0 }).unwrap();
        drop(claude);
        let user = Store::open(d.path().into(), Author::User).unwrap(); // "restart"
        user.undo(&b, &e.id).unwrap();
        assert_eq!(user.load_board(&b).unwrap().board.find_card("a").unwrap().0, 0);
    }

    #[test]
    fn undo_keeps_unrelated_later_change() {
        let (_d, s, b, cols) = setup();
        let e1 = s.execute(&b, Op::MoveCard { card_id: "a".into(), to_column: cols[1].clone(), to_index: 0 }).unwrap();
        s.execute(&b, Op::UpdateCard { card_id: "b".into(), patch: CardPatch { title: Some("B!".into()), ..Default::default() } }).unwrap();
        s.undo(&b, &e1.id).unwrap();
        let ctx = s.load_board(&b).unwrap();
        assert_eq!(ctx.board.find_card("a").unwrap().0, 0);
        assert_eq!(ctx.board.columns[0].cards.iter().find(|c| c.id == "b").unwrap().title, "B!");
    }

    #[test]
    fn undo_move_when_column_gone_goes_to_first_column() {
        let (_d, s, b, cols) = setup();
        s.execute(&b, Op::MoveCard { card_id: "a".into(), to_column: cols[1].clone(), to_index: 0 }).unwrap();
        let e = s.execute(&b, Op::MoveCard { card_id: "a".into(), to_column: cols[2].clone(), to_index: 0 }).unwrap();
        s.execute(&b, Op::RemoveColumn { column_id: cols[1].clone() }).unwrap();
        s.undo(&b, &e.id).unwrap();
        assert_eq!(s.load_board(&b).unwrap().board.find_card("a").unwrap().0, 0);
    }

    #[test]
    fn undo_update_on_deleted_card_is_gone_error() {
        let (_d, s, b, _) = setup();
        let e = s.execute(&b, Op::UpdateCard { card_id: "a".into(), patch: CardPatch { title: Some("x".into()), ..Default::default() } }).unwrap();
        s.execute(&b, Op::RemoveCard { card_id: "a".into() }).unwrap();
        assert!(matches!(s.undo(&b, &e.id), Err(StoreError::Op(OpError::CardNotFound(_)))));
    }

    #[test]
    fn undo_twice_is_already_undone_error() {
        let (_d, s, b, cols) = setup();
        let e = s.execute(&b, Op::MoveCard { card_id: "a".into(), to_column: cols[1].clone(), to_index: 0 }).unwrap();
        s.undo(&b, &e.id).unwrap();
        assert!(matches!(s.undo(&b, &e.id), Err(StoreError::AlreadyUndone(_))));
    }

    #[test]
    fn ctrl_z_then_ctrl_shift_z() {
        let (_d, s, b, cols) = setup();
        s.execute(&b, Op::MoveCard { card_id: "a".into(), to_column: cols[1].clone(), to_index: 0 }).unwrap();
        let last = s.last_undoable(&b, Author::User, None).unwrap().unwrap();
        let u = s.undo(&b, &last.id).unwrap();
        assert!(u.text.starts_with("Undid: Moved"), "{}", u.text);
        let r = s.last_redoable(&b, Author::User, None).unwrap().unwrap();
        assert_eq!(r.id, u.id);
        let rr = s.undo(&b, &r.id).unwrap();
        assert!(rr.text.starts_with("Redid: Moved"), "{}", rr.text);
        assert_eq!(s.load_board(&b).unwrap().board.find_card("a").unwrap().0, 1);
        // after a redo, Ctrl+Z again undoes the same move
        let again = s.last_undoable(&b, Author::User, None).unwrap().unwrap();
        assert_eq!(again.id, rr.id);
    }

    #[test]
    fn ctrl_z_skips_claude_changes() {
        let (d, s, b, cols) = setup();
        let mine = s.execute(&b, Op::MoveCard { card_id: "a".into(), to_column: cols[1].clone(), to_index: 0 }).unwrap();
        let claude = Store::open(d.path().into(), Author::Claude).unwrap();
        claude.execute(&b, Op::MoveCard { card_id: "b".into(), to_column: cols[2].clone(), to_index: 0 }).unwrap();
        assert_eq!(s.last_undoable(&b, Author::User, None).unwrap().unwrap().id, mine.id);
    }

    #[test]
    fn one_card_goes_back_through_its_own_changes_and_stops_there() {
        let (d, s, b, _) = setup();
        let rename = |s: &Store, id: &str, t: &str| s.execute(&b, Op::UpdateCard { card_id: id.into(), patch: CardPatch { title: Some(t.into()), ..Default::default() } }).unwrap();
        let first = rename(&s, "a", "a1");
        let second = rename(&s, "a", "a2");
        rename(&s, "b", "b1");
        rename(&Store::open(d.path().into(), Author::Claude).unwrap(), "b", "b2");
        let last = || s.last_undoable(&b, Author::User, Some("a")).unwrap().map(|e| e.id);
        assert_eq!(last(), Some(second.id.clone()));
        let undone = s.undo(&b, &second.id).unwrap();
        assert_eq!(s.last_redoable(&b, Author::User, Some("a")).unwrap().map(|e| e.id), Some(undone.id));
        assert_eq!(last(), Some(first.id.clone()));
        s.undo(&b, &first.id).unwrap();
        assert_eq!(last(), None, "adding the card isn't undone from inside it");
        assert!(s.last_undoable(&b, Author::User, None).unwrap().is_some());
    }

    #[test]
    fn new_change_clears_redo() {
        let (_d, s, b, cols) = setup();
        let e = s.execute(&b, Op::MoveCard { card_id: "a".into(), to_column: cols[1].clone(), to_index: 0 }).unwrap();
        s.undo(&b, &e.id).unwrap();
        s.execute(&b, Op::RenameBoard { name: "New".into() }).unwrap();
        assert!(s.last_redoable(&b, Author::User, None).unwrap().is_none());
    }

    #[test]
    fn activity_undo_of_redone_entry_keeps_ctrl_z_working() {
        let (_d, s, b, cols) = setup();
        let a = s.execute(&b, Op::MoveCard { card_id: "a".into(), to_column: cols[1].clone(), to_index: 0 }).unwrap();
        let u1 = s.undo(&b, &s.last_undoable(&b, Author::User, None).unwrap().unwrap().id).unwrap();
        assert_eq!(u1.undoes.as_deref(), Some(&*a.id));
        s.undo(&b, &s.last_redoable(&b, Author::User, None).unwrap().unwrap().id).unwrap(); // redo
        s.undo(&b, &a.id).unwrap(); // Activity panel: undo the original entry
        assert_eq!(s.load_board(&b).unwrap().board.find_card("a").unwrap().0, 0);
        assert!(matches!(s.undo(&b, &a.id), Err(StoreError::AlreadyUndone(_))));
        // Ctrl+Z now targets the change before A (adding card b), not the stale redo
        let next = s.last_undoable(&b, Author::User, None).unwrap().unwrap();
        assert_eq!(next.kind, "add_card");
        s.undo(&b, &next.id).unwrap();
    }

    #[test]
    fn undo_refuses_when_field_changed_since() {
        let (d, s, b, _) = setup();
        let item = |t: &str, done| crate::model::ChecklistItem::new(t.into(), done);
        let claude = Store::open(d.path().into(), Author::Claude).unwrap();
        let tick = claude.execute(&b, Op::UpdateCard { card_id: "a".into(), patch: CardPatch { checklist: Some(vec![item("x", true)]), ..Default::default() } }).unwrap();
        s.execute(&b, Op::UpdateCard { card_id: "a".into(), patch: CardPatch { checklist: Some(vec![item("x", true), item("y", false)]), ..Default::default() } }).unwrap();
        assert!(matches!(s.undo(&b, &tick.id), Err(StoreError::ChangedSince(_))));
        assert_eq!(s.load_board(&b).unwrap().board.columns[0].cards[0].checklist.len(), 2);
    }

    #[test]
    fn undo_field_ok_when_other_field_changed() {
        let (_d, s, b, _) = setup();
        let t = s.execute(&b, Op::UpdateCard { card_id: "a".into(), patch: CardPatch { title: Some("T".into()), ..Default::default() } }).unwrap();
        s.execute(&b, Op::UpdateCard { card_id: "a".into(), patch: CardPatch { description: Some("D".into()), ..Default::default() } }).unwrap();
        s.undo(&b, &t.id).unwrap();
        let card = s.load_board(&b).unwrap().board.columns[0].cards[0].clone();
        assert_eq!((card.title.as_str(), card.description.as_str()), ("a", "D"));
    }

    #[test]
    fn purge_is_not_undoable() {
        let (_d, s, b, _) = setup();
        s.execute(&b, Op::ArchiveCard { card_id: "a".into() }).unwrap();
        let e = s.execute(&b, Op::PurgeArchived { card_id: "a".into() }).unwrap();
        assert!(matches!(s.undo(&b, &e.id), Err(StoreError::NotUndoable(_))));
    }

    #[test]
    fn undo_board_create_and_move() {
        let d = tempfile::tempdir().unwrap();
        let s = Store::open(d.path().into(), Author::User).unwrap();
        let a = s.create_board("A", Preset::Simple).unwrap();
        let b = s.create_board("B", Preset::Simple).unwrap();
        let moved = s.move_board(&b, 0).unwrap();
        s.undo_root(&moved.id).unwrap();
        assert_eq!(s.list_boards().unwrap().iter().map(|x| x.0.clone()).collect::<Vec<_>>(), [a.clone(), b.clone()]);
        let created = crate::activity::read_as::<crate::store::RootOp>(&s.root_activity_path()).unwrap()
            .into_iter().find(|e| e.op == crate::store::RootOp::CreateBoard { id: b.clone() }).unwrap();
        s.undo_root(&created.id).unwrap(); // sends B to the Recycle Bin
        assert_eq!(s.list_boards().unwrap().iter().map(|x| x.0.clone()).collect::<Vec<_>>(), [a]);
        assert!(!s.board_dir(&b).exists());
    }

    #[test]
    #[ignore = "uses the real Recycle Bin; run by hand"]
    fn undo_board_delete_restores_from_bin() {
        let d = tempfile::tempdir().unwrap();
        let s = Store::open(d.path().into(), Author::User).unwrap();
        let b = s.create_board("Bin test", Preset::Simple).unwrap();
        let del = s.delete_board(&b).unwrap();
        assert!(s.list_boards().unwrap().is_empty());
        s.undo_root(&del.id).unwrap();
        assert_eq!(s.list_boards().unwrap(), vec![(b, "Bin test".to_string())]);
    }
}
