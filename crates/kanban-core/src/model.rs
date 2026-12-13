use jiff::{Timestamp, civil::Date};
use serde::{Deserialize, Serialize};

/// The quick-palette color names (spec §5.1).
pub const PALETTE: [&str; 9] = ["violet", "blue", "cyan", "green", "yellow", "orange", "red", "pink", "slate"];

/// A palette name or `#rrggbb`.
pub fn is_valid_color(c: &str) -> bool {
    PALETTE.contains(&c)
        || (c.len() == 7 && c.starts_with('#') && c[1..].chars().all(|h| h.is_ascii_hexdigit()))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Author {
    #[default]
    User,
    Claude,
}

/// A priority, type or tag. Order in its list is display order (and importance for priorities).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub id: String,
    pub name: String,
    pub color: String,
    #[serde(default)]
    pub icon: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EntryKind {
    Priority,
    Type,
    Tag,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct Settings {
    #[serde(default)]
    pub priorities: Vec<Entry>,
    #[serde(default)]
    pub types: Vec<Entry>,
    #[serde(default)]
    pub tags: Vec<Entry>,
}

impl Settings {
    pub fn list(&self, kind: EntryKind) -> &Vec<Entry> {
        match kind {
            EntryKind::Priority => &self.priorities,
            EntryKind::Type => &self.types,
            EntryKind::Tag => &self.tags,
        }
    }
    pub fn list_mut(&mut self, kind: EntryKind) -> &mut Vec<Entry> {
        match kind {
            EntryKind::Priority => &mut self.priorities,
            EntryKind::Type => &mut self.types,
            EntryKind::Tag => &mut self.tags,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum LayoutMode {
    #[default]
    Row,
    Wrap,
    Stack,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum CardWidth {
    S,
    #[default]
    M,
    L,
    Xl,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum CardHeight {
    Compact,
    #[default]
    Comfortable,
    Tall,
}

/// What swimlanes group cards by.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LaneBy {
    Priority,
    Type,
    Tag,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Layout {
    pub mode: LayoutMode,
    pub per_row: u8,
    pub card_width: CardWidth,
    pub card_height: CardHeight,
    #[serde(default)]
    pub swimlanes: Option<LaneBy>,
}

impl Default for Layout {
    fn default() -> Self {
        Layout { mode: LayoutMode::Row, per_row: 3, card_width: CardWidth::M, card_height: CardHeight::Comfortable, swimlanes: None }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChecklistItem {
    pub text: String,
    #[serde(default)]
    pub done: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Comment {
    pub id: String,
    pub author: Author,
    pub text: String,
    pub at: Timestamp,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Card {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub description: String,
    #[serde(rename = "type", default)]
    pub card_type: Option<String>,
    #[serde(default)]
    pub priority: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub color: Option<String>,
    #[serde(default)]
    pub due: Option<Date>,
    #[serde(default)]
    pub checklist: Vec<ChecklistItem>,
    #[serde(default)]
    pub comments: Vec<Comment>,
    #[serde(default)]
    pub linked_doc: Option<String>,
    #[serde(default)]
    pub last_moved_by: Author,
    pub created: Timestamp,
    pub updated: Timestamp,
}

impl Card {
    pub fn new(title: &str, now: Timestamp) -> Card {
        Card {
            id: crate::ids::new_id(),
            title: title.to_string(),
            description: String::new(),
            card_type: None,
            priority: None,
            tags: Vec::new(),
            color: None,
            due: None,
            checklist: Vec::new(),
            comments: Vec::new(),
            linked_doc: None,
            last_moved_by: Author::User,
            created: now,
            updated: now,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Column {
    pub id: String,
    pub name: String,
    pub color: String,
    #[serde(default)]
    pub icon: Option<String>,
    #[serde(default)]
    pub wip_limit: Option<u32>,
    #[serde(default)]
    pub cards: Vec<Card>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Board {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub icon: Option<String>,
    /// A palette name or `#rrggbb`; `None` picks one from the palette.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    #[serde(default)]
    pub settings: Settings,
    #[serde(default)]
    pub layout: Layout,
    #[serde(default)]
    pub columns: Vec<Column>,
}

impl Board {
    /// The chosen color, or one of the palette that always stays the same for this board.
    pub fn color(&self) -> &str {
        self.color.as_deref().unwrap_or_else(|| PALETTE[self.id.bytes().map(usize::from).sum::<usize>() % PALETTE.len()])
    }
    /// Cards still to do, and cards in the last column, which counts as finished when there are several.
    pub fn progress(&self) -> (usize, usize) {
        let all: usize = self.columns.iter().map(|c| c.cards.len()).sum();
        let done = if self.columns.len() > 1 { self.columns.last().map_or(0, |c| c.cards.len()) } else { 0 };
        (all - done, done)
    }
    /// (column index, card index) of a card.
    pub fn find_card(&self, card_id: &str) -> Option<(usize, usize)> {
        self.columns.iter().enumerate().find_map(|(ci, c)| {
            c.cards.iter().position(|k| k.id == card_id).map(|ki| (ci, ki))
        })
    }
    pub fn column_index(&self, column_id: &str) -> Option<usize> {
        self.columns.iter().position(|c| c.id == column_id)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ArchivedCard {
    pub card: Card,
    pub archived_at: Timestamp,
    pub from_column_id: String,
    pub from_column_name: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn board_round_trips_json() {
        let now = jiff::Timestamp::now();
        let mut b = Board {
            id: "b1".into(), name: "x".into(), icon: None, color: None,
            settings: crate::presets::Preset::Software.settings(),
            layout: Layout::default(),
            columns: crate::presets::default_columns(),
        };
        b.columns[0].cards.push(Card::new("hello", now));
        let s = serde_json::to_string(&b).unwrap();
        assert!(s.contains("\"type\""));
        assert_eq!(serde_json::from_str::<Board>(&s).unwrap(), b);
    }

    #[test]
    fn a_board_without_a_color_picks_one_and_counts_its_cards() {
        let mut b: Board = serde_json::from_str(r#"{"id":"b1","name":"x","columns":[{"id":"1","name":"A","color":"blue"}]}"#).unwrap();
        assert!(PALETTE.contains(&b.color()));
        assert!(!serde_json::to_string(&b).unwrap().contains(r#""color":null"#), "files from before don't change");
        b.columns[0].cards.push(Card::new("a", jiff::Timestamp::now()));
        assert_eq!(b.progress(), (1, 0), "one column has nothing finished");
        b.columns.push(Column { id: "2".into(), ..b.columns[0].clone() });
        assert_eq!(b.progress(), (1, 1));
        b.color = Some("#123456".into());
        assert_eq!(b.color(), "#123456");
    }

    #[test]
    fn minimal_hand_written_card_loads() {
        let c: Card = serde_json::from_str(r#"{"id":"c1","title":"t","last_moved_by":"user",
            "created":"2026-12-11T00:00:00Z","updated":"2026-12-11T00:00:00Z"}"#).unwrap();
        assert!(c.tags.is_empty() && c.due.is_none() && c.card_type.is_none());
    }
}
