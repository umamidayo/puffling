//! One shared board in memory, with its history and the lines that its waiting changes have in Activity.
use crate::activity::ActivityEntry;
use crate::sync::change::{Change, Stage};
use crate::sync::mirror::{Lost, Mirror};
use crate::sync::referee::Numbered;
use crate::sync::space::Space;
use jiff::{SignedDuration, Timestamp};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// For so many days one's own changes are sent again to a server that went back to a backup.
const AGAIN_DAYS: i64 = 30;

/// How a change that waits is shown in Activity.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(crate) struct Line {
    pub text: String,
    pub card_id: Option<String>,
    pub kind: String,
    pub write_id: String,
}

/// One's own change as it waits on disk.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct Waiting {
    pub change: Change,
    pub line: Line,
}

pub(crate) struct Loaded {
    pub mirror: Mirror,
    /// The id of change `mirror.seq`.
    pub last: Option<String>,
    /// For each change in `mirror.pending`.
    pub(super) lines: HashMap<String, Line>,
    /// The ids in `mirror.log`, oldest first.
    pub(super) heard: Vec<String>,
    /// How many of those aren't on disk yet.
    pub(super) new: usize,
    /// The number in `confirmed.json`.
    pub(super) snapshot: u64,
    /// `confirmed.json` and `heard.jsonl` have to be written as a whole.
    pub(super) whole: bool,
    pub(super) rev: String,
}

impl Loaded {
    pub fn hear(&mut self, news: &[Numbered]) -> Result<(), Lost> {
        let before = self.mirror.seq;
        let heard = self.mirror.hear_all(news);
        for n in news.iter().filter(|n| n.seq > before && n.seq <= self.mirror.seq) {
            // After a server went back to a backup, one's own old change can come with a new number.
            if let Some(i) = self.heard.iter().position(|id| *id == n.entry.id) {
                self.heard.remove(i);
                self.whole = true;
            }
            self.heard.push(n.entry.id.clone());
            self.last = Some(n.entry.id.clone());
            self.new += 1;
        }
        heard
    }

    /// The whole board as the server has it. `parted`: it has forgotten changes that this computer knows.
    pub fn replace(&mut self, space: Space, seq: u64, last: Option<String>, parted: bool, me: &str, now: Timestamp) {
        if parted {
            self.part(me, now);
        }
        self.mirror.replace(space, seq);
        (self.last, self.whole) = (last, true);
    }

    /// The numbers of what was heard mean something else from now on. One's own changes go out again; the others stay
    /// for Activity only, where they can't be undone.
    fn part(&mut self, me: &str, now: Timestamp) {
        let since = now - SignedDuration::from_hours(24 * AGAIN_DAYS);
        let mut again = Vec::new();
        for id in std::mem::take(&mut self.heard) {
            let Some(mut n) = self.mirror.log.remove(&id) else { continue };
            if self.mirror.pending.iter().any(|c| c.id == id) {
                continue;
            }
            // Seq 0 is one from before an earlier parting, which the server has settled.
            if n.seq > 0 && n.entry.who.as_deref() == Some(me) && n.entry.at >= since {
                let e = n.entry;
                self.lines.insert(id.clone(), Line { text: e.text, card_id: e.card_id, kind: e.kind, write_id: String::new() });
                again.push(Change { id, op: e.op, was: e.inverse, seen: 0, after: Vec::new(), names: n.names, at: e.at, by: e.by, undoes: e.undoes, stage: Stage::Sent });
            } else {
                (n.seq, n.entry.inverse) = (0, None);
                self.mirror.log.insert(id.clone(), n);
                self.heard.push(id);
            }
        }
        for c in &mut self.mirror.pending {
            c.seen = 0;
            if c.stage != Stage::Waiting {
                c.stage = Stage::Sent;
            }
        }
        again.append(&mut self.mirror.pending);
        self.mirror.pending = again;
    }

    /// What happened, oldest first, then what waits.
    pub fn activity(&self, me: &str) -> Vec<ActivityEntry> {
        let heard = self.heard.iter().filter_map(|id| Some(self.mirror.log.get(id)?.entry.clone()));
        let waits = self.mirror.pending.iter().filter(|c| !self.mirror.log.contains_key(&c.id));
        heard.chain(waits.map(|c| self.entry(c, me))).collect()
    }

    pub fn entry(&self, c: &Change, me: &str) -> ActivityEntry {
        let line = self.lines.get(&c.id).cloned().unwrap_or_default();
        ActivityEntry {
            id: c.id.clone(), at: c.at, by: c.by, who: Some(me.into()), write_id: line.write_id, text: line.text,
            card_id: line.card_id, kind: line.kind, op: c.op.clone(), inverse: c.was.clone(), undoes: c.undoes.clone(),
        }
    }

    pub fn line(&self, id: &str) -> Option<&Line> {
        self.lines.get(id)
    }

    pub(super) fn waits(&self) -> Vec<(String, Stage)> {
        self.mirror.pending.iter().map(|c| (c.id.clone(), c.stage)).collect()
    }

    /// Drops what's older than `cutoff` and not among the newest `keep`. Gives how many.
    pub(super) fn trim(&mut self, cutoff: Timestamp, keep: usize) -> usize {
        let log = &self.mirror.log;
        let first = self.heard.len().saturating_sub(keep);
        let old = self.heard[..first].iter().take_while(|id| log.get(*id).is_none_or(|n| n.entry.at < cutoff)).count();
        for id in self.heard.drain(..old) {
            self.mirror.log.remove(&id);
            self.whole = true;
        }
        old
    }
}
