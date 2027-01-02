//! Short messages in the window's corner, most with an Undo button.
use std::time::{Duration, Instant};

/// What a toast's Undo button undoes.
#[derive(Debug, Clone, PartialEq)]
pub enum UndoTarget {
    Board { board_id: String, entry_id: String },
    Root(String),
    /// A choice between two versions.
    Choice(Box<kanban_core::cloud::Notice>),
}

#[derive(Debug, Clone)]
pub struct Toast {
    pub id: u64,
    pub text: String,
    pub undo: Option<UndoTarget>,
    pub error: bool,
    /// It tells of something an AI did.
    pub ai: bool,
    /// The card this change of the user's was about. The next one replaces it.
    pub card: Option<String>,
    pub until: Instant,
}

#[derive(Debug, Default)]
pub struct Toasts {
    pub items: Vec<Toast>,
    next: u64,
    /// Since when the pointer is on them, which stops their time.
    held: Option<Instant>,
}

const SHOWN: usize = 3;

impl Toasts {
    pub fn push(&mut self, text: String, undo: Option<UndoTarget>, error: bool, now: Instant) -> u64 {
        self.next += 1;
        let life = Duration::from_secs(if error { 8 } else { 5 });
        self.items.push(Toast { id: self.next, text, undo, error, ai: false, card: None, until: now + life });
        self.next
    }

    /// A change to a card: takes the place of the last message about that card.
    pub fn push_for(&mut self, card: Option<String>, text: String, undo: Option<UndoTarget>, now: Instant) {
        if card.is_some() {
            self.items.retain(|t| t.card != card);
        }
        self.push(text, undo, false, now);
        if let Some(t) = self.items.last_mut() {
            t.card = card;
        }
    }

    pub fn hold(&mut self, on: bool, now: Instant) {
        if on {
            self.held = self.held.or(Some(now));
        } else if let Some(since) = self.held.take() {
            self.items.iter_mut().for_each(|t| t.until += now.saturating_duration_since(since));
        }
    }

    /// The newest three, oldest first.
    pub fn visible(&self) -> &[Toast] {
        &self.items[self.items.len().saturating_sub(SHOWN)..]
    }

    pub fn expire(&mut self, now: Instant) {
        // The pile is gone with its last message, so nothing would report the pointer leaving it.
        if self.items.is_empty() {
            self.held = None;
        }
        if self.held.is_none() {
            self.items.retain(|t| t.until > now);
        }
    }

    pub fn take(&mut self, id: u64) -> Option<Toast> {
        let i = self.items.iter().position(|t| t.id == id)?;
        Some(self.items.remove(i))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn toasts_expire_and_cap_at_three() {
        let now = Instant::now();
        let mut t = Toasts::default();
        for i in 0..5 {
            t.push(format!("t{i}"), None, false, now);
        }
        let shown: Vec<_> = t.visible().iter().map(|x| x.text.as_str()).collect();
        assert_eq!(shown, ["t2", "t3", "t4"]);
        t.expire(now + Duration::from_secs(9));
        assert!(t.items.is_empty());
    }

    #[test]
    fn pointing_at_them_stops_their_time() {
        let now = Instant::now();
        let at = |s| now + Duration::from_secs(s);
        let mut t = Toasts::default();
        t.push("a".into(), None, false, now);
        t.hold(true, at(3));
        t.expire(at(60));
        assert_eq!(t.items.len(), 1);
        t.hold(false, at(60));
        t.expire(at(61));
        assert_eq!(t.items.len(), 1, "two seconds were left");
        t.expire(at(63));
        assert!(t.items.is_empty());
    }

    #[test]
    fn a_cards_next_change_replaces_its_message() {
        let now = Instant::now();
        let mut t = Toasts::default();
        t.push("bad".into(), None, true, now);
        t.push_for(Some("a".into()), "one".into(), None, now);
        t.push_for(Some("b".into()), "other".into(), None, now);
        t.push_for(Some("a".into()), "two".into(), None, now);
        t.push_for(None, "board".into(), None, now);
        assert_eq!(t.items.iter().map(|t| t.text.as_str()).collect::<Vec<_>>(), ["bad", "other", "two", "board"]);
    }

    #[test]
    fn errors_last_longer() {
        let now = Instant::now();
        let mut t = Toasts::default();
        t.push("ok".into(), None, false, now);
        t.push("bad".into(), None, true, now);
        t.expire(now + Duration::from_secs(6));
        assert_eq!(t.items.len(), 1);
        assert!(t.items[0].error);
    }
}
