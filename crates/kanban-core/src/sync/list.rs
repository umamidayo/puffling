//! Merging two versions of a list, item by item.
use crate::model::ChecklistItem;

/// Whether the things in both lists come in another order.
fn reordered<K: PartialEq>(was: &[K], v: &[K]) -> bool {
    !was.iter().filter(|k| v.contains(k)).eq(v.iter().filter(|k| was.contains(k)))
}

/// What `stays` of both lists, in the board's order, or in mine when only I moved things. What only the other
/// list has goes after the one it follows there, or to the end.
fn order<K: PartialEq + Clone>(was: &[K], mine: &[K], now: &[K], stays: impl Fn(&K) -> bool) -> Vec<K> {
    let (lead, other) = if reordered(was, mine) && !reordered(was, now) { (mine, now) } else { (now, mine) };
    let mut out: Vec<K> = lead.iter().filter(|k| stays(k)).cloned().collect();
    let last_shared = other.iter().rposition(|k| lead.contains(k));
    for (i, k) in other.iter().enumerate().filter(|(_, k)| stays(k)) {
        if out.contains(k) {
            continue;
        }
        let at = if last_shared.is_none_or(|l| i > l) {
            out.len()
        } else {
            other[..i].iter().rev().find_map(|p| out.iter().position(|o| o == p)).map_or(0, |p| p + 1)
        };
        out.insert(at, k.clone());
    }
    out
}

/// Longer lists aren't merged: that takes time with the square of their length, also on the server.
pub const MAX_MERGED: usize = 1000;

/// Tags, people and links: what either person added or removed counts.
pub fn merge_set(was: &[String], mine: &[String], now: &[String]) -> Vec<String> {
    order(was, mine, now, |k| !was.contains(k) || (mine.contains(k) && now.contains(k)))
}

/// Which item of `was` each item of `list` is: by id, or by text when one of them has none.
fn same_items(was: &[ChecklistItem], list: &[ChecklistItem]) -> Vec<Option<usize>> {
    let mut found: Vec<Option<usize>> = list.iter().map(|i| was.iter().position(|w| w.id.is_some() && w.id == i.id)).collect();
    let mut used = vec![false; was.len()];
    found.iter().flatten().for_each(|w| used[*w] = true);
    for (n, item) in list.iter().enumerate() {
        if found[n].is_none() {
            found[n] = (0..was.len()).find(|w| !used[*w] && was[*w].text == item.text && (item.id.is_none() || was[*w].id.is_none()));
            found[n].iter().for_each(|w| used[*w] = true);
        }
    }
    found
}

/// Each item's words and tick merged on their own. An item one person removed comes back only if the other
/// changed its words.
pub fn merge_checklist(was: &[ChecklistItem], mine: &[ChecklistItem], now: &[ChecklistItem]) -> Vec<ChecklistItem> {
    // An item is known by its place in `was`, or else by its place in the list that added it.
    #[derive(Clone, PartialEq)]
    enum Key {
        Was(usize),
        Mine(usize),
        Now(usize),
    }
    let (in_mine, in_now) = (same_items(was, mine), same_items(was, now));
    let now_keys: Vec<Key> = in_now.iter().enumerate().map(|(i, w)| w.map_or(Key::Now(i), Key::Was)).collect();
    let mine_keys: Vec<Key> = in_mine
        .iter()
        .enumerate()
        .map(|(i, w)| match w {
            Some(w) => Key::Was(*w),
            // Both added it: the same change come round again.
            None => (0..now.len()).find(|n| in_now[*n].is_none() && mine[i].id.is_some() && now[*n].id == mine[i].id).map_or(Key::Mine(i), Key::Now),
        })
        .collect();
    let was_keys: Vec<Key> = (0..was.len()).map(Key::Was).collect();
    let of = |list: &'_ [ChecklistItem], keys: &[Key], k: &Key| keys.iter().position(|x| x == k).map(|i| list[i].clone());
    let both = |k: &Key| (of(mine, &mine_keys, k), of(now, &now_keys, k));
    let stays = |k: &Key| match (k, both(k)) {
        (Key::Was(w), (Some(one), None) | (None, Some(one))) => one.text != was[*w].text,
        (_, (a, b)) => a.is_some() || b.is_some(),
    };
    let merged = |k: &Key| match (k, both(k)) {
        (Key::Was(w), (Some(m), Some(n))) => {
            let w = &was[*w];
            Some(ChecklistItem {
                text: if m.text != w.text { m.text } else { n.text },
                done: if m.done != w.done { m.done } else { n.done },
                id: n.id.or(m.id).or_else(|| w.id.clone()),
            })
        }
        (Key::Was(w), (one, None) | (None, one)) => one.map(|i| ChecklistItem { id: i.id.or_else(|| was[*w].id.clone()), ..i }),
        (_, (m, n)) => m.or(n),
    };
    order(&was_keys, &mine_keys, &now_keys, stays).iter().filter_map(merged).collect()
}

