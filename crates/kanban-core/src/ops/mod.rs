//! Every change to a board is an `Op`. `apply` performs it and returns the op that reverses it.
mod cards;
mod settings;
pub mod docs;
pub mod lines;
pub mod files;

use crate::shelf::{Folder, Shelf};
use crate::model::{ArchivedCard, Author, Board, ChecklistItem, Comment, Entry, EntryKind, Layout, Settings};
use jiff::{Timestamp, civil::Date};
use serde::{Deserialize, Deserializer, Serialize};
use std::path::PathBuf;

/// Everything one board op can touch.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BoardCtx {
    pub board: Board,
    pub archive: Vec<ArchivedCard>,
    #[serde(skip)]
    pub docs_dir: PathBuf,
}

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum OpError {
    #[error("card {0} not found")]
    CardNotFound(String),
    #[error("column {0} not found")]
    ColumnNotFound(String),
    #[error("entry {0} not found")]
    EntryNotFound(String),
    #[error("doc {0} not found")]
    DocNotFound(String),
    #[error("column {0} still has cards")]
    ColumnNotEmpty(String),
    #[error("invalid: {0}")]
    Invalid(String),
    #[error("i/o error: {0}")]
    Io(String),
}

/// Lets `Some(None)` ("clear this field") survive a JSON round trip as `null`.
fn double_option<'de, T: Deserialize<'de>, D: Deserializer<'de>>(d: D) -> Result<Option<Option<T>>, D::Error> {
    Option::<T>::deserialize(d).map(Some)
}

fn some_links<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Vec<String>>, D::Error> {
    crate::model::links(d).map(Some)
}

/// Fields to change on a column. `None` = leave unchanged.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct ColumnPatch {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "double_option")]
    pub icon: Option<Option<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "double_option")]
    pub wip_limit: Option<Option<u32>>,
}

/// Fields to change on a card. `None` = leave unchanged.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct CardPatch {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(rename = "type", default, skip_serializing_if = "Option::is_none", deserialize_with = "double_option")]
    pub card_type: Option<Option<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "double_option")]
    pub priority: Option<Option<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "double_option")]
    pub color: Option<Option<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none", alias = "linked_doc", deserialize_with = "some_links")]
    pub links: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tags: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "double_option")]
    pub due: Option<Option<Date>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checklist: Option<Vec<ChecklistItem>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub people: Option<Vec<String>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Op {
    AddColumn { column: crate::model::Column, index: usize },
    RemoveColumn { column_id: String },
    UpdateColumn { column_id: String, patch: ColumnPatch },
    MoveColumn { column_id: String, to_index: usize },
    AddCard { column_id: String, index: usize, card: crate::model::Card },
    RemoveCard { card_id: String },
    UpdateCard { card_id: String, patch: CardPatch },
    MoveCard { card_id: String, to_column: String, to_index: usize },
    AddComment { card_id: String, comment: Comment },
    RemoveComment { card_id: String, comment_id: String },
    ArchiveCard { card_id: String },
    RestoreCard { card_id: String, to_column: Option<String>, to_index: Option<usize> },
    PurgeArchived { card_id: String },
    AddEntry {
        kind: EntryKind,
        entry: Entry,
        index: usize,
        /// Cards to point back at this entry (set when undoing a removal).
        #[serde(default)]
        restore_on: Vec<String>,
    },
    RemoveEntry { kind: EntryKind, entry_id: String },
    UpdateEntry {
        kind: EntryKind,
        entry_id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        color: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "double_option")]
        icon: Option<Option<String>>,
    },
    MoveEntry { kind: EntryKind, entry_id: String, to_index: usize },
    SetSettings { settings: Settings },
    SetLayout { layout: Layout },
    RenameBoard { name: String },
    SetBoardIcon { icon: Option<String> },
    SetBoardColor { color: Option<String> },
    WriteDoc { title: String, text: Option<String> },
    /// Changes some lines of a page. Only in the log of a board on this computer, in place of a `WriteDoc`.
    PatchDoc { title: String, lines: Vec<lines::Lines> },
    RenameDoc { from: String, to: String },
    /// The icon and color of a page, by its title, or of a folder, by its `folder_key`.
    SetDocLook { name: String, look: crate::model::DocLook },
    /// A file added to a shared board; `hash` is its content's SHA-256.
    AddFile { name: String, size: u64, hash: String },
    RemoveFile { name: String },
    RestoreFile { name: String },
    Batch { ops: Vec<Op> },
}

impl Op {
    /// The page this writes, if that's all it does.
    pub fn page(&self) -> Option<&str> {
        match self {
            Op::WriteDoc { title, .. } | Op::PatchDoc { title, .. } => Some(title),
            _ => None,
        }
    }

    pub(crate) fn has_patch(&self) -> bool {
        match self {
            Op::PatchDoc { .. } => true,
            Op::Batch { ops } => ops.iter().any(Op::has_patch),
            _ => false,
        }
    }
}

