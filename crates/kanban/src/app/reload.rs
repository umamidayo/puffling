//! What changed when a board is reloaded from disk, and who changed it.
use kanban_core::activity::ActivityEntry;
use kanban_core::model::{Author, Board, Card};
use std::collections::HashMap;

/// Cards that are new, changed, moved to another column, or reordered among the cards that stayed.
/// A card that only shifted because a neighbour left or arrived is not counted.
pub fn changed_cards(old: &Board, new: &Board) -> Vec<String> {
    let place = |b: &Board| -> HashMap<String, (String, Card)> {
        b.columns.iter().flat_map(|c| c.cards.iter().map(|k| (k.id.clone(), (c.id.clone(), k.clone())))).collect()
    };
    let (before, after) = (place(old), place(new));
    // Relative order of the cards that stayed in the same column, per column.
    let stayed = |b: &Board, col: &str| -> Vec<String> {
        b.columns.iter().find(|c| c.id == col).map_or(Vec::new(), |c| {
            c.cards.iter().filter(|k| before.get(&k.id).zip(after.get(&k.id)).is_some_and(|(x, y)| x.0 == y.0)).map(|k| k.id.clone()).collect()
        })
    };
    let mut out = Vec::new();
    for col in &new.columns {
        let (was, now) = (stayed(old, &col.id), stayed(new, &col.id));
        for k in &col.cards {
            let changed = match before.get(&k.id) {
                None => true,
                Some((c, prev)) => *c != col.id || prev != k || was.iter().position(|x| *x == k.id) != now.iter().position(|x| *x == k.id),
            };
            if changed {
                out.push(k.id.clone());
            }
        }
    }
    out
}

/// Cards of `old` that are in another column in `new`, or gone.
pub fn left_their_column(old: &Board, new: &Board) -> Vec<String> {
    let column = |b: &Board, id: &str| b.find_card(id).map(|(c, _)| b.columns[c].id.clone());
    old.columns.iter().flat_map(|c| c.cards.iter().map(move |k| (c, k))).filter(|(c, k)| column(new, &k.id).as_ref() != Some(&c.id)).map(|(_, k)| k.id.clone()).collect()
}

pub enum Source {
    /// Only this app wrote: already on screen.
    Own,
    /// One's own AI's entries among the new ones.
    Claude(Vec<ActivityEntry>),
    /// Others on a shared board, or oneself on another computer.
    Others,
    /// Another app, a sync, a hand edit.
    Outside,
}

/// `me`: who one is on a shared board.
pub fn classify(new_entries: &[ActivityEntry], own_write_id: &str, me: Option<&str>) -> Source {
    let claude: Vec<ActivityEntry> = new_entries.iter().filter(|e| e.by == Author::Claude && e.who.as_deref() == me).cloned().collect();
    if !claude.is_empty() {
        Source::Claude(claude)
    } else if !new_entries.is_empty() && new_entries.iter().all(|e| e.write_id == own_write_id) {
        Source::Own
    } else if me.is_some() {
        Source::Others
    } else {
        Source::Outside
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kanban_core::ops::Op;

    fn board() -> Board {
        let mut b = Board {
            id: "b".into(), name: "B".into(), icon: None, color: None, settings: Default::default(), layout: Default::default(), looks: Default::default(),
            columns: kanban_core::presets::default_columns(),
        };
        let now = jiff::Timestamp::now();
        for (i, t) in ["a", "b", "c"].iter().enumerate() {
            let mut c = Card::new(t, now);
            c.id = t.to_string();
            b.columns[0].cards.insert(i, c);
        }
        b
    }

    fn entry(by: Author, write_id: &str) -> ActivityEntry {
        ActivityEntry {
            id: "e".into(), at: jiff::Timestamp::now(), by, who: None, write_id: write_id.into(), text: "t".into(), card_id: None,
            kind: "remove_card".into(), op: Op::RemoveCard { card_id: "a".into() }, inverse: None, undoes: None, ai: None,
        }
    }

    #[test]
    fn changed_cards_detects_move_edit_and_new() {
        let old = board();
        let mut new = old.clone();
        assert!(changed_cards(&old, &new).is_empty());
        let a = new.columns[0].cards.remove(0);
        new.columns[1].cards.push(a);
        new.columns[0].cards[1].title = "C!".into();
        let mut d = Card::new("d", jiff::Timestamp::now());
        d.id = "d".into();
        new.columns[2].cards.push(d);
        let mut got = changed_cards(&old, &new);
        got.sort();
        // "b" shifted up a slot only because "a" left: not highlighted.
        assert_eq!(got, ["a", "c", "d"]);
        assert_eq!(left_their_column(&old, &new), ["a"]);
    }

    #[test]
    fn classify_own_claude_outside() {
        assert!(matches!(classify(&[entry(Author::User, "me")], "me", None), Source::Own));
        assert!(matches!(classify(&[entry(Author::User, "me"), entry(Author::Claude, "mcp")], "me", None), Source::Claude(e) if e.len() == 1));
        assert!(matches!(classify(&[entry(Author::User, "other-gui")], "me", None), Source::Outside));
        assert!(matches!(classify(&[], "me", None), Source::Outside));
    }

    #[test]
    fn someone_elses_ai_isnt_mine() {
        let by = |by, who: &str, write| ActivityEntry { who: Some(who.into()), ..entry(by, write) };
        let of = |e: &[ActivityEntry]| classify(e, "me", Some("robin"));
        assert!(matches!(of(&[by(Author::Claude, "sam", "x")]), Source::Others));
        assert!(matches!(of(&[by(Author::Claude, "sam", "x"), by(Author::Claude, "robin", "mcp")]), Source::Claude(e) if e.len() == 1));
        assert!(matches!(of(&[by(Author::User, "robin", "me")]), Source::Own));
        assert!(matches!(of(&[by(Author::User, "robin", "me"), by(Author::User, "sam", "x")]), Source::Others));
        assert!(matches!(of(&[by(Author::User, "robin", "laptop")]), Source::Others));
        assert!(matches!(of(&[]), Source::Others));
    }
}
