//! Human-readable activity text for an op, worded from the board as it was before the op.
use crate::model::EntryKind;
use crate::ops::docs::{IN, folder, own_name};
use crate::ops::{BoardCtx, Op};
use crate::shelf::{Folder, Shelf};

fn card_title(ctx: &BoardCtx, id: &str) -> String {
    ctx.board.columns.iter().flat_map(|c| &c.cards).chain(ctx.archive.iter().map(|a| &a.card))
        .find(|c| c.id == id)
        .map_or_else(|| id.to_string(), |c| c.title.clone())
}

fn column_name(ctx: &BoardCtx, id: &str) -> String {
    ctx.board.columns.iter().find(|c| c.id == id).map_or_else(|| id.to_string(), |c| c.name.clone())
}

fn card_column(ctx: &BoardCtx, card_id: &str) -> String {
    ctx.board.find_card(card_id).map_or_else(String::new, |(ci, _)| ctx.board.columns[ci].name.clone())
}

fn kind_name(kind: EntryKind) -> &'static str {
    match kind {
        EntryKind::Priority => "priority",
        EntryKind::Type => "type",
        EntryKind::Tag => "tag",
    }
}

fn entry_name(ctx: &BoardCtx, kind: EntryKind, id: &str) -> String {
    ctx.board.settings.list(kind).iter().find(|e| e.id == id).map_or_else(|| id.to_string(), |e| e.name.clone())
}

/// The op's tag, as stored in `ActivityEntry::kind`.
pub fn kind(op: &Op) -> String {
    serde_json::to_value(op).ok().and_then(|v| v["op"].as_str().map(String::from)).unwrap_or_default()
}

/// Names the one thing that changed; "Edited" when it's several.
fn edited(p: &crate::ops::CardPatch, card: &str) -> String {
    if let (Some(to), true) = (&p.title, *p == (crate::ops::CardPatch { title: p.title.clone(), ..Default::default() })) {
        return format!("Renamed “{card}” to “{to}”");
    }
    let parts = [
        (p.title.is_some(), "title"),
        (p.description.is_some(), "description"),
        (p.card_type.is_some(), "type"),
        (p.priority.is_some(), "priority"),
        (p.color.is_some(), "color"),
        (p.links.is_some(), "links"),
        (p.tags.is_some(), "tags"),
        (p.due.is_some(), "due date"),
        (p.checklist.is_some(), "checklist"),
        (p.people.is_some(), "people"),
    ];
    let changed: Vec<&str> = parts.iter().filter(|(c, _)| *c).map(|(_, n)| *n).collect();
    match changed[..] {
        [one] => format!("Changed the {one} of “{card}”"),
        _ => format!("Edited “{card}”"),
    }
}

/// Activity text and the card it concerns, if any.
pub fn describe(op: &Op, before: &BoardCtx) -> (String, Option<String>) {
    describe_on(op, before, &Folder(before.docs_dir.clone()))
}

