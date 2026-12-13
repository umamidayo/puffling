//! Card and column ops.
use super::{BoardCtx, CardPatch, ColumnPatch, Op, OpError, Stamp, check_color, swap_fields};
use crate::model::{ArchivedCard, Card, Column, Comment};
use jiff::Timestamp;

fn col_idx(ctx: &BoardCtx, id: &str) -> Result<usize, OpError> {
    ctx.board.column_index(id).ok_or_else(|| OpError::ColumnNotFound(id.into()))
}

/// The column to put a card in: the named one, or the first column if it's gone (undo tolerance).
pub(super) fn target_column(ctx: &BoardCtx, id: &str) -> Result<usize, OpError> {
    match ctx.board.column_index(id) {
        Some(i) => Ok(i),
        None if !ctx.board.columns.is_empty() => Ok(0),
        None => Err(OpError::ColumnNotFound(id.into())),
    }
}

pub(super) fn find_card(ctx: &BoardCtx, id: &str) -> Result<(usize, usize), OpError> {
    ctx.board.find_card(id).ok_or_else(|| OpError::CardNotFound(id.into()))
}

pub(super) fn card_mut<'a>(ctx: &'a mut BoardCtx, id: &str) -> Result<&'a mut Card, OpError> {
    let (ci, ki) = find_card(ctx, id)?;
    Ok(&mut ctx.board.columns[ci].cards[ki])
}

pub(super) fn add_column(ctx: &mut BoardCtx, column: &Column, index: usize) -> Result<Option<Op>, OpError> {
    if ctx.board.column_index(&column.id).is_some() {
        return Err(OpError::Invalid(format!("column {} already exists", column.id)));
    }
    check_color(&column.color)?;
    let i = index.min(ctx.board.columns.len());
    ctx.board.columns.insert(i, column.clone());
    Ok(Some(Op::RemoveColumn { column_id: column.id.clone() }))
}

pub(super) fn remove_column(ctx: &mut BoardCtx, id: &str) -> Result<Option<Op>, OpError> {
    let i = col_idx(ctx, id)?;
    if !ctx.board.columns[i].cards.is_empty() {
        return Err(OpError::ColumnNotEmpty(id.into()));
    }
    let column = ctx.board.columns.remove(i);
    Ok(Some(Op::AddColumn { column, index: i }))
}

pub(super) fn update_column(ctx: &mut BoardCtx, id: &str, patch: &ColumnPatch) -> Result<Option<Op>, OpError> {
    if let Some(c) = &patch.color {
        check_color(c)?;
    }
    let i = col_idx(ctx, id)?;
    let col = &mut ctx.board.columns[i];
    let mut inv = ColumnPatch::default();
    swap_fields!(inv, patch, col, name, color, icon, wip_limit);
    Ok(Some(Op::UpdateColumn { column_id: id.into(), patch: inv }))
}

pub(super) fn move_column(ctx: &mut BoardCtx, id: &str, to: usize) -> Result<Option<Op>, OpError> {
    let from = col_idx(ctx, id)?;
    let col = ctx.board.columns.remove(from);
    ctx.board.columns.insert(to.min(ctx.board.columns.len()), col);
    Ok(Some(Op::MoveColumn { column_id: id.into(), to_index: from }))
}

fn moved(card: &mut Card, stamp: &Stamp) {
    (card.last_moved_by, card.last_moved_who) = (stamp.by, stamp.who.map(Into::into));
}

pub(super) fn add_card(ctx: &mut BoardCtx, column_id: &str, index: usize, card: &Card, stamp: &Stamp) -> Result<Option<Op>, OpError> {
    if ctx.board.find_card(&card.id).is_some() {
        return Err(OpError::Invalid(format!("card {} already exists", card.id)));
    }
    let ci = target_column(ctx, column_id)?;
    let cards = &mut ctx.board.columns[ci].cards;
    let mut card = card.clone();
    moved(&mut card, stamp);
    cards.insert(index.min(cards.len()), card.clone());
    Ok(Some(Op::RemoveCard { card_id: card.id }))
}

pub(super) fn remove_card(ctx: &mut BoardCtx, id: &str) -> Result<Option<Op>, OpError> {
    let (ci, ki) = find_card(ctx, id)?;
    let card = ctx.board.columns[ci].cards.remove(ki);
    Ok(Some(Op::AddCard { column_id: ctx.board.columns[ci].id.clone(), index: ki, card }))
}

pub(super) fn update_card(ctx: &mut BoardCtx, id: &str, patch: &CardPatch, now: Timestamp) -> Result<Option<Op>, OpError> {
    if let Some(Some(c)) = &patch.color {
        check_color(c)?;
    }
    let card = card_mut(ctx, id)?;
    let mut inv = CardPatch::default();
    swap_fields!(inv, patch, card, title, description, card_type, priority, color, links, tags, due, checklist, people);
    card.updated = now;
    Ok(Some(Op::UpdateCard { card_id: id.into(), patch: inv }))
}

