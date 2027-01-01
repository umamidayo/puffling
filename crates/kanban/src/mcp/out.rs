//! The compact JSON shapes tools return. Empty fields are left out.
use kanban_core::model::{Board, Card, ChecklistItem, Comment, Entry, EntryKind};
use serde::Serialize;

#[derive(Serialize)]
pub struct EntryOut {
    pub id: String,
    pub name: String,
    pub color: String,
}

#[derive(Serialize)]
pub struct CardOut {
    pub id: String,
    pub title: String,
    pub column: String,
    #[serde(rename = "type", skip_serializing_if = "Option::is_none")]
    pub card_type: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub priority: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub due: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub checklist: Option<String>,
    #[serde(skip_serializing_if = "is_zero")]
    pub comments: usize,
}

fn is_zero(n: &usize) -> bool {
    *n == 0
}

#[derive(Serialize)]
pub struct CardFull {
    #[serde(flatten)]
    pub card: CardOut,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub description: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub checklist_items: Vec<ChecklistItem>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub comment_list: Vec<Comment>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub links: Vec<String>,
}

#[derive(Serialize)]
pub struct ColumnOut {
    pub id: String,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wip_limit: Option<u32>,
    pub cards: Vec<CardOut>,
}

#[derive(Serialize)]
pub struct BoardOut {
    pub id: String,
    pub name: String,
    /// The project's folder on this computer, where `file:` links start.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project_folder: Option<String>,
    pub columns: Vec<ColumnOut>,
    pub types: Vec<EntryOut>,
    pub priorities: Vec<EntryOut>,
    pub tags: Vec<EntryOut>,
}

/// An entry's name, or its id if the board no longer has it.
fn name(b: &Board, kind: EntryKind, id: &str) -> String {
    b.settings.list(kind).iter().find(|e| e.id == id).map_or_else(|| id.to_string(), |e| e.name.clone())
}

fn entries(list: &[Entry]) -> Vec<EntryOut> {
    list.iter().map(|e| EntryOut { id: e.id.clone(), name: e.name.clone(), color: e.color.clone() }).collect()
}

pub fn card(b: &Board, c: &Card, column: &str) -> CardOut {
    let done = c.checklist.iter().filter(|i| i.done).count();
    CardOut {
        id: c.id.clone(),
        title: c.title.clone(),
        column: column.to_string(),
        card_type: c.card_type.as_deref().map(|t| name(b, EntryKind::Type, t)),
        priority: c.priority.as_deref().map(|p| name(b, EntryKind::Priority, p)),
        tags: c.tags.iter().map(|t| name(b, EntryKind::Tag, t)).collect(),
        due: c.due.map(|d| d.to_string()),
        checklist: (!c.checklist.is_empty()).then(|| format!("{done}/{}", c.checklist.len())),
        comments: c.comments.len(),
    }
}

pub fn card_full(b: &Board, c: &Card, column: &str) -> CardFull {
    CardFull {
        card: card(b, c, column),
        description: c.description.clone(),
        checklist_items: c.checklist.clone(),
        comment_list: c.comments.clone(),
        links: c.links.clone(),
    }
}

pub fn board(b: &Board, project: Option<&std::path::Path>) -> BoardOut {
    BoardOut {
        id: b.id.clone(),
        name: b.name.clone(),
        project_folder: project.map(|p| p.display().to_string()),
        columns: b
            .columns
            .iter()
            .map(|col| ColumnOut {
                id: col.id.clone(),
                name: col.name.clone(),
                wip_limit: col.wip_limit,
                cards: col.cards.iter().map(|c| card(b, c, &col.name)).collect(),
            })
            .collect(),
        types: entries(&b.settings.types),
        priorities: entries(&b.settings.priorities),
        tags: entries(&b.settings.tags),
    }
}
