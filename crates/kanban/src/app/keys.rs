//! Keyboard shortcuts (spec §5.3).
use iced::keyboard::key::Named;
use iced::keyboard::{Key, Modifiers};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dir {
    Up,
    Down,
    Left,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Select(Dir),
    Move(Dir),
    Edit,
    New,
    Delete,
    Undo,
    Redo,
    Escape,
    /// `/` or Ctrl+F: focus the search field.
    Search,
}

/// Ctrl+Z and Ctrl+Shift+Z.
pub fn undo(key: &Key, mods: Modifiers) -> Option<Action> {
    let Key::Character(c) = key else { return None };
    (mods.command() && c.eq_ignore_ascii_case("z")).then(|| if mods.shift() { Action::Redo } else { Action::Undo })
}

/// The action for a key press. While a text field has focus or a dialog is open, only Escape counts.
pub fn map(key: &Key, mods: Modifiers, text_focused: bool, modal_open: bool) -> Option<Action> {
    if let Key::Named(Named::Escape) = key {
        return Some(Action::Escape);
    }
    if text_focused || modal_open {
        return None;
    }
    let dir = |n: &Named| match n {
        Named::ArrowUp => Some(Dir::Up),
        Named::ArrowDown => Some(Dir::Down),
        Named::ArrowLeft => Some(Dir::Left),
        Named::ArrowRight => Some(Dir::Right),
        _ => None,
    };
    if let Some(a) = undo(key, mods) {
        return Some(a);
    }
    match key {
        Key::Named(_) if mods.command() || mods.alt() => None,
        Key::Named(n) if dir(n).is_some() => Some(if mods.shift() { Action::Move(dir(n)?) } else { Action::Select(dir(n)?) }),
        Key::Named(Named::Enter) => Some(Action::Edit),
        Key::Named(Named::Delete) => Some(Action::Delete),
        Key::Character(c) if mods.command() && c.eq_ignore_ascii_case("f") => Some(Action::Search),
        Key::Character(c) if !mods.command() && !mods.alt() && c.as_str() == "/" => Some(Action::Search),
        Key::Character(c) if !mods.command() && !mods.alt() && c.eq_ignore_ascii_case("n") => Some(Action::New),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::tests::{add_card, card_ids, test_app};
    use crate::app::{Editing, Message};
    use iced::keyboard::key::Named;
    use iced::keyboard::{Key, Modifiers};

    fn ch(c: &str) -> Key {
        Key::Character(c.into())
    }

    #[test]
    fn slash_focuses_search_unless_typing() {
        assert_eq!(map(&ch("/"), Modifiers::empty(), false, false), Some(Action::Search));
        assert_eq!(map(&ch("f"), Modifiers::CTRL, false, false), Some(Action::Search));
        assert_eq!(map(&ch("/"), Modifiers::empty(), true, false), None);
        assert_eq!(map(&ch("f"), Modifiers::empty(), false, false), None);
    }

    #[test]
    fn arrows_and_shift_arrows() {
        assert_eq!(map(&Key::Named(Named::ArrowDown), Modifiers::empty(), false, false), Some(Action::Select(Dir::Down)));
        assert_eq!(map(&Key::Named(Named::ArrowDown), Modifiers::SHIFT, false, false), Some(Action::Move(Dir::Down)));
        assert_eq!(map(&Key::Named(Named::ArrowLeft), Modifiers::empty(), false, false), Some(Action::Select(Dir::Left)));
        assert_eq!(map(&Key::Named(Named::Enter), Modifiers::empty(), false, false), Some(Action::Edit));
        assert_eq!(map(&ch("n"), Modifiers::empty(), false, false), Some(Action::New));
        assert_eq!(map(&Key::Named(Named::Delete), Modifiers::empty(), false, false), Some(Action::Delete));
    }

    #[test]
    fn ctrl_z_and_redo() {
        assert_eq!(map(&ch("z"), Modifiers::CTRL, false, false), Some(Action::Undo));
        assert_eq!(map(&ch("Z"), Modifiers::CTRL | Modifiers::SHIFT, false, false), Some(Action::Redo));
        assert_eq!(map(&ch("n"), Modifiers::CTRL, false, false), None);
    }

    #[test]
    fn shortcuts_ignored_while_editing_text() {
        for k in [ch("n"), Key::Named(Named::Delete), Key::Named(Named::ArrowDown), ch("z")] {
            assert_eq!(map(&k, Modifiers::empty(), true, false), None);
        }
        assert_eq!(map(&ch("z"), Modifiers::CTRL, true, false), None);
        assert_eq!(map(&Key::Named(Named::Escape), Modifiers::empty(), true, false), Some(Action::Escape));
    }

    #[test]
    fn modal_only_escape() {
        assert_eq!(map(&ch("n"), Modifiers::empty(), false, true), None);
        assert_eq!(map(&ch("z"), Modifiers::CTRL, false, true), None);
        assert_eq!(map(&Key::Named(Named::Escape), Modifiers::empty(), false, true), Some(Action::Escape));
    }

    #[test]
    fn shift_right_moves_to_end_of_next_column() {
        let (_d, mut app) = test_app();
        let a = add_card(&mut app, 0, "a");
        add_card(&mut app, 0, "b");
        let c = add_card(&mut app, 1, "c");
        app.selected = Some(a.clone());
        let toasts = app.toasts.items.len();
        let _ = app.update(Message::Key(Action::Move(Dir::Right)));
        assert_eq!(card_ids(&app, 1), [c, a.clone()]);
        assert_eq!(app.toasts.items.len(), toasts, "takes the place of the card's last message");
        assert!(app.toasts.items.last().unwrap().text.starts_with("Moved"));
        assert_eq!(app.selected.as_deref(), Some(a.as_str()));
    }

    #[test]
    fn shift_down_moves_one() {
        let (_d, mut app) = test_app();
        let a = add_card(&mut app, 0, "a");
        let b = add_card(&mut app, 0, "b");
        app.selected = Some(a.clone());
        let _ = app.update(Message::Key(Action::Move(Dir::Down)));
        assert_eq!(card_ids(&app, 0), [b.clone(), a.clone()]);
        let n = app.toasts.items.len();
        let _ = app.update(Message::Key(Action::Move(Dir::Down)));
        assert_eq!(app.toasts.items.len(), n, "no-op at the edge");
    }

    #[test]
    fn select_moves_and_stops_at_edges() {
        let (_d, mut app) = test_app();
        let a = add_card(&mut app, 0, "a");
        let b = add_card(&mut app, 0, "b");
        let c = add_card(&mut app, 2, "c");
        let _ = app.update(Message::Key(Action::Select(Dir::Down)));
        assert_eq!(app.selected.as_deref(), Some(a.as_str()), "nothing selected → first card");
        let _ = app.update(Message::Key(Action::Select(Dir::Down)));
        assert_eq!(app.selected.as_deref(), Some(b.as_str()));
        let _ = app.update(Message::Key(Action::Select(Dir::Down)));
        assert_eq!(app.selected.as_deref(), Some(b.as_str()), "stays at the bottom");
        let _ = app.update(Message::Key(Action::Select(Dir::Right)));
        assert_eq!(app.selected.as_deref(), Some(c.as_str()), "skips the empty column, clamps the index");
        let _ = app.update(Message::Key(Action::Select(Dir::Right)));
        assert_eq!(app.selected.as_deref(), Some(c.as_str()));
    }

    #[test]
    fn delete_and_new() {
        let (_d, mut app) = test_app();
        let a = add_card(&mut app, 1, "a");
        app.selected = Some(a);
        let _ = app.update(Message::Key(Action::Delete));
        assert!(card_ids(&app, 1).is_empty());
        assert!(app.toasts.items.last().unwrap().undo.is_some());
        let _ = app.update(Message::Key(Action::New));
        assert!(matches!(&app.editing, Editing::NewCard { column_id, .. } if *column_id == crate::app::tests::board(&app).columns[0].id));
        let _ = app.update(Message::Key(Action::Escape));
        assert_eq!(app.editing, Editing::None);
    }
}