pub(super) fn move_card(ctx: &mut BoardCtx, id: &str, to_column: &str, to_index: usize, stamp: &Stamp) -> Result<Option<Op>, OpError> {
    let (ci, ki) = find_card(ctx, id)?;
    let from_column = ctx.board.columns[ci].id.clone();
    let mut card = ctx.board.columns[ci].cards.remove(ki);
    moved(&mut card, stamp);
    card.updated = stamp.now;
    let ti = target_column(ctx, to_column)?;
    let cards = &mut ctx.board.columns[ti].cards;
    cards.insert(to_index.min(cards.len()), card);
    Ok(Some(Op::MoveCard { card_id: id.into(), to_column: from_column, to_index: ki }))
}

pub(super) fn add_comment(ctx: &mut BoardCtx, card_id: &str, comment: &Comment) -> Result<Option<Op>, OpError> {
    let card = card_mut(ctx, card_id)?;
    if card.comments.iter().any(|c| c.id == comment.id) {
        return Err(OpError::Invalid(format!("comment {} already exists", comment.id)));
    }
    // Keep comments in time order, so an undone removal goes back where it was.
    let at = card.comments.partition_point(|c| c.at <= comment.at);
    card.comments.insert(at, comment.clone());
    Ok(Some(Op::RemoveComment { card_id: card_id.into(), comment_id: comment.id.clone() }))
}

pub(super) fn remove_comment(ctx: &mut BoardCtx, card_id: &str, comment_id: &str) -> Result<Option<Op>, OpError> {
    let card = card_mut(ctx, card_id)?;
    let i = card.comments.iter().position(|c| c.id == comment_id)
        .ok_or_else(|| OpError::Invalid(format!("comment {comment_id} not found")))?;
    let comment = card.comments.remove(i);
    Ok(Some(Op::AddComment { card_id: card_id.into(), comment }))
}

pub(super) fn archive_card(ctx: &mut BoardCtx, id: &str, now: Timestamp) -> Result<Option<Op>, OpError> {
    let (ci, ki) = find_card(ctx, id)?;
    let col = &mut ctx.board.columns[ci];
    let card = col.cards.remove(ki);
    let (from_column_id, from_column_name) = (col.id.clone(), col.name.clone());
    ctx.archive.push(ArchivedCard { card, archived_at: now, from_column_id: from_column_id.clone(), from_column_name });
    Ok(Some(Op::RestoreCard { card_id: id.into(), to_column: Some(from_column_id), to_index: Some(ki) }))
}

pub(super) fn restore_card(ctx: &mut BoardCtx, id: &str, to_column: Option<&str>, to_index: Option<usize>, stamp: &Stamp) -> Result<Option<Op>, OpError> {
    let ai = ctx.archive.iter().position(|a| a.card.id == id).ok_or_else(|| OpError::CardNotFound(id.into()))?;
    let ci = target_column(ctx, to_column.unwrap_or(&ctx.archive[ai].from_column_id.clone()))?;
    let mut card = ctx.archive.remove(ai).card;
    moved(&mut card, stamp);
    let cards = &mut ctx.board.columns[ci].cards;
    cards.insert(to_index.unwrap_or(cards.len()).min(cards.len()), card);
    Ok(Some(Op::ArchiveCard { card_id: id.into() }))
}

pub(super) fn purge_archived(ctx: &mut BoardCtx, id: &str) -> Result<Option<Op>, OpError> {
    let ai = ctx.archive.iter().position(|a| a.card.id == id).ok_or_else(|| OpError::CardNotFound(id.into()))?;
    ctx.archive.remove(ai);
    Ok(None) // "Delete forever" can't be undone (spec §6.5)
}

#[cfg(test)]
mod tests {
    use crate::model::Author;
    use crate::ops::test_util::{ctx, now};
    use crate::ops::*;

    #[test]
    fn move_card_and_inverse_round_trip() {
        let mut c = ctx();
        let before = c.board.clone();
        let doing = c.board.columns[1].id.clone();
        let inv = apply(&mut c, &Op::MoveCard { card_id: "a".into(), to_column: doing.clone(), to_index: 0 }, Author::Claude, now()).unwrap().unwrap();
        assert_eq!(c.board.columns[1].cards[0].id, "a");
        assert_eq!(c.board.columns[1].cards[0].last_moved_by, Author::Claude);
        apply(&mut c, &inv, Author::User, now()).unwrap();
        assert_eq!(c.board.columns[0].cards.iter().map(|x| &*x.id).collect::<Vec<_>>(), ["a", "b"]);
        assert_eq!(c.board.columns.len(), before.columns.len());
    }