/// Whether the fields `op` set still hold the values it set. Undoing an op whose fields were changed
/// again since would overwrite that later change, so undo refuses instead.
pub fn still_current(ctx: &BoardCtx, op: &Op) -> bool {
    macro_rules! same {
        ($patch:expr, $target:expr, $($f:ident),*) => { true $( && $patch.$f.as_ref().is_none_or(|v| *v == $target.$f) )* };
    }
    match op {
        Op::UpdateCard { card_id, patch } => ctx.board.find_card(card_id).is_none_or(|(ci, ki)| {
            let card = &ctx.board.columns[ci].cards[ki];
            same!(patch, card, title, description, card_type, priority, color, links, tags, due, checklist, people)
        }),
        Op::UpdateColumn { column_id, patch } => ctx.board.column_index(column_id)
            .is_none_or(|i| same!(patch, ctx.board.columns[i], name, color, icon, wip_limit)),
        Op::UpdateEntry { kind, entry_id, name, color, icon } => ctx.board.settings.list(*kind).iter()
            .find(|e| e.id == *entry_id)
            .is_none_or(|e| name.as_ref().is_none_or(|v| *v == e.name) && color.as_ref().is_none_or(|v| *v == e.color) && icon.as_ref().is_none_or(|v| *v == e.icon)),
        Op::SetLayout { layout } => ctx.board.layout == *layout,
        Op::SetDocLook { name, look } => ctx.board.looks.get(&docs::look_key(name)).unwrap_or(&Default::default()) == look,
        Op::SetSettings { settings } => ctx.board.settings == *settings,
        Op::PatchDoc { title, lines } => docs::read_doc(&ctx.docs_dir, title).is_ok_and(|t| lines::patched(&t, &lines::reversed(lines)).is_some()),
        Op::Batch { ops } => ops.iter().all(|o| still_current(ctx, o)),
        _ => true,
    }
}

pub(crate) fn check_color(c: &str) -> Result<(), OpError> {
    if crate::model::is_valid_color(c) { Ok(()) } else { Err(OpError::Invalid(format!("{c} is not a palette color or #rrggbb"))) }
}

/// Moves `$patch`'s set fields into `$target`, collecting the old values into `$inv`.
macro_rules! swap_fields {
    ($inv:ident, $patch:expr, $target:expr, $($f:ident),*) => {
        $( if let Some(v) = &$patch.$f { $inv.$f = Some(std::mem::replace(&mut $target.$f, v.clone())); } )*
    };
}
pub(crate) use swap_fields;

/// Perform `op` and return its inverse (`None` if it can't be undone).
/// On error `ctx.board` and `ctx.archive` are left unchanged.
pub fn apply(ctx: &mut BoardCtx, op: &Op, by: Author, now: Timestamp) -> Result<Option<Op>, OpError> {
    let mut folder = Folder(ctx.docs_dir.clone());
    apply_on(ctx, &mut folder, op, &Stamp { by, who: None, now })
}

/// Whose change it is, and when it was made.
#[derive(Debug, Clone, Copy)]
pub struct Stamp<'a> {
    pub by: Author,
    /// The person's id, on a shared board.
    pub who: Option<&'a str>,
    pub now: Timestamp,
}

/// Puts the sender's name on everything in `op` that says who wrote or moved something, none of it later than now.
pub fn sign(op: &mut Op, stamp: &Stamp) {
    // A clock that's ahead must not keep a comment below all later ones.
    let comment = |c: &mut Comment| (c.author, c.who, c.at) = (stamp.by, stamp.who.map(Into::into), c.at.min(stamp.now));
    match op {
        Op::AddComment { comment: c, .. } => comment(c),
        Op::AddCard { card, .. } => {
            card.comments.iter_mut().for_each(comment);
            (card.last_moved_by, card.last_moved_who) = (stamp.by, stamp.who.map(Into::into));
        }
        Op::Batch { ops } => ops.iter_mut().for_each(|o| sign(o, stamp)),
        _ => {}
    }
}

/// Like [`apply`], with the pages and files on `shelf`.
pub fn apply_on(ctx: &mut BoardCtx, shelf: &mut dyn Shelf, op: &Op, stamp: &Stamp) -> Result<Option<Op>, OpError> {
    let saved = (ctx.board.clone(), ctx.archive.clone());
    let result = apply_inner(ctx, shelf, op, stamp);
    if result.is_err() {
        (ctx.board, ctx.archive) = saved;
    }
    result
}

