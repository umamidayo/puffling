//! Priority/type/tag entries, settings, layout and board ops.
use super::{BoardCtx, CardPatch, Op, OpError, check_color};
use crate::model::{Card, Entry, EntryKind, Layout, Settings};

fn entry_idx(ctx: &BoardCtx, kind: EntryKind, id: &str) -> Result<usize, OpError> {
    ctx.board.settings.list(kind).iter().position(|e| e.id == id).ok_or_else(|| OpError::EntryNotFound(id.into()))
}

fn uses(card: &Card, kind: EntryKind, id: &str) -> bool {
    match kind {
        EntryKind::Priority => card.priority.as_deref() == Some(id),
        EntryKind::Type => card.card_type.as_deref() == Some(id),
        EntryKind::Tag => card.tags.iter().any(|t| t == id),
    }
}

fn set_ref(card: &mut Card, kind: EntryKind, id: &str) {
    match kind {
        EntryKind::Priority => card.priority = Some(id.into()),
        EntryKind::Type => card.card_type = Some(id.into()),
        EntryKind::Tag if !card.tags.iter().any(|t| t == id) => card.tags.push(id.into()),
        EntryKind::Tag => {}
    }
}

fn clear_ref(card: &mut Card, kind: EntryKind, id: &str) {
    match kind {
        EntryKind::Priority => card.priority = None,
        EntryKind::Type => card.card_type = None,
        EntryKind::Tag => card.tags.retain(|t| t != id),
    }
}

// Archived cards keep their references; a dangling id simply shows as nothing.
fn board_cards(ctx: &mut BoardCtx) -> impl Iterator<Item = &mut Card> {
    ctx.board.columns.iter_mut().flat_map(|c| c.cards.iter_mut())
}

pub(super) fn add_entry(ctx: &mut BoardCtx, kind: EntryKind, entry: &Entry, index: usize, restore_on: &[String]) -> Result<Option<Op>, OpError> {
    check_color(&entry.color)?;
    let list = ctx.board.settings.list_mut(kind);
    if list.iter().any(|e| e.id == entry.id) {
        return Err(OpError::Invalid(format!("entry {} already exists", entry.id)));
    }
    list.insert(index.min(list.len()), entry.clone());
    for card in board_cards(ctx).filter(|c| restore_on.contains(&c.id)) {
        set_ref(card, kind, &entry.id);
    }
    Ok(Some(Op::RemoveEntry { kind, entry_id: entry.id.clone() }))
}

pub(super) fn remove_entry(ctx: &mut BoardCtx, kind: EntryKind, id: &str) -> Result<Option<Op>, OpError> {
    let index = entry_idx(ctx, kind, id)?;
    let entry = ctx.board.settings.list_mut(kind).remove(index);
    let mut restore_on = Vec::new();
    for card in board_cards(ctx).filter(|c| uses(c, kind, id)) {
        clear_ref(card, kind, id);
        restore_on.push(card.id.clone());
    }
    Ok(Some(Op::AddEntry { kind, entry, index, restore_on }))
}

pub(super) fn update_entry(ctx: &mut BoardCtx, kind: EntryKind, id: &str, name: &Option<String>, color: &Option<String>, icon: &Option<Option<String>>) -> Result<Option<Op>, OpError> {
    if let Some(c) = color {
        check_color(c)?;
    }
    let i = entry_idx(ctx, kind, id)?;
    let e = &mut ctx.board.settings.list_mut(kind)[i];
    let name = name.as_ref().map(|v| std::mem::replace(&mut e.name, v.clone()));
    let color = color.as_ref().map(|v| std::mem::replace(&mut e.color, v.clone()));
    let icon = icon.as_ref().map(|v| std::mem::replace(&mut e.icon, v.clone()));
    Ok(Some(Op::UpdateEntry { kind, entry_id: id.into(), name, color, icon }))
}

pub(super) fn move_entry(ctx: &mut BoardCtx, kind: EntryKind, id: &str, to: usize) -> Result<Option<Op>, OpError> {
    let from = entry_idx(ctx, kind, id)?;
    let list = ctx.board.settings.list_mut(kind);
    let e = list.remove(from);
    list.insert(to.min(list.len()), e);
    Ok(Some(Op::MoveEntry { kind, entry_id: id.into(), to_index: from }))
}

