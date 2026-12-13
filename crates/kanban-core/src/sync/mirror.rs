//! The app's side: the board as the server has it, and one's own changes that wait for its answer.
use super::change::{Change, Named, Shelved, Stage, neighbours};
use super::fit::{Refusal, Undone};
use super::referee::{Answer, Numbered};
use super::space::Space;
use crate::ids::new_id;
use crate::model::Author;
use crate::ops::docs::sanitize_title;
use crate::ops::{Op, Stamp, sign};
use crate::shelf::same;
use jiff::Timestamp;
use std::collections::HashMap;

/// A number is missing, or the boards differ: fetch the whole board.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Lost;

pub struct Mirror {
    who: String,
    pub confirmed: Space,
    /// The number of the last change in `confirmed`.
    pub seq: u64,
    /// One's own changes, oldest first, until both the change and its answer have come back. Those that aren't
    /// `Answered` are sent again after a lost connection.
    pub pending: Vec<Change>,
    /// What people see: `confirmed`, with every pending change that fits.
    pub shown: Space,
    /// Changes heard, by id, for taking them back.
    pub log: HashMap<String, Numbered>,
}

impl Mirror {
    pub fn open(who: &str, confirmed: Space, seq: u64, pending: Vec<Change>) -> Mirror {
        let mut m = Mirror { who: who.into(), shown: confirmed.clone(), confirmed, seq, pending, log: HashMap::new() };
        m.show();
        m
    }

    /// Makes a change here, and leaves it waiting in `pending`.
    pub fn make(&mut self, mut op: Op, by: Author, now: Timestamp) -> Result<Change, Refusal> {
        sign(&mut op, &Stamp { by, who: Some(&self.who), now });
        let mut names = self.shown.named(&[&op], &[]);
        let new = match &op {
            Op::WriteDoc { title, text: Some(_) } if self.shown.id(Shelved::Page, title).is_none() => Some((Shelved::Page, title)),
            Op::AddFile { name, .. } => Some((Shelved::File, name)),
            _ => None,
        };
        if let Some((kind, name)) = new {
            let name = sanitize_title(name);
            names.retain(|n| n.kind != kind || !same(&n.name, &name));
            names.push(Named { kind, name, id: new_id() });
        }
        let change = Change { id: new_id(), op, was: None, seen: self.seq, after: Vec::new(), names, at: now, by, undoes: None, stage: Stage::Waiting };
        self.add(change, None)
    }

    /// Takes back change `id`, one's own or someone else's.
    pub fn undo(&mut self, id: &str, by: Author, now: Timestamp) -> Result<Change, Refusal> {
        let mut undoes = self.pending.iter().map(|c| &c.undoes).chain(self.log.values().map(|n| &n.entry.undoes));
        if undoes.any(|u| u.as_deref() == Some(id)) {
            return Err(Refusal::Invalid("that was already undone".into()));
        }
        let (pending, log) = (std::mem::take(&mut self.pending), std::mem::take(&mut self.log));
        let result = match undone(&pending, &log, id) {
            Some(u) => {
                let change = Change {
                    id: new_id(), op: u.op.clone(), was: None, seen: self.seq, after: Vec::new(),
                    names: u.names.to_vec(), at: now, by, undoes: Some(id.into()), stage: Stage::Waiting,
                };
                self.add(change, Some(u))
            }
            None => Err(Refusal::Invalid("there's nothing to undo".into())),
        };
        let new = std::mem::replace(&mut self.pending, pending);
        self.pending.extend(new);
        self.log = log;
        result
    }

    fn add(&mut self, mut change: Change, undone: Option<Undone>) -> Result<Change, Refusal> {
        let fitted = self.shown.fit(&change, &self.who, undone)?;
        let stamp = Stamp { by: change.by, who: Some(&self.who), now: change.at };
        change.was = self.shown.play(&fitted.op, &stamp, &fitted.names).map_err(|e| self.shown.refusal(e, &self.who))?;
        change.after = neighbours(&fitted.op, &self.shown.ctx);
        let ops: Vec<_> = [Some(&fitted.op), change.was.as_ref()].into_iter().flatten().collect();
        change.names = self.shown.named(&ops, &fitted.names);
        change.op = fitted.op;
        self.pending.push(change.clone());
        Ok(change)
    }

    /// The next numbered change, one's own included.
    pub fn hear(&mut self, n: &Numbered) -> Result<(), Lost> {
        if n.seq <= self.seq {
            return Ok(());
        }
        if n.seq != self.seq + 1 {
            return Err(Lost);
        }
        let (e, who) = (&n.entry, n.entry.who.as_deref());
        self.confirmed.play(&e.op, &Stamp { by: e.by, who, now: e.at }, &n.names).map_err(|_| Lost)?;
        self.confirmed.touch(&e.op, &n.names, n.seq, who.unwrap_or_default());
        self.seq = n.seq;
        self.log.insert(e.id.clone(), n.clone());
        self.pending.retain(|c| c.id != e.id || c.stage == Stage::Waiting);
        self.pending.iter_mut().filter(|c| c.id == e.id).for_each(|c| c.stage = Stage::Heard);
        self.show();
        Ok(())
    }

    /// The server's answer to one's own change. Gives the change back the first time, to tell about a refusal or
    /// what it replaced.
    pub fn answered(&mut self, id: &str, answer: &Answer) -> Option<Change> {
        let at = self.pending.iter().position(|c| c.id == id && !matches!(c.stage, Stage::Answered(_)))?;
        match answer {
            // It stays until it's heard, so that it doesn't vanish in between.
            Answer::Done { numbered, .. } if numbered.seq > self.seq => {
                self.pending[at].stage = Stage::Answered(numbered.seq);
                Some(self.pending[at].clone())
            }
            _ => {
                let change = self.pending.remove(at);
                self.show();
                Some(change)
            }
        }
    }

    /// The whole board, fetched again. What waits goes on top. The layout is one's own.
    pub fn replace(&mut self, mut confirmed: Space, seq: u64) {
        confirmed.ctx.board.layout = self.confirmed.ctx.board.layout;
        (self.confirmed, self.seq) = (confirmed, seq);
        self.pending.retain(|c| !matches!(c.stage, Stage::Answered(n) if n <= seq));
        self.show();
    }

    /// shortcut: copies the whole board for every change heard; change only what differs once big boards feel slow.
    fn show(&mut self) {
        self.shown = self.confirmed.clone();
        for c in self.pending.iter().filter(|c| c.stage != Stage::Heard) {
            let back = c.undoes.as_ref().and_then(|id| undone(&self.pending, &self.log, id));
            // One that doesn't fit now may fit again later; the server decides.
            if let Ok(f) = self.shown.fit(c, &self.who, back) {
                let _ = self.shown.play(&f.op, &Stamp { by: c.by, who: Some(&self.who), now: c.at }, &f.names);
            }
        }
    }
}

fn undone<'a>(pending: &'a [Change], log: &'a HashMap<String, Numbered>, id: &str) -> Option<Undone<'a>> {
    match log.get(id) {
        Some(n) => n.undone(),
        None => pending.iter().find(|c| c.id == id).and_then(|c| Some(Undone { op: c.was.as_ref()?, was: &c.op, names: &c.names, since: None })),
    }
}
