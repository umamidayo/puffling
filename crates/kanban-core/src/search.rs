//! The card filter shared by Claude's `search_cards` and the filter bar (stage 4).
use crate::model::{Author, Card};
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
    pub touched_by_claude: bool,
}

fn one_of(list: &[Option<String>], value: Option<&String>) -> bool {
    list.is_empty() || list.iter().any(|v| v.as_ref() == value)
}

pub fn matches(card: &Card, f: &Filter, today: Date) -> bool {
    let text_ok = f.text.as_deref().map(str::trim).filter(|t| !t.is_empty()).is_none_or(|t| {
        let t = t.to_lowercase();
        card.title.to_lowercase().contains(&t) || card.description.to_lowercase().contains(&t)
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

    #[test]
    fn empty_filter_matches_all() {
        assert!(matches(&card(), &Filter::default(), today()));
    }

    #[test]
    fn text_matches_title_or_description_case_insensitive() {
        let mut c = card();
        c.description = "Breaks on SAFARI".into();
        let f = |t: &str| Filter { text: Some(t.into()), ..Filter::default() };
        assert!(matches(&c, &f("LOGIN"), today()));
        assert!(matches(&c, &f("safari"), today()));
        assert!(!matches(&c, &f("logout"), today()));
    }

    #[test]
    fn priority_none_means_no_priority() {
        let f = Filter { priorities: vec![None], ..Filter::default() };
        let mut c = card();
        assert!(matches(&c, &f, today()));
        c.priority = Some("p1".into());
        assert!(!matches(&c, &f, today()));
    }

    #[test]
    fn lists_or_within_and_across() {
        let f = Filter { types: vec![Some("t1".into()), Some("t2".into())], tags: vec![Some("g1".into())], ..Filter::default() };
        let mut c = card();
        c.card_type = Some("t2".into());
        c.tags = vec!["g0".into(), "g1".into()];
        assert!(matches(&c, &f, today()));
        c.tags = vec!["g0".into()];
        assert!(!matches(&c, &f, today()));
        let none_tag = Filter { tags: vec![None], ..Filter::default() };
        c.tags.clear();
        assert!(matches(&c, &none_tag, today()));
    }

    #[test]
    fn due_filters() {
        let f = |d| Filter { due: Some(d), ..Filter::default() };
        let mut c = card();
        assert!(matches(&c, &f(DueFilter::NoDate), today()));
        c.due = Some(date(2026, 12, 10));
        assert!(matches(&c, &f(DueFilter::Overdue), today()));
        assert!(!matches(&c, &f(DueFilter::NoDate), today()));
        c.due = Some(date(2026, 12, 18));
        assert!(matches(&c, &f(DueFilter::Next7Days), today()));
        assert!(!matches(&c, &f(DueFilter::Overdue), today()));
        c.due = Some(date(2026, 12, 19));
        assert!(!matches(&c, &f(DueFilter::Next7Days), today()));
    }

    #[test]
    fn touched_by_claude_via_move_or_comment() {
        let f = Filter { touched_by_claude: true, ..Filter::default() };
        let mut c = card();
        assert!(!matches(&c, &f, today()));
        c.last_moved_by = Author::Claude;
        assert!(matches(&c, &f, today()));
        c.last_moved_by = Author::User;
        c.comments.push(Comment { id: "c".into(), author: Author::Claude, text: "hi".into(), at: jiff::Timestamp::now() });
        assert!(matches(&c, &f, today()));
    }
}
