//! The server's side: it decides about one change at a time, and numbers those that count.
use super::change::{Change, Named, Shelved};
use super::fit::{Refusal, Replaced, Thing, Undone};
use super::space::Space;
use super::text::Clash;
use crate::activity::ActivityEntry;
use crate::ids::is_safe;
use crate::ops::{Stamp, sign};
use crate::shelf::Shelf;
use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// A change that counts, as everyone gets it. The entry's id is the change's, and its op fits the board.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Numbered {
    pub seq: u64,
    pub entry: ActivityEntry,
    /// The pages and files it names.
    pub names: Vec<Named>,
}

impl Numbered {
    /// What taking it back starts from, if it can be.
    pub(super) fn undone(&self) -> Option<Undone<'_>> {
        Some(Undone { op: self.entry.inverse.as_ref()?, was: &self.entry.op, names: &self.names, since: Some(self.seq) })
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Answer {
    Done {
        numbered: Box<Numbered>,
        replaced: Vec<Replaced>,
        clashes: Vec<(Thing, Clash)>,
        /// What got another name than the sender gave it: its kind, the sender's name, its name.
        renamed: Vec<(Shelved, String, String)>,
    },
    Refused(Refusal),
    /// It was settled so long ago that nobody remembers how.
    Old,
}

/// Where earlier answers are kept.
pub trait Records {
    /// Who sent the change with this id, and its answer, unless that was thrown away.
    fn answer(&self, id: &str) -> Option<(String, Option<Answer>)>;
    /// Whether a change that counts has taken this one back.
    fn undone(&self, id: &str) -> bool;
}

impl Records for HashMap<String, (String, Option<Answer>)> {
    fn answer(&self, id: &str) -> Option<(String, Option<Answer>)> {
        self.get(id).cloned()
    }
    fn undone(&self, id: &str) -> bool {
        self.values().any(|(_, a)| matches!(a, Some(Answer::Done { numbered, .. }) if numbered.entry.undoes.as_deref() == Some(id)))
    }
}

pub struct Referee<S> {
    pub space: Space<S>,
    /// The last number given.
    pub seq: u64,
}

impl<S: Shelf> Referee<S> {
    pub fn new(space: Space<S>, seq: u64) -> Referee<S> {
        Referee { space, seq }
    }

    /// `who` comes from the key that was used, never from the message. The caller keeps the answer in `records`.
    pub fn take(&mut self, change: Change, who: &str, now: Timestamp, records: &dyn Records) -> Answer {
        match records.answer(&change.id) {
            Some((sender, _)) if sender != who => Answer::Refused(Refusal::Invalid("that id is taken".into())),
            Some((_, answer)) => answer.unwrap_or(Answer::Old),
            None => self.decide(change, who, now, records).unwrap_or_else(Answer::Refused),
        }
    }

    fn decide(&mut self, mut change: Change, who: &str, now: Timestamp, records: &dyn Records) -> Result<Answer, Refusal> {
        if !is_safe(&change.id) || !change.names.iter().all(|n| is_safe(&n.id)) {
            return Err(Refusal::Invalid("an id isn't proper".into()));
        }
        let stamp = Stamp { by: change.by, who: Some(who), now: change.at.min(now) };
        sign(&mut change.op, &stamp);
        // What an undo does comes from the server's own log, so nobody can put words in someone's mouth with one.
        let undone = match &change.undoes {
            Some(id) if records.undone(id) => return Err(Refusal::Invalid("that was already undone".into())),
            Some(id) => match records.answer(id) {
                Some((_, Some(Answer::Done { numbered, .. }))) => Some(numbered),
                _ => return Err(Refusal::Invalid("there's nothing to undo".into())),
            },
            None => None,
        };
        let back = match &undone {
            Some(n) => Some(n.undone().ok_or_else(|| Refusal::Invalid("that can't be undone".into()))?),
            None => None,
        };
        let fitted = self.space.fit(&change, who, back)?;
        let (text, card_id) = crate::describe::describe_on(&fitted.op, &self.space.ctx, &self.space.shelf);
        let (text, kind) = match &undone {
            Some(n) => (crate::undo::undo_text(&n.entry.text), "undo".into()),
            None => (text, crate::describe::kind(&fitted.op)),
        };
        let inverse = self.space.play(&fitted.op, &stamp, &fitted.names).map_err(|e| self.space.refusal(e, who))?;
        self.seq += 1;
        self.space.touch(&fitted.op, &fitted.names, self.seq, who);
        let ops: Vec<_> = [Some(&fitted.op), inverse.as_ref()].into_iter().flatten().collect();
        let names = self.space.named(&ops, &fitted.names);
        let entry = ActivityEntry {
            id: change.id, at: stamp.now, by: change.by, ai: None, who: Some(who.into()), write_id: String::new(),
            text, card_id, kind, op: fitted.op, inverse, undoes: change.undoes,
        };
        let numbered = Box::new(Numbered { seq: self.seq, entry, names });
        Ok(Answer::Done { numbered, replaced: fitted.replaced, clashes: fitted.clashes, renamed: fitted.renamed })
    }
}