pub(super) fn set_settings(ctx: &mut BoardCtx, settings: &Settings) -> Result<Option<Op>, OpError> {
    for kind in [EntryKind::Priority, EntryKind::Type, EntryKind::Tag] {
        for e in settings.list(kind) {
            check_color(&e.color)?;
        }
    }
    let old = std::mem::replace(&mut ctx.board.settings, settings.clone());
    let known = |kind: EntryKind, id: &str| settings.list(kind).iter().any(|e| e.id == id);
    let mut inverse = vec![Op::SetSettings { settings: old }];
    for card in board_cards(ctx) {
        let mut patch = CardPatch::default();
        if card.priority.as_deref().is_some_and(|p| !known(EntryKind::Priority, p)) {
            patch.priority = Some(card.priority.take());
        }
        if card.card_type.as_deref().is_some_and(|t| !known(EntryKind::Type, t)) {
            patch.card_type = Some(card.card_type.take());
        }
        if card.tags.iter().any(|t| !known(EntryKind::Tag, t)) {
            patch.tags = Some(card.tags.clone());
            card.tags.retain(|t| known(EntryKind::Tag, t));
        }
        if patch != CardPatch::default() {
            inverse.push(Op::UpdateCard { card_id: card.id.clone(), patch });
        }
    }
    Ok(Some(Op::Batch { ops: inverse }))
}

pub(super) fn set_layout(ctx: &mut BoardCtx, layout: Layout) -> Result<Option<Op>, OpError> {
    if !(2..=6).contains(&layout.per_row) {
        return Err(OpError::Invalid(format!("columns per row must be 2–6, got {}", layout.per_row)));
    }
    let old = std::mem::replace(&mut ctx.board.layout, layout);
    Ok(Some(Op::SetLayout { layout: old }))
}

pub(super) fn rename_board(ctx: &mut BoardCtx, name: &str) -> Result<Option<Op>, OpError> {
    if name.trim().is_empty() {
        return Err(OpError::Invalid("board name can't be empty".into()));
    }
    let old = std::mem::replace(&mut ctx.board.name, name.into());
    Ok(Some(Op::RenameBoard { name: old }))
}

#[cfg(test)]
mod tests {
    use crate::model::{Author, Comment, EntryKind, Layout};
    use crate::ops::test_util::{ctx, now};
    use crate::ops::*;
    use crate::presets::Preset;

    #[test]
    fn archive_restore_round_trip_to_original_column() {
        let mut c = ctx();
        let doing = c.board.columns[1].id.clone();
        apply(&mut c, &Op::MoveCard { card_id: "a".into(), to_column: doing.clone(), to_index: 0 }, Author::User, now()).unwrap();
        let inv = apply(&mut c, &Op::ArchiveCard { card_id: "a".into() }, Author::Claude, now()).unwrap().unwrap();
        assert_eq!(c.archive[0].from_column_id, doing);
        assert!(c.board.find_card("a").is_none());
        apply(&mut c, &inv, Author::User, now()).unwrap();
        assert_eq!(c.board.find_card("a").unwrap().0, 1);
        assert!(c.archive.is_empty());
    }

    #[test]
    fn restore_when_column_gone_goes_to_first() {
        let mut c = ctx();
        let done = c.board.columns[2].id.clone();
        apply(&mut c, &Op::MoveCard { card_id: "a".into(), to_column: done.clone(), to_index: 0 }, Author::User, now()).unwrap();
        apply(&mut c, &Op::ArchiveCard { card_id: "a".into() }, Author::User, now()).unwrap();
        apply(&mut c, &Op::RemoveColumn { column_id: done }, Author::User, now()).unwrap();
        apply(&mut c, &Op::RestoreCard { card_id: "a".into(), to_column: None, to_index: None }, Author::User, now()).unwrap();
        assert_eq!(c.board.find_card("a").unwrap().0, 0);
    }

    #[test]
    fn purge_has_no_inverse() {
        let mut c = ctx();
        apply(&mut c, &Op::ArchiveCard { card_id: "a".into() }, Author::User, now()).unwrap();
        assert!(apply(&mut c, &Op::PurgeArchived { card_id: "a".into() }, Author::User, now()).unwrap().is_none());
        assert!(c.archive.is_empty());
    }

    #[test]
    fn removing_used_priority_clears_cards_and_undo_restores() {
        let mut c = ctx();
        let p = c.board.settings.priorities[1].id.clone();
        apply(&mut c, &Op::UpdateCard { card_id: "a".into(), patch: CardPatch { priority: Some(Some(p.clone())), ..Default::default() } }, Author::User, now()).unwrap();
        let inv = apply(&mut c, &Op::RemoveEntry { kind: EntryKind::Priority, entry_id: p.clone() }, Author::User, now()).unwrap().unwrap();
        assert_eq!(c.board.columns[0].cards[0].priority, None);
        apply(&mut c, &inv, Author::User, now()).unwrap();
        assert_eq!(c.board.columns[0].cards[0].priority, Some(p.clone()));
        assert_eq!(c.board.settings.priorities[1].id, p);
    }

