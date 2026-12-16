//! The board's filters: priority, type, tag, due date and "Touched by Claude" (shown as the Filter menu).
use super::{App, Message};
use crate::widgets::controls::action;
use iced::Element;
use kanban_core::model::{Entry, Settings};
use kanban_core::search::{DueFilter, Filter};

#[derive(Debug, Clone)]
pub enum Msg {
    Priority(Option<String>),
    Type(Option<String>),
    Tag(Option<String>),
    /// Picks a due filter; picking the active one clears it.
    Due(DueFilter),
    /// Shows cards for them too, or no longer.
    Person(String),
    Claude,
    Clear,
    /// The search too.
    ClearAll,
}

fn toggle(list: &mut Vec<Option<String>>, v: Option<String>) {
    match list.iter().position(|x| *x == v) {
        Some(i) => {
            list.remove(i);
        }
        None => list.push(v),
    }
}

/// How many panel filters are set (search text not counted).
pub fn active_count(f: &Filter) -> usize {
    f.priorities.len() + f.types.len() + f.tags.len() + f.people.len() + usize::from(f.due.is_some()) + usize::from(f.touched_by_claude)
}

/// Drop filter values whose entry no longer exists, so no filter is left without a chip to clear it.
/// `people`: who is in the team.
pub fn prune(f: &mut Filter, settings: &Settings, people: &[String]) {
    f.people.retain(|p| people.contains(p));
    let keep = |list: &mut Vec<Option<String>>, entries: &[Entry]| list.retain(|v| v.as_ref().is_none_or(|id| entries.iter().any(|e| e.id == *id)));
    keep(&mut f.priorities, &settings.priorities);
    keep(&mut f.types, &settings.types);
    keep(&mut f.tags, &settings.tags);
}

/// The button that brings back what the search and the filters hide.
pub fn clear_search<'a>(app: &App) -> Element<'a, Message> {
    action("x", if active_count(&app.filter) > 0 { "Clear filters" } else { "Clear search" }).on_press(Message::Filter(Msg::ClearAll)).into()
}

impl App {
    pub(super) fn filter_msg(&mut self, m: Msg) {
        let f = &mut self.filter;
        match m {
            Msg::Priority(v) => toggle(&mut f.priorities, v),
            Msg::Type(v) => toggle(&mut f.types, v),
            Msg::Tag(v) => toggle(&mut f.tags, v),
            Msg::Due(d) => f.due = (f.due != Some(d)).then_some(d),
            Msg::Person(p) => match f.people.iter().position(|x| *x == p) {
                Some(i) => {
                    f.people.remove(i);
                }
                None => f.people.push(p),
            },
            Msg::Claude => f.touched_by_claude = !f.touched_by_claude,
            Msg::Clear => *f = Filter { text: f.text.take(), ..Default::default() },
            Msg::ClearAll => {
                *f = Filter::default();
                self.search_focused = false;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::tests::{add_card, board, test_app};
    use crate::app::{App, Message};
    use kanban_core::model::{Author, EntryKind};
    use kanban_core::ops::{CardPatch, Op};
    use kanban_core::search::DueFilter;

    fn send(app: &mut App, m: Msg) {
        let _ = app.update(Message::Filter(m));
    }
    fn set_priority(app: &mut App, card: &str, p: Option<String>) {
        app.run_op(Op::UpdateCard { card_id: card.into(), patch: CardPatch { priority: Some(p), ..Default::default() } }).unwrap();
    }
    fn visible(app: &App) -> Vec<String> {
        board(app).columns.iter().flat_map(|c| &c.cards).filter(|c| app.is_visible(c)).map(|c| c.title.clone()).collect()
    }
    fn priority_ids(app: &App) -> Vec<String> {
        board(app).settings.priorities.iter().map(|e| e.id.clone()).collect()
    }

    #[test]
    fn priority_chip_toggles_or_within_group() {
        let (_d, mut app) = test_app();
        let p = priority_ids(&app);
        let a = add_card(&mut app, 0, "a");
        let b = add_card(&mut app, 0, "b");
        set_priority(&mut app, &a, Some(p[0].clone()));
        set_priority(&mut app, &b, Some(p[1].clone()));
        send(&mut app, Msg::Priority(Some(p[0].clone())));
        assert_eq!(visible(&app), ["a"]);
        send(&mut app, Msg::Priority(Some(p[1].clone())));
        assert_eq!(visible(&app), ["a", "b"]);
        send(&mut app, Msg::Priority(Some(p[0].clone())));
        assert_eq!(visible(&app), ["b"]);
    }

    #[test]
    fn none_chip_matches_cards_without() {
        let (_d, mut app) = test_app();
        let p = priority_ids(&app);
        let a = add_card(&mut app, 0, "a");
        add_card(&mut app, 0, "b");
        set_priority(&mut app, &a, Some(p[0].clone()));
        send(&mut app, Msg::Priority(None));
        assert_eq!(visible(&app), ["b"]);
    }

    #[test]
    fn due_choice_is_single_and_toggles_off() {
        let (_d, mut app) = test_app();
        send(&mut app, Msg::Due(DueFilter::Overdue));
        assert_eq!(app.filter.due, Some(DueFilter::Overdue));
        send(&mut app, Msg::Due(DueFilter::NoDate));
        assert_eq!(app.filter.due, Some(DueFilter::NoDate));
        send(&mut app, Msg::Due(DueFilter::NoDate));
        assert_eq!(app.filter.due, None);
    }

    #[test]
    fn clear_all_resets_panel_but_keeps_search() {
        let (_d, mut app) = test_app();
        let _ = app.update(Message::SearchChanged("x".into()));
        send(&mut app, Msg::Priority(None));
        send(&mut app, Msg::Claude);
        send(&mut app, Msg::Due(DueFilter::Overdue));
        assert_eq!(active_count(&app.filter), 3);
        send(&mut app, Msg::Clear);
        assert_eq!(active_count(&app.filter), 0);
        assert_eq!(app.filter.text.as_deref(), Some("x"));
    }

    #[test]
    fn deleted_entry_leaves_filter() {
        let (_d, mut app) = test_app();
        add_card(&mut app, 0, "a");
        let entry = kanban_core::model::Entry { id: "t1".into(), name: "Backend".into(), color: "violet".into(), icon: None };
        app.run_op(Op::AddEntry { kind: EntryKind::Tag, entry, index: 0, restore_on: vec![] }).unwrap();
        let tag = "t1".to_string();
        send(&mut app, Msg::Tag(Some(tag.clone())));
        assert!(visible(&app).is_empty());
        let id = app.current.clone().unwrap();
        let claude = kanban_core::store::Store::open(app.store.data_dir().to_path_buf(), Author::Claude).unwrap();
        claude.execute(&id, Op::RemoveEntry { kind: EntryKind::Tag, entry_id: tag }).unwrap();
        let _ = app.update(Message::Disk(vec![crate::app::watch::DiskEvent::Board(id)]));
        assert!(app.filter.tags.is_empty());
        assert_eq!(visible(&app), ["a"]);
    }
}
