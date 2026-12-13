//! One person's change, as it travels to the server.
use crate::model::{Author, Card};
use crate::ops::{BoardCtx, Op};
use crate::ops::docs::sanitize_title;
use crate::shelf::same;
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Shelved {
    Page,
    File,
}

/// A page or file with its id for life, and the exact name it has at the time.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Named {
    pub kind: Shelved,
    pub name: String,
    pub id: String,
}

pub(super) fn id_of<'a>(names: &'a [Named], kind: Shelved, name: &str) -> Option<&'a str> {
    let name = sanitize_title(name);
    names.iter().find(|n| n.kind == kind && same(&n.name, &name)).map(|n| n.id.as_str())
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Change {
    pub id: String,
    pub op: Op,
    /// What it replaced on the sender's board: the op's inverse.
    pub was: Option<Op>,
    /// The last numbered change the sender had.
    pub seen: u64,
    /// For each card or column put somewhere, in the op's order: what it was put after (`None`: first).
    pub after: Vec<Option<String>>,
    /// The pages and files it names, also in texts, as the sender knew them.
    pub names: Vec<Named>,
    pub at: Timestamp,
    pub by: Author,
    /// The change this one takes back.
    pub undoes: Option<String>,
    /// How far it has come. Only its sender uses this.
    #[serde(default)]
    pub stage: Stage,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub enum Stage {
    #[default]
    Waiting,
    /// It may have reached the server.
    Sent,
    /// It's on the board, but the answer with its clashes hasn't come: send it again to get that.
    Heard,
    /// The answer has come; the change itself, with this number, hasn't.
    Answered(u64),
}

/// What the cards and columns `op` put somewhere come after, on the board as it is with `op`.
pub(super) fn neighbours(op: &Op, ctx: &BoardCtx) -> Vec<Option<String>> {
    let columns = &ctx.board.columns;
    let before = |ids: Vec<&String>, id: &str| ids.iter().position(|i| *i == id).and_then(|i| i.checked_sub(1)).map(|i| ids[i].clone());
    match op {
        Op::AddCard { card: Card { id, .. }, .. } | Op::MoveCard { card_id: id, .. } | Op::RestoreCard { card_id: id, .. } => {
            let column = ctx.board.find_card(id).map(|(c, _)| columns[c].cards.iter().map(|k| &k.id).collect());
            vec![before(column.unwrap_or_default(), id)]
        }
        Op::AddColumn { column: crate::model::Column { id, .. }, .. } | Op::MoveColumn { column_id: id, .. } => {
            vec![before(columns.iter().map(|c| &c.id).collect(), id)]
        }
        Op::Batch { ops } => ops.iter().flat_map(|o| neighbours(o, ctx)).collect(),
        _ => Vec::new(),
    }
}

/// Every page and file `op` names: by itself, in its texts and among a card's links.
pub(super) fn mentions(op: &Op) -> Vec<(Shelved, String)> {
    use Shelved::*;
    match op {
        Op::WriteDoc { title, text } => {
            let mut v = vec![(Page, title.clone())];
            let text = text.as_deref().unwrap_or_default();
            for (i, _) in text.match_indices("[[") {
                let rest = &text[i + 2..];
                // No name is longer than 255, so a text full of brackets isn't searched to its end each time.
                let Some((end, _)) = rest.char_indices().take(256).find(|(_, c)| "|]\n".contains(*c)) else { continue };
                let kind = if text[..i].ends_with('!') { File } else { Page };
                v.push((kind, rest[..end].to_string()));
            }
            v
        }
        Op::RenameDoc { from, to } => vec![(Page, from.clone()), (Page, to.clone())],
        Op::AddFile { name, .. } | Op::RemoveFile { name } | Op::RestoreFile { name } => vec![(File, name.clone())],
        Op::AddCard { card, .. } => card.links.iter().map(|l| (Page, l.clone())).collect(),
        Op::UpdateCard { patch, .. } => patch.links.iter().flatten().map(|l| (Page, l.clone())).collect(),
        Op::Batch { ops } => ops.iter().flat_map(mentions).collect(),
        _ => Vec::new(),
    }
}