    #[test]
    fn removing_used_tag_and_undo() {
        let mut c = ctx();
        apply(&mut c, &Op::AddEntry { kind: EntryKind::Tag, entry: crate::model::Entry { id: "t1".into(), name: "ui".into(), color: "orange".into(), icon: None }, index: 0, restore_on: vec![] }, Author::User, now()).unwrap();
        apply(&mut c, &Op::UpdateCard { card_id: "b".into(), patch: CardPatch { tags: Some(vec!["t1".into()]), ..Default::default() } }, Author::User, now()).unwrap();
        let inv = apply(&mut c, &Op::RemoveEntry { kind: EntryKind::Tag, entry_id: "t1".into() }, Author::User, now()).unwrap().unwrap();
        assert!(c.board.columns[0].cards[1].tags.is_empty());
        apply(&mut c, &inv, Author::User, now()).unwrap();
        assert_eq!(c.board.columns[0].cards[1].tags, ["t1"]);
    }

    #[test]
    fn set_settings_clears_dangling_refs_and_undo_restores() {
        let mut c = ctx();
        let t = c.board.settings.types[2].id.clone();
        apply(&mut c, &Op::UpdateCard { card_id: "b".into(), patch: CardPatch { card_type: Some(Some(t.clone())), ..Default::default() } }, Author::User, now()).unwrap();
        let inv = apply(&mut c, &Op::SetSettings { settings: Preset::Simple.settings() }, Author::User, now()).unwrap().unwrap();
        assert_eq!(c.board.columns[0].cards[1].card_type, None);
        apply(&mut c, &inv, Author::User, now()).unwrap();
        assert_eq!(c.board.columns[0].cards[1].card_type, Some(t));
    }

    #[test]
    fn comment_add_and_undo() {
        let mut c = ctx();
        let cm = Comment { id: "m1".into(), author: Author::Claude, text: "```ps1\nls\n```".into(), at: now(), who: None };
        let inv = apply(&mut c, &Op::AddComment { card_id: "a".into(), comment: cm }, Author::Claude, now()).unwrap().unwrap();
        assert_eq!(c.board.columns[0].cards[0].comments.len(), 1);
        apply(&mut c, &inv, Author::User, now()).unwrap();
        assert!(c.board.columns[0].cards[0].comments.is_empty());
    }

    #[test]
    fn move_and_update_entry_with_undo() {
        let mut c = ctx();
        let low = c.board.settings.priorities[3].id.clone();
        let inv = apply(&mut c, &Op::MoveEntry { kind: EntryKind::Priority, entry_id: low.clone(), to_index: 0 }, Author::User, now()).unwrap().unwrap();
        assert_eq!(c.board.settings.priorities[0].id, low);
        apply(&mut c, &inv, Author::User, now()).unwrap();
        assert_eq!(c.board.settings.priorities[3].id, low);
        let inv = apply(&mut c, &Op::UpdateEntry { kind: EntryKind::Priority, entry_id: low.clone(), name: Some("Later".into()), color: None, icon: None }, Author::User, now()).unwrap().unwrap();
        assert_eq!(c.board.settings.priorities[3].name, "Later");
        apply(&mut c, &inv, Author::User, now()).unwrap();
        assert_eq!(c.board.settings.priorities[3].name, "Low");
    }

    #[test]
    fn layout_and_rename_with_undo() {
        let mut c = ctx();
        let wide = Layout { per_row: 4, ..Default::default() };
        let inv = apply(&mut c, &Op::SetLayout { layout: wide }, Author::User, now()).unwrap().unwrap();
        assert_eq!(c.board.layout.per_row, 4);
        apply(&mut c, &inv, Author::User, now()).unwrap();
        assert_eq!(c.board.layout, Layout::default());
        let inv = apply(&mut c, &Op::RenameBoard { name: "New".into() }, Author::User, now()).unwrap().unwrap();
        apply(&mut c, &inv, Author::User, now()).unwrap();
        assert_eq!(c.board.name, "Board");
        let inv = apply(&mut c, &Op::SetBoardIcon { icon: Some("builtin:bug".into()) }, Author::User, now()).unwrap().unwrap();
        apply(&mut c, &inv, Author::User, now()).unwrap();
        assert_eq!(c.board.icon, None);
    }

    #[test]
    fn invalid_layout_and_color_rejected() {
        let mut c = ctx();
        let bad = Layout { per_row: 9, ..Default::default() };
        assert!(matches!(apply(&mut c, &Op::SetLayout { layout: bad }, Author::User, now()), Err(OpError::Invalid(_))));
        let col = c.board.columns[0].id.clone();
        assert!(apply(&mut c, &Op::UpdateColumn { column_id: col, patch: ColumnPatch { color: Some("#12345".into()), ..Default::default() } }, Author::User, now()).is_err());
        assert!(apply(&mut c, &Op::UpdateCard { card_id: "a".into(), patch: CardPatch { color: Some(Some("mauve".into())), ..Default::default() } }, Author::User, now()).is_err());
        assert!(crate::model::is_valid_color("#a78bfa") && crate::model::is_valid_color("pink"));
        assert!(!crate::model::is_valid_color("#a78bfz"));
    }
}
