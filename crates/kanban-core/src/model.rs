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
    /// Tells it apart from the others when two people change the list, on a shared board.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
}

impl ChecklistItem {
    pub fn new(text: String, done: bool) -> ChecklistItem {
        ChecklistItem { text, done, id: None }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Comment {
    pub id: String,
    pub author: Author,
    pub text: String,
    pub at: Timestamp,
    /// The person's id, on a shared board.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub who: Option<String>,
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
    /// Pages of the board by title, and web addresses ([`is_web`]). Older boards have one `linked_doc`.
    #[serde(default, alias = "linked_doc", deserialize_with = "links")]
    pub links: Vec<String>,
    /// Ids of the people it's for, on a shared board.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub people: Vec<String>,
    #[serde(default)]
    pub last_moved_by: Author,
    /// Whose move it was, on a shared board.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_moved_who: Option<String>,
    pub created: Timestamp,
    pub updated: Timestamp,
}

/// A list of links, or what was one `linked_doc`: a title or `null`.
pub(crate) fn links<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<String>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Links {
        Many(Vec<String>),
        One(Option<String>),
    }
    Ok(match Links::deserialize(d)? {
        Links::Many(v) => v,
        Links::One(v) => v.into_iter().collect(),
    })
}

/// Whether a link is a web address: the only kind that's ever handed to the browser. No page title is one.
pub fn is_web(link: &str) -> bool {
    let after = |p: &str| link.get(..p.len()).filter(|s| s.eq_ignore_ascii_case(p)).map(|_| &link[p.len()..]);
    let rest = after("https://").or_else(|| after("http://"));
    rest.is_some_and(|r| r.starts_with(char::is_alphanumeric)) && !link.contains(|c: char| c.is_whitespace() || c.is_control() || "\"<>".contains(c))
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
            links: Vec::new(),
            people: Vec::new(),
            last_moved_by: Author::User,
            last_moved_who: None,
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
    /// How pages and folders of pages look in the list, by `look_key`. What isn't here looks plain.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub looks: std::collections::BTreeMap<String, DocLook>,
    #[serde(default)]
    pub columns: Vec<Column>,
}

/// The icon and color of a doc page or a folder.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct DocLook {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    /// A palette name or `#rrggbb`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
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
    fn one_linked_doc_becomes_a_list() {
        let mut card = serde_json::to_value(Card::new("T", Timestamp::now())).unwrap();
        let read = |c: &serde_json::Value| serde_json::from_value::<Card>(c.clone()).unwrap().links;
        card.as_object_mut().unwrap().remove("links");
        assert!(read(&card).is_empty());
        for (old, new) in [(serde_json::json!(null), vec![]), (serde_json::json!("Guide"), vec!["Guide"])] {
            card["linked_doc"] = old.clone();
            assert_eq!(read(&card), new);
            // Undo still knows what it was.
            let patch: crate::ops::CardPatch = serde_json::from_value(serde_json::json!({ "linked_doc": old })).unwrap();
            assert_eq!(patch.links, Some(new.iter().map(|s| s.to_string()).collect()));
        }
        let patch = crate::ops::CardPatch { links: Some(vec!["A".into(), "https://x.y".into()]), ..Default::default() };
        assert_eq!(serde_json::from_value::<crate::ops::CardPatch>(serde_json::to_value(&patch).unwrap()).unwrap(), patch);
        assert_eq!(serde_json::from_str::<crate::ops::CardPatch>("{}").unwrap().links, None);
    }

    #[test]
    fn a_local_board_is_saved_as_before() {
        let saved = concat!(
            r#"{"id":"b","name":"Trip","icon":null,"settings":{"priorities":[],"types":[],"tags":[]},"#,
            r#""layout":LAYOUT,"columns":[{"id":"c","name":"To do","color":"blue","icon":null,"wip_limit":null,"cards":[{"#,
            r#""id":"k","title":"Fly","description":"","type":null,"priority":null,"tags":["t"],"color":null,"due":"2027-01-02","#,
            r#""checklist":[{"text":"x","done":true}],"comments":[{"id":"m","author":"claude","text":"hi","at":"2026-12-13T10:00:00Z"}],"#,
            r#""links":[],"last_moved_by":"claude","created":"2026-12-13T10:00:00Z","updated":"2026-12-13T10:00:00Z"}]}]}"#,
        )
        .replace("LAYOUT", &serde_json::to_string(&Layout::default()).unwrap());
        let board: Board = serde_json::from_str(&saved).unwrap();
        assert_eq!(serde_json::to_string(&board).unwrap(), saved);
    }

    #[test]
    fn only_web_addresses_are_web() {
        for good in ["https://docs.rs/iced?x=1#y", "http://localhost:80", "HTTPS://Example.com"] {
            assert!(is_web(good), "{good}");
        }
        for bad in ["Guide", "file:///c:/windows", "javascript:alert(1)", "https://", "https:///x", "https://a b", "https://a\"b", "é", "www.x.y"] {
            assert!(!is_web(bad), "{bad}");
        }
    }

    #[test]
    fn board_round_trips_json() {
        let now = jiff::Timestamp::now();
        let mut b = Board {
            id: "b1".into(), name: "x".into(), icon: None, color: None,
            settings: crate::presets::Preset::Software.settings(),
            layout: Layout::default(), looks: Default::default(),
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