fn apply_inner(ctx: &mut BoardCtx, shelf: &mut dyn Shelf, op: &Op, stamp: &Stamp) -> Result<Option<Op>, OpError> {
    use Op::*;
    let now = stamp.now;
    match op {
        AddColumn { column, index } => cards::add_column(ctx, column, *index),
        RemoveColumn { column_id } => cards::remove_column(ctx, column_id),
        UpdateColumn { column_id, patch } => cards::update_column(ctx, column_id, patch),
        MoveColumn { column_id, to_index } => cards::move_column(ctx, column_id, *to_index),
        AddCard { column_id, index, card } => cards::add_card(ctx, column_id, *index, card, stamp),
        RemoveCard { card_id } => cards::remove_card(ctx, card_id),
        UpdateCard { card_id, patch } => cards::update_card(ctx, card_id, patch, now),
        MoveCard { card_id, to_column, to_index } => cards::move_card(ctx, card_id, to_column, *to_index, stamp),
        AddComment { card_id, comment } => cards::add_comment(ctx, card_id, comment),
        RemoveComment { card_id, comment_id } => cards::remove_comment(ctx, card_id, comment_id),
        ArchiveCard { card_id } => cards::archive_card(ctx, card_id, now),
        RestoreCard { card_id, to_column, to_index } => cards::restore_card(ctx, card_id, to_column.as_deref(), *to_index, stamp),
        PurgeArchived { card_id } => cards::purge_archived(ctx, card_id),
        AddEntry { kind, entry, index, restore_on } => settings::add_entry(ctx, *kind, entry, *index, restore_on),
        RemoveEntry { kind, entry_id } => settings::remove_entry(ctx, *kind, entry_id),
        UpdateEntry { kind, entry_id, name, color, icon } => settings::update_entry(ctx, *kind, entry_id, name, color, icon),
        MoveEntry { kind, entry_id, to_index } => settings::move_entry(ctx, *kind, entry_id, *to_index),
        SetSettings { settings } => settings::set_settings(ctx, settings),
        SetLayout { layout } => settings::set_layout(ctx, *layout),
        RenameBoard { name } => settings::rename_board(ctx, name),
        SetBoardIcon { icon } => {
            let old = std::mem::replace(&mut ctx.board.icon, icon.clone());
            Ok(Some(Op::SetBoardIcon { icon: old }))
        }
        SetBoardColor { color } => {
            let old = std::mem::replace(&mut ctx.board.color, color.clone());
            Ok(Some(Op::SetBoardColor { color: old }))
        }
        PatchDoc { title, lines } => lines::patch_doc(shelf, title, lines),
        WriteDoc { title, text } => docs::write_doc(shelf, title, text.as_deref()),
        RenameDoc { from, to } => docs::rename_doc(ctx, shelf, from, to),
        SetDocLook { name, look } => docs::set_look(ctx, name, look),
        AddFile { name, .. } => files::add_file(shelf, name),
        RemoveFile { name } => files::remove_file(shelf, name),
        RestoreFile { name } => files::restore_file(shelf, name),
        Batch { ops } => batch(ctx, shelf, ops, stamp),
    }
}

fn batch(ctx: &mut BoardCtx, shelf: &mut dyn Shelf, ops: &[Op], stamp: &Stamp) -> Result<Option<Op>, OpError> {
    let mut inverses = Vec::new();
    for op in ops {
        match apply_inner(ctx, shelf, op, stamp) {
            Ok(inv) => inverses.push(inv),
            Err(e) => {
                // Board state is restored by `apply`; reversing also undoes file side effects (docs).
                for inv in inverses.into_iter().rev().flatten() {
                    let _ = apply_inner(ctx, shelf, &inv, stamp);
                }
                return Err(e);
            }
        }
    }
    // A batch is undoable only if every part is.
    let all: Option<Vec<Op>> = inverses.into_iter().rev().collect();
    Ok(all.map(|ops| Op::Batch { ops }))
}

#[cfg(test)]
pub(crate) mod test_util {
    use super::BoardCtx;
    use crate::model::{Board, Card, Layout};
    use crate::presets::{Preset, default_columns};

    pub fn now() -> jiff::Timestamp {
        jiff::Timestamp::now()
    }

    fn card(id: &str) -> Card {
        let mut c = Card::new(id, now());
        c.id = id.into();
        c
    }

    /// Software board with default columns and cards `a`, `b` in the first column.
    pub fn ctx() -> BoardCtx {
        let mut board = Board {
            id: "b1".into(),
            name: "Board".into(),
            icon: None, color: None,
            settings: Preset::Software.settings(),
            layout: Layout::default(), looks: Default::default(),
            columns: default_columns(),
        };
        board.columns[0].cards = vec![card("a"), card("b")];
        BoardCtx { board, archive: Vec::new(), docs_dir: std::env::temp_dir().join("kanban-no-docs") }
    }

    /// Like `ctx()` with a real, empty board folder (kept for the test run).
    pub fn ctx_with_docs() -> BoardCtx {
        let mut c = ctx();
        c.docs_dir = tempfile::tempdir().unwrap().keep().join("docs");
        c
    }
}
