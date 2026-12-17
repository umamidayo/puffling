//! The app's side: the board as the server has it, and one's own changes that wait for its answer.
use super::change::{Change, Named, Shelved, Stage, neighbours};
use super::fit::{Refusal, Replaced, Thing, Undone};
use super::referee::{Answer, Numbered};
use super::space::Space;
use super::text::Clash;
use crate::ids::new_id;
use crate::model::{Author, Layout};
use crate::ops::docs::sanitize_title;
use crate::ops::{BoardCtx, Op, Stamp, apply_on, sign};
use crate::shelf::{Memory, same};
use jiff::Timestamp;
use std::collections::HashMap;

/// A number is missing, or the boards differ: fetch the whole board.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Lost;

/// What was on screen when someone made a change. Others' changes may have come since.
pub struct Seen<'a> {
    pub ctx: &'a BoardCtx,
    /// The text of the page it writes.
    pub page: Option<&'a str>,
}

pub struct Made {
    pub change: Change,
    /// Where others changed the same part since: theirs stays on the board.
    pub clashes: Vec<(Thing, Clash)>,
}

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

    pub fn who(&self) -> &str {
        &self.who
    }

    /// Puts changes on top that were made before.
    pub fn wait(&mut self, changes: Vec<Change>) {
        self.pending.extend(changes);
        self.show();
    }

    /// Gives the old one.
    pub fn set_layout(&mut self, layout: Layout) -> Layout {
        self.confirmed.ctx.board.layout = layout;
        std::mem::replace(&mut self.shown.ctx.board.layout, layout)
    }

    /// Makes a change here, and leaves it waiting in `pending`.
    pub fn make(&mut self, op: Op, by: Author, now: Timestamp) -> Result<Change, Refusal> {
        self.begin(op, (None, Vec::new()), by, now).map(|m| m.change)
    }

    /// Like `make`, for a change to what was on screen.
    /// shortcut: a title or other single value that someone changed since is replaced without saying so; the board on
    /// screen would have to know its number.
    pub fn make_seen(&mut self, op: Op, seen: Seen, by: Author, now: Timestamp) -> Result<Made, Refusal> {
        let was = match (&op, seen.page) {
            (Op::WriteDoc { title, .. }, Some(text)) => (Some(Op::WriteDoc { title: title.clone(), text: Some(text.into()) }), Vec::new()),
            (Op::WriteDoc { .. }, None) => (None, Vec::new()),
            _ if (&seen.ctx.board, &seen.ctx.archive) == (&self.shown.ctx.board, &self.shown.ctx.archive) => (None, Vec::new()),
            _ => {
                let mut ctx = seen.ctx.clone();
                // Pages and files aren't among what was seen: those ops fail here, and start from the newest board.
                let was = apply_on(&mut ctx, &mut Memory::default(), &op, &Stamp { by, who: Some(&self.who), now });
                was.map_or((None, Vec::new()), |was| (was, neighbours(&op, &ctx)))
            }
        };
        self.begin(op, was, by, now)
    }

    fn begin(&mut self, mut op: Op, (was, after): (Option<Op>, Vec<Option<String>>), by: Author, now: Timestamp) -> Result<Made, Refusal> {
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
        let change = Change { id: new_id(), op, was, seen: self.seq, after, names, at: now, by, undoes: None, stage: Stage::Waiting };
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
                self.add(change, Some(u)).map(|m| m.change)
            }
            None => Err(Refusal::Invalid("there's nothing to undo".into())),
        };
        let new = std::mem::replace(&mut self.pending, pending);
        self.pending.extend(new);
        self.log = log;
        result
    }

    /// Others' single values that `old` replaces and its maker hadn't seen.
    pub fn replaces(&self, old: &Change) -> Vec<Replaced> {
        self.shown.fit(old, &self.who, None).map_or_else(|_| Vec::new(), |f| f.replaced)
    }

    /// Makes a change again that was refused, to the board as it is now.
    pub fn again(&mut self, old: &Change, now: Timestamp) -> Result<Made, Refusal> {
        if let Some(id) = &old.undoes {
            return self.undo(id, Author::User, now).map(|change| Made { change, clashes: Vec::new() });
        }
        self.add(Change { id: new_id(), seen: self.seq, at: now, by: Author::User, stage: Stage::Waiting, ..old.clone() }, None)
    }

    fn add(&mut self, mut change: Change, undone: Option<Undone>) -> Result<Made, Refusal> {
        let fitted = self.shown.fit(&change, &self.who, undone)?;
        let stamp = Stamp { by: change.by, who: Some(&self.who), now: change.at };
        change.was = self.shown.play(&fitted.op, &stamp, &fitted.names).map_err(|e| self.shown.refusal(e, &self.who))?;
        change.after = neighbours(&fitted.op, &self.shown.ctx);
        let ops: Vec<_> = [Some(&fitted.op), change.was.as_ref()].into_iter().flatten().collect();
        change.names = self.shown.named(&ops, &fitted.names);
        change.op = fitted.op;
        self.pending.push(change.clone());
        Ok(Made { change, clashes: fitted.clashes })
    }

    /// The next numbered change, one's own included.
    pub fn hear(&mut self, n: &Numbered) -> Result<(), Lost> {
        self.hear_all(std::slice::from_ref(n))
    }

    /// Several at once, up to the first that doesn't follow.
    pub fn hear_all(&mut self, news: &[Numbered]) -> Result<(), Lost> {
        let before = self.seq;
        let heard = news.iter().try_for_each(|n| self.confirm(n));
        if self.seq != before {
            self.show();
        }
        heard
    }

    fn confirm(&mut self, n: &Numbered) -> Result<(), Lost> {
        if n.seq <= self.seq {
            return Ok(());
        }
        if n.seq != self.seq + 1 {
            return Err(Lost);
        }
        let e = &n.entry;
        self.confirmed.hear(n).map_err(|_| Lost)?;
        self.seq = n.seq;
        self.log.insert(e.id.clone(), n.clone());
        self.pending.retain(|c| c.id != e.id || matches!(c.stage, Stage::Waiting | Stage::Sent));
        self.pending.iter_mut().filter(|c| c.id == e.id).for_each(|c| c.stage = Stage::Heard);
        Ok(())
    }

    /// What to send now; from then on it counts as sent. `again`: the connection is new, so also what was sent before
    /// and had no answer.
    pub fn to_send(&mut self, again: bool) -> Vec<Change> {
        self.join();
        let now = self.pending.iter_mut().filter(|c| match c.stage {
            Stage::Waiting => true,
            Stage::Sent | Stage::Heard => again,
            Stage::Answered(_) => false,
        });
        now.map(|c| {
            if c.stage == Stage::Waiting {
                c.stage = Stage::Sent;
            }
            c.clone()
        }).collect()
    }

    /// Makes one of the saves of a page that follow each other, as long as none was sent.
    fn join(&mut self) {
        let undone: Vec<String> = self.pending.iter().filter_map(|c| c.undoes.clone()).collect();
        let mut out: Vec<Change> = Vec::new();
        for mut c in std::mem::take(&mut self.pending) {
            if let Some(p) = out.pop_if(|p| !undone.contains(&p.id) && follows(p, &c)) {
                c.names.extend(p.names.into_iter().filter(|n| !c.names.iter().any(|m| (m.kind, &m.id) == (n.kind, &n.id))).collect::<Vec<_>>());
                (c.was, c.seen) = (p.was, p.seen);
            }
            out.push(c);
        }
        self.pending = out;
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
                // One that was heard is already part of the board.
                if change.stage != Stage::Heard {
                    self.show();
                }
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

fn follows(first: &Change, next: &Change) -> bool {
    let saves = matches!((&first.op, &next.op), (Op::WriteDoc { title: a, text: Some(_) }, Op::WriteDoc { title: b, text: Some(_) }) if a == b);
    let called = |n: &Named| next.names.iter().all(|m| (m.kind, &m.id) != (n.kind, &n.id) || m.name == n.name);
    let unsent = [first, next].iter().all(|c| c.stage == Stage::Waiting && c.undoes.is_none());
    saves && unsent && first.by == next.by && first.names.iter().all(called)
}

fn undone<'a>(pending: &'a [Change], log: &'a HashMap<String, Numbered>, id: &str) -> Option<Undone<'a>> {
    match log.get(id) {
        Some(n) => n.undone(),
        None => pending.iter().find(|c| c.id == id).and_then(|c| Some(Undone { op: c.was.as_ref()?, was: &c.op, names: &c.names, since: None })),
    }
}
