//! Swimlanes: grouping a board's cards into rows by priority, type or first tag.
use crate::model::{Card, EntryKind, LaneBy, Settings};
use crate::ops::CardPatch;

#[derive(Debug, Clone, PartialEq)]
pub struct Lane {
    /// The entry id, or `None` for the lane of cards without one.
    pub key: Option<String>,
    pub name: String,
}

fn kind(by: LaneBy) -> (EntryKind, &'static str) {
    match by {
        LaneBy::Priority => (EntryKind::Priority, "No priority"),
        LaneBy::Type => (EntryKind::Type, "No type"),
        LaneBy::Tag => (EntryKind::Tag, "No tag"),
    }
}

/// The lanes in settings order, then the "No …" lane.
pub fn lanes(settings: &Settings, by: LaneBy) -> Vec<Lane> {
    let (k, none) = kind(by);
    let mut out: Vec<Lane> = settings.list(k).iter().map(|e| Lane { key: Some(e.id.clone()), name: e.name.clone() }).collect();
    out.push(Lane { key: None, name: none.into() });
    out
}

/// The card's lane key. An id whose entry was deleted counts as none (archived cards keep such ids
/// and bring them back on restore), so the card shows in the "No …" lane instead of in no lane.
pub fn lane_of<'a>(card: &'a Card, settings: &Settings, by: LaneBy) -> Option<&'a String> {
    let known = |id: &&String| settings.list(kind(by).0).iter().any(|e| e.id == **id);
    match by {
        LaneBy::Priority => card.priority.as_ref().filter(known),
        LaneBy::Type => card.card_type.as_ref().filter(known),
        LaneBy::Tag => card.tags.iter().find(known),
    }
}

/// The change that puts `card` in lane `key`. For tags, `key` becomes the first tag (the others
/// keep their order) and the "No tag" lane clears them all.
pub fn lane_patch(card: &Card, by: LaneBy, key: Option<&str>) -> CardPatch {
    let key = key.map(str::to_string);
    match by {
        LaneBy::Priority => CardPatch { priority: Some(key), ..Default::default() },
        LaneBy::Type => CardPatch { card_type: Some(key), ..Default::default() },
        LaneBy::Tag => {
            let tags = match key {
                None => Vec::new(),
                Some(k) => std::iter::once(k.clone()).chain(card.tags.iter().filter(|t| **t != k).cloned()).collect(),
            };
            CardPatch { tags: Some(tags), ..Default::default() }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Card, Entry, LaneBy, Layout, Settings};

    fn entry(id: &str, name: &str) -> Entry {
        Entry { id: id.into(), name: name.into(), color: "violet".into(), icon: None }
    }
    fn settings() -> Settings {
        Settings {
            priorities: vec![entry("p1", "High"), entry("p2", "Low")],
            tags: vec![entry("a", "A"), entry("b", "B"), entry("c", "C")],
            ..Default::default()
        }
    }

    #[test]
    fn lane_of_ignores_deleted_entries() {
        let mut c = Card::new("x", jiff::Timestamp::now());
        c.priority = Some("gone".into());
        c.tags = vec!["gone".into(), "c".into()];
        assert_eq!(lane_of(&c, &settings(), LaneBy::Priority), None);
        assert_eq!(lane_of(&c, &settings(), LaneBy::Tag).map(String::as_str), Some("c"));
    }

    #[test]
    fn lanes_in_settings_order_then_none() {
        let l = lanes(&settings(), LaneBy::Priority);
        let names: Vec<&str> = l.iter().map(|l| l.name.as_str()).collect();
        assert_eq!(names, ["High", "Low", "No priority"]);
        assert_eq!(l[0].key.as_deref(), Some("p1"));
        assert_eq!(l[2].key, None);
        assert_eq!(lanes(&settings(), LaneBy::Tag).last().unwrap().name, "No tag");
        assert_eq!(lanes(&settings(), LaneBy::Type).last().unwrap().name, "No type");
    }

    #[test]
    fn lane_of_uses_first_tag() {
        let mut c = Card::new("x", jiff::Timestamp::now());
        c.tags = vec!["b".into(), "a".into()];
        c.priority = Some("p2".into());
        assert_eq!(lane_of(&c, &settings(), LaneBy::Tag).map(String::as_str), Some("b"));
        assert_eq!(lane_of(&c, &settings(), LaneBy::Priority).map(String::as_str), Some("p2"));
        assert_eq!(lane_of(&c, &settings(), LaneBy::Type), None);
    }

    #[test]
    fn tag_patch_moves_tag_first_and_none_clears() {
        let mut c = Card::new("x", jiff::Timestamp::now());
        c.tags = vec!["a".into(), "b".into(), "c".into()];
        let v = |v: &[&str]| Some(v.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        assert_eq!(lane_patch(&c, LaneBy::Tag, Some("c")).tags, v(&["c", "a", "b"]));
        assert_eq!(lane_patch(&c, LaneBy::Tag, Some("z")).tags, v(&["z", "a", "b", "c"]));
        assert_eq!(lane_patch(&c, LaneBy::Tag, None).tags, Some(vec![]));
        assert_eq!(lane_patch(&c, LaneBy::Priority, Some("p1")).priority, Some(Some("p1".into())));
        assert_eq!(lane_patch(&c, LaneBy::Type, None).card_type, Some(None));
    }

    #[test]
    fn old_layout_json_without_swimlanes_loads() {
        let l: Layout = serde_json::from_str(r#"{"mode":"row","per_row":3,"card_width":"m","card_height":"comfortable"}"#).unwrap();
        assert_eq!(l.swimlanes, None);
    }
}
