//! The card filter shared by Claude's `search_cards` and the filter bar (stage 4).
use crate::model::{Author, Card, Settings};
use std::ops::Range;
use jiff::civil::Date;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DueFilter {
    Overdue,
    Next7Days,
    NoDate,
}

/// Fields are ANDed; values within one list are ORed. Lists hold entry ids; `None` means "has none".
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Filter {
    pub text: Option<String>,
    pub priorities: Vec<Option<String>>,
    pub types: Vec<Option<String>>,
    pub tags: Vec<Option<String>>,
    pub due: Option<DueFilter>,
    /// Ids of people on a shared board; the card is for one of them.
    pub people: Vec<String>,
    pub touched_by_claude: bool,
}

impl Filter {
    /// Whether anything narrows the cards (blank search text doesn't).
    pub fn is_active(&self) -> bool {
        self.text.as_deref().is_some_and(|t| !t.trim().is_empty())
            || !self.priorities.is_empty()
            || !self.types.is_empty()
            || !self.tags.is_empty()
            || self.due.is_some()
            || !self.people.is_empty()
            || self.touched_by_claude
    }
}

/// Case-insensitive, non-overlapping matches of `needle` in `haystack`, as byte ranges of `haystack`.
/// Compares char by char, so a lowercase form of a different length can't misplace a range.
pub fn find_ranges(haystack: &str, needle: &str) -> Vec<Range<usize>> {
    scan(haystack, needle, false)
}

/// Matches of `needle`; with `first_only` it stops at the first (all `contains` needs).
fn scan(haystack: &str, needle: &str, first_only: bool) -> Vec<Range<usize>> {
    let needle: Vec<char> = needle.trim().chars().flat_map(char::to_lowercase).collect();
    let mut out = Vec::new();
    let Some(&first) = needle.first() else { return out };
    let chars: Vec<(usize, char)> = haystack.char_indices().collect();
    let mut low = Vec::with_capacity(needle.len() + 2);
    let mut i = 0;
    while i < chars.len() {
        // Cheap reject before lowercasing a whole window.
        if chars[i].1.to_lowercase().next() != Some(first) {
            i += 1;
            continue;
        }
        // Lowercase chars from i until `needle` is covered, then check for a match.
        low.clear();
        let mut j = i;
        while low.len() < needle.len() && j < chars.len() {
            low.extend(chars[j].1.to_lowercase());
            j += 1;
        }
        if low == needle {
            let end = chars.get(j).map_or(haystack.len(), |c| c.0);
            out.push(chars[i].0..end);
            if first_only {
                break;
            }
            i = j;
        } else {
            i += 1;
        }
    }
    out
}
fn contains(haystack: &str, needle: &str) -> bool {
    !scan(haystack, needle, true).is_empty()
}

fn one_of(list: &[Option<String>], value: Option<&String>) -> bool {
    list.is_empty() || list.iter().any(|v| v.as_ref() == value)
}