    #[test]
    fn a_move_is_signed() {
        let mut c = ctx();
        let op = Op::MoveCard { card_id: "a".into(), to_column: c.board.columns[1].id.clone(), to_index: 0 };
        let mut shelf = crate::shelf::Memory::default();
        apply_on(&mut c, &mut shelf, &op, &Stamp { by: Author::User, who: Some("p1"), now: now() }).unwrap();
        assert_eq!(c.board.columns[1].cards[0].last_moved_who.as_deref(), Some("p1"));
        apply(&mut c, &op, Author::User, now()).unwrap();
        assert_eq!(c.board.columns[1].cards[0].last_moved_who, None);
    }

    #[test]
    fn nobody_signs_for_someone_else() {
        use crate::model::{Card, Comment};
        let forged = || Comment { id: "m".into(), author: Author::User, text: "hi".into(), at: now(), who: Some("boss".into()) };
        let mut card = Card::new("T", now());
        (card.comments, card.last_moved_who) = (vec![forged()], Some("boss".into()));
        let add = Op::AddCard { column_id: "c".into(), index: 0, card };
        let say = Op::AddComment { card_id: "a".into(), comment: forged() };
        for op in [add.clone(), say.clone(), Op::Batch { ops: vec![add, Op::Batch { ops: vec![say] }] }] {
            let mut op = op;
            sign(&mut op, &Stamp { by: Author::Claude, who: Some("p1"), now: now() });
            let s = serde_json::to_string(&op).unwrap();
            assert!(!s.contains("boss") && !s.contains("\"user\"") && s.contains("p1"), "{s}");
        }
    }

    #[test]
    fn move_to_missing_column_goes_to_first() {
        let mut c = ctx();
        apply(&mut c, &Op::MoveCard { card_id: "b".into(), to_column: "gone".into(), to_index: 99 }, Author::User, now()).unwrap();
        assert_eq!(c.board.columns[0].cards.last().unwrap().id, "b");
    }

    #[test]
    fn update_card_inverse_only_touches_patched_fields() {
        let mut c = ctx();
        let inv = apply(&mut c, &Op::UpdateCard { card_id: "a".into(), patch: CardPatch { title: Some("new".into()), ..Default::default() } }, Author::User, now()).unwrap().unwrap();
        let Op::UpdateCard { patch, .. } = &inv else { panic!() };
        assert_eq!(patch.title.as_deref(), Some("a"));
        assert!(patch.description.is_none());
    }

    #[test]
    fn remove_nonempty_column_fails_and_changes_nothing() {
        let mut c = ctx();
        let before = c.board.clone();
        let id = c.board.columns[0].id.clone();
        assert!(matches!(apply(&mut c, &Op::RemoveColumn { column_id: id }, Author::User, now()), Err(OpError::ColumnNotEmpty(_))));
        assert_eq!(c.board, before);
    }

    #[test]
    fn remove_card_inverse_restores_position() {
        let mut c = ctx();
        let inv = apply(&mut c, &Op::RemoveCard { card_id: "a".into() }, Author::User, now()).unwrap().unwrap();
        apply(&mut c, &inv, Author::User, now()).unwrap();
        assert_eq!(c.board.columns[0].cards[0].id, "a");
    }

    #[test]
    fn failed_batch_rolls_back() {
        let mut c = ctx();
        let before = c.board.clone();
        let doing = c.board.columns[1].id.clone();
        let r = apply(&mut c, &Op::Batch { ops: vec![
            Op::MoveCard { card_id: "a".into(), to_column: doing, to_index: 0 },
            Op::RemoveCard { card_id: "nope".into() },
        ] }, Author::User, now());
        assert!(r.is_err());
        assert_eq!(c.board, before);
    }

    #[test]
    fn move_column_and_wip_patch() {
        let mut c = ctx();
        let done = c.board.columns[2].id.clone();
        apply(&mut c, &Op::MoveColumn { column_id: done.clone(), to_index: 0 }, Author::User, now()).unwrap();
        assert_eq!(c.board.columns[0].id, done);
        let inv = apply(&mut c, &Op::UpdateColumn { column_id: done.clone(), patch: ColumnPatch { wip_limit: Some(Some(3)), ..Default::default() } }, Author::User, now()).unwrap().unwrap();
        assert_eq!(c.board.columns[0].wip_limit, Some(3));
        apply(&mut c, &inv, Author::User, now()).unwrap();
        assert_eq!(c.board.columns[0].wip_limit, None);
    }

    #[test]
    fn op_json_is_tagged() {
        let s = serde_json::to_string(&Op::RemoveCard { card_id: "a".into() }).unwrap();
        assert_eq!(s, r#"{"op":"remove_card","card_id":"a"}"#);
    }

    #[test]
    fn clearing_patch_survives_json_round_trip() {
        let op = Op::UpdateCard { card_id: "a".into(), patch: CardPatch { due: Some(None), ..Default::default() } };
        let back: Op = serde_json::from_str(&serde_json::to_string(&op).unwrap()).unwrap();
        assert_eq!(back, op);
    }
}