/// The items of `now` whose words `mine` replaces with other ones, both unlike `was`.
pub fn reworded(was: &[ChecklistItem], mine: &[ChecklistItem], now: &[ChecklistItem]) -> Vec<ChecklistItem> {
    let of = |list: &[ChecklistItem], i: &ChecklistItem| list.iter().find(|x| x.id.is_some() && x.id == i.id).map(|x| x.text.clone());
    let both = |n: &&ChecklistItem| {
        of(was, n).zip(of(mine, n)).is_some_and(|(w, m)| w != n.text && m != n.text && m != w)
    };
    now.iter().filter(both).cloned().collect()
}

/// Gives items that have none an id, so that they can be told apart later.
pub fn give_ids(list: &mut [ChecklistItem]) {
    for item in list.iter_mut().filter(|i| i.id.is_none()) {
        item.id = Some(crate::ids::new_id());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(was: &str, mine: &str, now: &str) -> String {
        let v = |s: &str| s.split_whitespace().map(String::from).collect::<Vec<_>>();
        merge_set(&v(was), &v(mine), &v(now)).join(" ")
    }

    #[test]
    fn both_add_and_remove() {
        assert_eq!(set("x", "x a", "x b"), "x b a");
        assert_eq!(set("x y", "y", "x y b"), "y b");
        assert_eq!(set("x y", "x y a", "y"), "y a");
        assert_eq!(set("x", "x a", "x a"), "x a");
        assert_eq!(set("x y", "x a y", "x y b"), "x a y b", "after the one it follows");
        assert_eq!(set("x", "a x", "x b"), "a x b", "first stays first");
        assert_eq!(set("", "a", ""), "a");
        assert_eq!(set("x y z", "z y x", "x y z"), "z y x");
        assert_eq!(set("x y z", "z y x", "x y z b"), "z y x b");
        assert_eq!(set("x y z", "z y x", "y x z"), "y x z", "both moved things: the board's order stays");
    }

    /// `1:text` is an item with an id, `text` one without; `!` at the end is ticked.
    fn list(s: &str) -> Vec<ChecklistItem> {
        s.split_whitespace()
            .map(|w| {
                let (w, done) = w.strip_suffix('!').map_or((w, false), |w| (w, true));
                let (id, text) = w.split_once(':').map_or((None, w), |(i, t)| (Some(i.to_string()), t));
                ChecklistItem { id, ..ChecklistItem::new(text.into(), done) }
            })
            .collect()
    }
    fn check(was: &str, mine: &str, now: &str) -> String {
        let merged = merge_checklist(&list(was), &list(mine), &list(now));
        let word = |i: &ChecklistItem| format!("{}{}{}", i.id.as_ref().map_or(String::new(), |i| format!("{i}:")), i.text, if i.done { "!" } else { "" });
        merged.iter().map(word).collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn two_people_tick_two_items() {
        assert_eq!(check("1:a 2:b", "1:a! 2:b", "1:a 2:b!"), "1:a! 2:b!");
        assert_eq!(check("1:a!", "1:a", "1:a! 2:b"), "1:a 2:b");
    }

    #[test]
    fn tick_and_rename_of_one_item_both_count() {
        assert_eq!(check("1:a", "1:a!", "1:A"), "1:A!");
        assert_eq!(check("1:a", "1:mine", "1:now"), "1:mine", "the last one counts");
    }

    #[test]
    fn twins_without_ids_stay_apart() {
        assert_eq!(check("t t", "t t!", "t t"), "t t!");
        assert_eq!(check("t t", "t t!", "t t x"), "t t! x");
        assert_eq!(check("t t", "t", "t t"), "t");
        assert_eq!(check("1:t 2:t", "1:t 2:t!", "2:t 1:t"), "2:t! 1:t");
    }

    #[test]
    fn an_ai_that_drops_the_ids_changes_the_same_items() {
        assert_eq!(check("1:a 2:b", "a! b c", "1:a 2:b!"), "1:a! 2:b! c");
        assert_eq!(check("1:t 2:t", "t t!", "1:t 2:t"), "1:t 2:t!");
    }

    #[test]
    fn a_list_gets_its_ids_from_the_first_to_change_it() {
        assert_eq!(check("a b", "1:a! 2:b", "3:a 4:b!"), "3:a! 4:b!");
    }

    #[test]
    fn a_removed_item_stays_removed_unless_reworded() {
        assert_eq!(check("1:a 2:b", "1:a 2:b!", "1:a"), "1:a");
        assert_eq!(check("1:a 2:b", "1:a", "1:a 2:b!"), "1:a");
        assert_eq!(check("1:a 2:b", "1:a 2:B", "1:a"), "1:a 2:B");
        assert_eq!(check("1:a 2:b", "1:a", "1:a 2:B"), "1:a 2:B");
    }

    #[test]
    fn reordering_survives_a_tick() {
        assert_eq!(check("1:a 2:b 3:c", "3:c 1:a 2:b", "1:a! 2:b 3:c"), "3:c 1:a! 2:b");
    }

    #[test]
    fn new_ids_differ() {
        let mut l = list("a 1:b c");
        give_ids(&mut l);
        assert_eq!(l[1].id.as_deref(), Some("1"));
        assert!(l[0].id.is_some() && l[2].id.is_some() && l[0].id != l[2].id);
    }
}