/// Search text covers title, description, comments and the card's tag names.
pub fn matches(card: &Card, settings: &Settings, f: &Filter, today: Date) -> bool {
    let text_ok = f.text.as_deref().map(str::trim).filter(|t| !t.is_empty()).is_none_or(|t| {
        contains(&card.title, t)
            || contains(&card.description, t)
            || card.comments.iter().any(|c| contains(&c.text, t))
            || settings.tags.iter().any(|e| card.tags.contains(&e.id) && contains(&e.name, t))
    });
    let tags_ok = f.tags.is_empty()
        || f.tags.iter().any(|want| match want {
            None => card.tags.is_empty(),
            Some(id) => card.tags.contains(id),
        });
    let due_ok = match (f.due, card.due) {
        (None, _) => true,
        (Some(DueFilter::NoDate), d) => d.is_none(),
        (Some(_), None) => false,
        (Some(DueFilter::Overdue), Some(d)) => d < today,
        (Some(DueFilter::Next7Days), Some(d)) => d >= today && d <= today.saturating_add(jiff::Span::new().days(7)),
    };
    let claude_ok = !f.touched_by_claude || card.last_moved_by == Author::Claude || card.comments.iter().any(|c| c.author == Author::Claude);
    text_ok
        && one_of(&f.priorities, card.priority.as_ref())
        && one_of(&f.types, card.card_type.as_ref())
        && tags_ok
        && due_ok
        && (f.people.is_empty() || f.people.iter().any(|p| card.people.contains(p)))
        && claude_ok
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Author, Card, Comment};
    use jiff::civil::date;

    fn card() -> Card {
        Card::new("Fix login", jiff::Timestamp::now())
    }
    fn today() -> jiff::civil::Date {
        date(2026, 12, 11)
    }
    fn st() -> crate::model::Settings {
        let mut s = crate::model::Settings::default();
        s.tags.push(crate::model::Entry { id: "t1".into(), name: "Backend".into(), color: "violet".into(), icon: None });
        s
    }

    #[test]
    fn text_matches_comments_and_tag_names() {
        let mut c = card();
        c.tags = vec!["t1".into()];
        c.comments.push(Comment { id: "k".into(), author: Author::User, text: "ask Dana".into(), at: jiff::Timestamp::now(), who: None });
        let f = |t: &str| Filter { text: Some(t.into()), ..Filter::default() };
        assert!(matches(&c, &st(), &f("dana"), today()));
        assert!(matches(&c, &st(), &f("backend"), today()));
        assert!(!matches(&c, &st(), &f("frontend"), today()));
    }

    #[test]
    fn ranges_case_insensitive() {
        assert_eq!(find_ranges("Fix login, LOGIN page", "login"), vec![4..9, 11..16]);
    }

    #[test]
    fn ranges_respect_char_boundaries() {
        for (h, n) in [("İstanbul", "i"), ("Straẞe", "ß"), ("café Café", "CAFÉ"), ("", "x"), ("abc", "")] {
            for r in find_ranges(h, n) {
                assert!(h.is_char_boundary(r.start) && h.is_char_boundary(r.end), "{h} {n} {r:?}");
            }
        }
        assert_eq!(find_ranges("café Café", "CAFÉ").len(), 2);
        assert!(find_ranges("abc", "").is_empty());
    }

    #[test]
    fn is_active() {
        assert!(!Filter::default().is_active());
        assert!(!Filter { text: Some("  ".into()), ..Default::default() }.is_active());
        assert!(Filter { touched_by_claude: true, ..Default::default() }.is_active());
    }

    #[test]
    fn empty_filter_matches_all() {
        assert!(matches(&card(), &st(), &Filter::default(), today()));
    }

    #[test]
    fn text_matches_title_or_description_case_insensitive() {
        let mut c = card();
        c.description = "Breaks on SAFARI".into();
        let f = |t: &str| Filter { text: Some(t.into()), ..Filter::default() };
        assert!(matches(&c, &st(), &f("LOGIN"), today()));
        assert!(matches(&c, &st(), &f("safari"), today()));
        assert!(!matches(&c, &st(), &f("logout"), today()));
    }

    #[test]
    fn priority_none_means_no_priority() {
        let f = Filter { priorities: vec![None], ..Filter::default() };
        let mut c = card();
        assert!(matches(&c, &st(), &f, today()));
        c.priority = Some("p1".into());
        assert!(!matches(&c, &st(), &f, today()));
    }

    #[test]
    fn lists_or_within_and_across() {
        let f = Filter { types: vec![Some("t1".into()), Some("t2".into())], tags: vec![Some("g1".into())], ..Filter::default() };
        let mut c = card();
        c.card_type = Some("t2".into());
        c.tags = vec!["g0".into(), "g1".into()];
        assert!(matches(&c, &st(), &f, today()));
        c.tags = vec!["g0".into()];
        assert!(!matches(&c, &st(), &f, today()));
        let none_tag = Filter { tags: vec![None], ..Filter::default() };
        c.tags.clear();
        assert!(matches(&c, &st(), &none_tag, today()));
    }

    #[test]
    fn due_filters() {
        let f = |d| Filter { due: Some(d), ..Filter::default() };
        let mut c = card();
        assert!(matches(&c, &st(), &f(DueFilter::NoDate), today()));
        c.due = Some(date(2026, 12, 10));
        assert!(matches(&c, &st(), &f(DueFilter::Overdue), today()));
        assert!(!matches(&c, &st(), &f(DueFilter::NoDate), today()));
        c.due = Some(date(2026, 12, 18));
        assert!(matches(&c, &st(), &f(DueFilter::Next7Days), today()));
        assert!(!matches(&c, &st(), &f(DueFilter::Overdue), today()));
        c.due = Some(date(2026, 12, 19));
        assert!(!matches(&c, &st(), &f(DueFilter::Next7Days), today()));
    }

    #[test]
    fn touched_by_claude_via_move_or_comment() {
        let f = Filter { touched_by_claude: true, ..Filter::default() };
        let mut c = card();
        assert!(!matches(&c, &st(), &f, today()));
        c.last_moved_by = Author::Claude;
        assert!(matches(&c, &st(), &f, today()));
        c.last_moved_by = Author::User;
        c.comments.push(Comment { id: "c".into(), author: Author::Claude, text: "hi".into(), at: jiff::Timestamp::now(), who: None });
        assert!(matches(&c, &st(), &f, today()));
    }
}
