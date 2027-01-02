//! Id-or-name lookups for everything a tool can address. Errors are user-facing sentences.
use kanban_core::model::{Board, EntryKind, Settings};
use kanban_core::store::Store;

/// `what` names the kind ("board"); `items` are (id, name). The id wins, then a case-insensitive name.
fn pick<'a>(what: &str, key: &str, items: impl Iterator<Item = (&'a str, &'a str)> + Clone) -> Result<String, String> {
    if let Some((id, _)) = items.clone().find(|(id, _)| *id == key) {
        return Ok(id.to_string());
    }
    let key_l = key.trim().to_lowercase();
    let hits: Vec<&str> = items.clone().filter(|(_, n)| n.trim().to_lowercase() == key_l).map(|(id, _)| id).collect();
    match hits.as_slice() {
        [one] => Ok(one.to_string()),
        [] => {
            let names: Vec<&str> = items.map(|(_, n)| n).take(20).collect();
            let list = if names.is_empty() { "none".to_string() } else { names.join(", ") };
            Err(format!("No {what} named \"{key}\". Existing: {list}"))
        }
        many => Err(format!("Several {what}s are named \"{key}\"; use an id: {}", many.join(", "))),
    }
}

/// A visible board's id. Hidden boards behave exactly like boards that don't exist.
pub fn board(store: &Store, hidden: &[String], key: &str) -> Result<String, String> {
    let boards = store.list_boards().map_err(|e| e.to_string())?;
    pick("board", key, boards.iter().filter(|(id, _)| !hidden.contains(id)).map(|(id, n)| (id.as_str(), n.as_str())))
}

pub fn column(b: &Board, key: &str) -> Result<String, String> {
    pick("column", key, b.columns.iter().map(|c| (c.id.as_str(), c.name.as_str())))
}

/// A card on the board (not the archive), by id or title.
pub fn card(b: &Board, key: &str) -> Result<String, String> {
    pick("card", key, b.columns.iter().flat_map(|c| &c.cards).map(|k| (k.id.as_str(), k.title.as_str())))
}

pub fn kind_name(kind: EntryKind) -> &'static str {
    match kind {
        EntryKind::Priority => "priority",
        EntryKind::Type => "type",
        EntryKind::Tag => "tag",
    }
}

/// An archived card, by id or title.
pub fn archived(archive: &[kanban_core::model::ArchivedCard], key: &str) -> Result<String, String> {
    pick("archived card", key, archive.iter().map(|a| (a.card.id.as_str(), a.card.title.as_str())))
}

/// A doc page's exact title. Its name without the folder will do when only one page has it.
pub fn doc(titles: &[String], key: &str) -> Result<String, String> {
    match kanban_core::ops::docs::find(titles, key) {
        Some(t) => Ok(t.into()),
        None => pick("doc", key, titles.iter().map(|t| (t.as_str(), t.as_str()))),
    }
}

pub fn entry(s: &Settings, kind: EntryKind, key: &str) -> Result<String, String> {
    pick(kind_name(kind), key, s.list(kind).iter().map(|e| (e.id.as_str(), e.name.as_str())))
}

#[cfg(test)]
mod tests {
    use super::*;
    use kanban_core::model::{Author, Card, EntryKind};
    use kanban_core::presets::Preset;
    use kanban_core::store::Store;

    fn store() -> (tempfile::TempDir, Store) {
        let d = tempfile::tempdir().unwrap();
        let s = Store::open(d.path().to_path_buf(), Author::Claude).unwrap();
        (d, s)
    }

    #[test]
    fn id_wins_over_name() {
        let (_d, s) = store();
        let a = s.create_board("Work", Preset::Simple).unwrap();
        let b = s.create_board(&a, Preset::Simple).unwrap(); // a board *named* like a's id
        assert_eq!(board(&s, &[], &a).unwrap(), a);
        assert_eq!(board(&s, &[], "work").unwrap(), a);
        let _ = b;
    }

    #[test]
    fn name_is_case_insensitive() {
        let (_d, s) = store();
        let id = s.create_board("Work", Preset::Software).unwrap();
        let b = s.load_board(&id).unwrap().board;
        assert_eq!(column(&b, "to do").unwrap(), b.columns[0].id);
        let bug = b.settings.types.iter().find(|e| e.name.eq_ignore_ascii_case("bug")).unwrap();
        assert_eq!(entry(&b.settings, EntryKind::Type, "BUG").unwrap(), bug.id);
    }

    #[test]
    fn ambiguous_name_lists_ids() {
        let (_d, s) = store();
        let id = s.create_board("Work", Preset::Simple).unwrap();
        let mut b = s.load_board(&id).unwrap().board;
        let now = jiff::Timestamp::now();
        let (x, y) = (Card::new("Fix login", now), Card::new("fix login", now));
        let (xi, yi) = (x.id.clone(), y.id.clone());
        b.columns[0].cards.extend([x, y]);
        let err = card(&b, "Fix Login").unwrap_err();
        assert!(err.contains(&xi) && err.contains(&yi), "{err}");
        assert_eq!(card(&b, &xi).unwrap(), xi);
        assert!(card(&b, "nothing").unwrap_err().starts_with("No card"));
    }

    #[test]
    fn hidden_board_is_unknown() {
        let (_d, s) = store();
        s.create_board("Work", Preset::Simple).unwrap();
        let secret = s.create_board("Secret", Preset::Simple).unwrap();
        let hidden = vec![secret.clone()];
        let by_name = board(&s, &hidden, "Secret").unwrap_err();
        let unknown = board(&s, &hidden, "Nope").unwrap_err();
        assert_eq!(by_name.replace("Secret", "Nope"), unknown);
        assert!(!by_name.contains(&secret));
        assert!(board(&s, &hidden, &secret).is_err());
        assert!(!unknown.contains("Secret"), "the error lists only visible boards: {unknown}");
    }
}
