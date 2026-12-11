//! Short messages at the bottom of the window, most with an Undo button.
use std::time::{Duration, Instant};

/// What a toast's Undo button undoes.
#[derive(Debug, Clone, PartialEq)]
pub enum UndoTarget {
    Board { board_id: String, entry_id: String },
    Root(String),
}

#[derive(Debug, Clone)]
pub struct Toast {
    pub id: u64,
    pub text: String,
    pub undo: Option<UndoTarget>,
    pub error: bool,
    pub until: Instant,
}

#[derive(Debug, Default)]
pub struct Toasts {
    pub items: Vec<Toast>,
    next: u64,
}

const SHOWN: usize = 3;

impl Toasts {
    pub fn push(&mut self, text: String, undo: Option<UndoTarget>, error: bool, now: Instant) -> u64 {
        self.next += 1;
        let life = Duration::from_secs(if error { 8 } else { 5 });
        self.items.push(Toast { id: self.next, text, undo, error, until: now + life });
        self.next
    }

    /// The newest three, oldest first.
    pub fn visible(&self) -> &[Toast] {
        &self.items[self.items.len().saturating_sub(SHOWN)..]
    }

    pub fn expire(&mut self, now: Instant) {
        self.items.retain(|t| t.until > now);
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