/// Like [`describe`], with the pages on `shelf`.
pub fn describe_on(op: &Op, before: &BoardCtx, shelf: &dyn Shelf) -> (String, Option<String>) {
    use Op::*;
    let card = |id: &String| Some(id.clone());
    match op {
        MoveCard { card_id, to_column, .. } => {
            let (from, to) = (card_column(before, card_id), column_name(before, to_column));
            let t = card_title(before, card_id);
            let text = if from == to { format!("Reordered “{t}” in {from}") } else { format!("Moved “{t}” from {from} to {to}") };
            (text, card(card_id))
        }
        AddCard { column_id, card: c, .. } => (format!("Created “{}” in {}", c.title, column_name(before, column_id)), Some(c.id.clone())),
        RemoveCard { card_id } => (format!("Deleted “{}”", card_title(before, card_id)), card(card_id)),
        UpdateCard { card_id, patch } => (edited(patch, &card_title(before, card_id)), card(card_id)),
        AddComment { card_id, .. } => (format!("Commented on “{}”", card_title(before, card_id)), card(card_id)),
        RemoveComment { card_id, .. } => (format!("Removed a comment on “{}”", card_title(before, card_id)), card(card_id)),
        ArchiveCard { card_id } => (format!("Archived “{}”", card_title(before, card_id)), card(card_id)),
        RestoreCard { card_id, .. } => (format!("Restored “{}”", card_title(before, card_id)), card(card_id)),
        PurgeArchived { card_id } => (format!("Deleted “{}” forever", card_title(before, card_id)), card(card_id)),
        AddColumn { column, .. } => (format!("Added column {}", column.name), None),
        RemoveColumn { column_id } => (format!("Removed column {}", column_name(before, column_id)), None),
        MoveColumn { column_id, to_index } => (format!("Moved column {} to position {}", column_name(before, column_id), to_index + 1), None),
        UpdateColumn { column_id, .. } => (format!("Changed column {}", column_name(before, column_id)), None),
        AddEntry { kind, entry, .. } => (format!("Added {} {}", kind_name(*kind), entry.name), None),
        RemoveEntry { kind, entry_id } => (format!("Removed {} {}", kind_name(*kind), entry_name(before, *kind, entry_id)), None),
        UpdateEntry { kind, entry_id, .. } => (format!("Changed {} {}", kind_name(*kind), entry_name(before, *kind, entry_id)), None),
        MoveEntry { kind, .. } => (format!("Reordered {}s", kind_name(*kind)), None),
        SetSettings { .. } => ("Replaced priorities, types and tags".into(), None),
        SetLayout { .. } => ("Changed layout".into(), None),
        RenameBoard { name } => (format!("Renamed board to {name}"), None),
        SetBoardIcon { .. } => ("Changed board icon".into(), None),
        SetBoardColor { .. } => ("Changed board color".into(), None),
        PatchDoc { title, .. } => (format!("Edited doc {title}"), None),
        WriteDoc { title, text: None } => (format!("Deleted doc {title}"), None),
        WriteDoc { title, text: Some(_) } => {
            (format!("{} doc {title}", if shelf.has_page(title) { "Edited" } else { "Created" }), None)
        }
        RenameDoc { from, to } if own_name(from) == own_name(to) => match folder(to) {
            Some((f, name)) => (format!("Moved doc {name} to {f}"), None),
            None => (format!("Took doc {to} out of its folder"), None),
        },
        RenameDoc { from, to } => (format!("Renamed doc {from} to {to}"), None),
        AddFile { name, .. } => (format!("Added file {name}"), None),
        RemoveFile { name } => (format!("Removed file {name}"), None),
        RestoreFile { name } => (format!("Restored file {name}"), None),
        Batch { ops } if !ops.is_empty() && ops.iter().all(|o| matches!(o, ArchiveCard { .. })) => (format!("Archived {} card{}", ops.len(), if ops.len() == 1 { "" } else { "s" }), None),
        SetDocLook { name, .. } => (match name.strip_suffix(IN) {
            Some(f) => format!("Changed the look of folder {f}"),
            None => format!("Changed the look of doc {name}"),
        }, None),
        // A folder's look goes with its pages.
        Batch { ops } if matches!(ops[..], [RenameDoc { .. }, ..]) && ops.iter().all(|o| matches!(o, RenameDoc { .. } | SetDocLook { .. })) => {
            let n = ops.iter().filter(|o| matches!(o, RenameDoc { .. })).count();
            (format!("Moved {n} doc{}", if n == 1 { "" } else { "s" }), None)
        }
        Batch { ops } => (format!("{} changes", ops.len()), None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ops::Op;
    use crate::ops::test_util::ctx;

    #[test]
    fn move_text_names_columns() {
        let c = ctx();
        let doing = c.board.columns[1].id.clone();
        let (text, card) = describe(&Op::MoveCard { card_id: "a".into(), to_column: doing, to_index: 0 }, &c);
        assert_eq!(text, "Moved “a” from To do to Doing");
        assert_eq!(card.as_deref(), Some("a"));
        let todo = c.board.columns[0].id.clone();
        assert_eq!(describe(&Op::MoveCard { card_id: "a".into(), to_column: todo, to_index: 1 }, &c).0, "Reordered “a” in To do");
    }

    #[test]
    fn a_card_change_names_what_changed() {
        use crate::ops::CardPatch;
        let c = ctx();
        let text = |patch| describe(&Op::UpdateCard { card_id: "a".into(), patch }, &c).0;
        assert_eq!(text(CardPatch { title: Some("b".into()), ..Default::default() }), "Renamed “a” to “b”");
        assert_eq!(text(CardPatch { due: Some(None), ..Default::default() }), "Changed the due date of “a”");
        assert_eq!(text(CardPatch { title: Some("b".into()), priority: Some(None), ..Default::default() }), "Edited “a”");
    }

    #[test]
    fn column_and_doc_texts() {
        let c = ctx();
        let done = c.board.columns[2].id.clone();
        assert_eq!(describe(&Op::MoveColumn { column_id: done, to_index: 0 }, &c).0, "Moved column Done to position 1");
        assert_eq!(describe(&Op::WriteDoc { title: "Guide".into(), text: None }, &c).0, "Deleted doc Guide");
        assert_eq!(describe(&Op::RemoveFile { name: "a.png".into() }, &c).0, "Removed file a.png");
        assert_eq!(describe(&Op::RestoreFile { name: "a.png".into() }, &c).0, "Restored file a.png");
        assert_eq!(describe(&Op::Batch { ops: vec![] }, &c).0, "0 changes");
    }
}
