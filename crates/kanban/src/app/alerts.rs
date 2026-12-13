//! What deserves a sound or a Windows notification. Handling a message only queues them;
//! `flush_alerts` then plays at most one sound.
use super::{App, Message, blocking};
use crate::prefs::{Prefs, SoundEvent};
use crate::sound;
use iced::Task;
use kanban_core::model::Board;
use kanban_core::ops::Op;
use std::collections::HashSet;
use std::path::PathBuf;

#[derive(Default)]
pub struct State {
    /// What happened while handling this message.
    pub cues: Vec<SoundEvent>,
    /// An uploaded sound that couldn't play, shown in Preferences until it's closed.
    pub sound_error: Option<String>,
    /// Events whose broken sound was already reported.
    told: HashSet<SoundEvent>,
}

#[derive(Debug, Clone)]
pub enum Msg {
    Played(SoundEvent, Result<Option<String>, String>),
}

pub fn event_name(e: SoundEvent) -> &'static str {
    match e {
        SoundEvent::Moved => "Card moved",
        SoundEvent::Done => "Card reaches the last column",
        SoundEvent::Claude => "Claude changed something",
        SoundEvent::Notification => "Notification arrived",
    }
}

/// The sound for `op`, given the board as it was before it.
pub fn cue(op: &Op, board: &Board) -> Option<SoundEvent> {
    match op {
        Op::MoveCard { card_id, to_column, .. } => {
            let last = board.columns.len().checked_sub(1)?;
            let from = board.find_card(card_id)?.0;
            Some(if from != last && board.columns[last].id == *to_column { SoundEvent::Done } else { SoundEvent::Moved })
        }
        Op::Batch { ops } => ops.iter().find_map(|o| cue(o, board)),
        _ => None,
    }
}

/// The one sound to play: the most telling one that's switched on. In quiet hours, only your own moves.
pub fn pick(cues: &[SoundEvent], prefs: &Prefs, quiet: bool) -> Option<SoundEvent> {
    use SoundEvent::*;
    [Done, Claude, Moved, Notification]
        .into_iter()
        .filter(|e| prefs.sounds.on && prefs.sounds.choice(*e).on && !(quiet && matches!(e, Claude | Notification)))
        .find(|e| cues.contains(e))
}

impl App {
    /// The uploaded file for `e`. A name that isn't a plain file name gives a path that can't be opened.
    pub(super) fn custom_sound(&self, e: SoundEvent) -> Option<PathBuf> {
        let name = self.prefs.sounds.choice(e).file.as_deref()?;
        Some(sound::file(self.store.data_dir(), name).unwrap_or_default())
    }

    /// Turns what was queued into at most one sound.
    pub(super) fn flush_alerts(&mut self) -> Task<Message> {
        let cues = std::mem::take(&mut self.alerts.cues);
        if cues.is_empty() {
            return Task::none();
        }
        let quiet = self.prefs.notify.is_quiet(jiff::ZonedDateTime::now().time());
        let Some(e) = pick(&cues, &self.prefs, quiet) else { return Task::none() };
        let (custom, volume) = (self.custom_sound(e), self.prefs.sounds.volume);
        Task::perform(blocking(move || sound::play(e, custom, volume)), move |r| {
            Message::Alerts(Msg::Played(e, r.unwrap_or_else(|| Err("the sound player crashed".into()))))
        })
    }

    pub(super) fn alerts_msg(&mut self, m: Msg) -> Task<Message> {
        match m {
            Msg::Played(e, Ok(Some(why))) => {
                if self.alerts.told.insert(e) {
                    let name = &self.prefs.sounds.choice(e).name;
                    self.alerts.sound_error = Some(format!("{}: couldn't play “{name}” ({why}), so the built-in sound is used", event_name(e)));
                }
            }
            // Without a sound device there's nothing to hear; the ▶ button in Preferences says so.
            Msg::Played(..) => {}
        }
        Task::none()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::tests::{add_card, board, test_app};

    #[test]
    fn moves_have_a_sound_and_reaching_the_end_has_its_own() {
        let (_d, mut app) = test_app();
        let a = add_card(&mut app, 0, "a");
        let b = board(&app).clone();
        let (mid, last) = (b.columns[1].id.clone(), b.columns.last().unwrap().id.clone());
        let go = |to: &str| Op::MoveCard { card_id: a.clone(), to_column: to.into(), to_index: 0 };
        assert_eq!(cue(&go(&mid), &b), Some(SoundEvent::Moved));
        assert_eq!(cue(&go(&last), &b), Some(SoundEvent::Done));
        // A drop into another lane moves and edits in one step.
        assert_eq!(cue(&Op::Batch { ops: vec![go(&last)] }, &b), Some(SoundEvent::Done));
        assert_eq!(cue(&Op::RemoveCard { card_id: a.clone() }, &b), None);
        // Sorting within the last column isn't reaching it.
        let mut done = b.clone();
        let card = done.columns[0].cards.remove(0);
        done.columns.last_mut().unwrap().cards.push(card);
        assert_eq!(cue(&go(&last), &done), Some(SoundEvent::Moved));
    }

    #[test]
    fn one_sound_and_only_if_wanted() {
        use SoundEvent::*;
        let mut p = Prefs::default();
        assert_eq!(pick(&[Notification, Claude], &p, false), Some(Claude));
        assert_eq!(pick(&[Moved, Done], &p, false), Some(Done));
        p.sounds.claude.on = false;
        assert_eq!(pick(&[Notification, Claude], &p, false), Some(Notification));
        // Quiet hours: only what you did yourself.
        assert_eq!(pick(&[Notification, Claude, Moved], &p, true), Some(Moved));
        p.sounds.on = false;
        assert_eq!(pick(&[Moved], &p, false), None);
    }

    #[test]
    fn failed_moves_are_silent() {
        let (_d, mut app) = test_app();
        let to_column = board(&app).columns[1].id.clone();
        app.run_op(Op::MoveCard { card_id: "nope".into(), to_column: to_column.clone(), to_index: 0 });
        assert!(app.alerts.cues.is_empty());
        let card_id = add_card(&mut app, 0, "a");
        app.run_op(Op::MoveCard { card_id, to_column, to_index: 0 }).unwrap();
        assert_eq!(app.alerts.cues, [SoundEvent::Moved]);
        // Nothing is left over for the next message.
        let _ = app.update(Message::Frame);
        assert!(app.alerts.cues.is_empty());
    }

    #[test]
    fn broken_sound_is_reported_once() {
        let (_d, mut app) = test_app();
        let toasts = app.toasts.items.len();
        let broken = || Message::Alerts(Msg::Played(SoundEvent::Claude, Ok(Some("gone".into()))));
        let _ = app.update(broken());
        assert!(app.alerts.sound_error.take().unwrap().contains("gone"));
        let _ = app.update(broken());
        let _ = app.update(Message::Alerts(Msg::Played(SoundEvent::Moved, Err("no device".into()))));
        assert_eq!(app.alerts.sound_error, None);
        assert_eq!(app.toasts.items.len(), toasts);
    }
}
