//! Dealing with a message: what its buttons do to the board.
use super::board::{Line, Loaded};
use super::files::{lines, to_lines};
use super::tell::{Notice, What};
use super::{Cloud, NOTICES, no};
use crate::describe::{describe_on, kind};
use crate::model::{Author, Card};
use crate::ops::{CardPatch, Op};
use crate::shelf::same;
use crate::storage::{Lock, atomic_write};
use crate::store::StoreError;
use crate::sync::change::{Change, Named, Shelved, Stage};
use crate::sync::fit::{Refusal, Replaced, Thing};
use crate::sync::text::{Clash, put_back};
use crate::undo::undo_text;
use jiff::Timestamp;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Settle {
    /// Only forgets the message.
    Drop,
    Theirs,
    Mine,
    /// One's own under theirs.
    Both,
    /// Makes the refused change again.
    Again,
    /// The same, after bringing back what someone removed.
    BringBack,
}

/// A change that the server hasn't taken yet.
#[derive(Debug, Clone, PartialEq)]
pub struct Waits {
    pub board: String,
    /// Its line in Activity.
    pub text: String,
    pub at: Timestamp,
}

fn deletes(op: &Op) -> bool {
    match op {
        Op::RemoveCard { .. } | Op::PurgeArchived { .. } | Op::RemoveColumn { .. } | Op::RemoveFile { .. } | Op::WriteDoc { text: None, .. } => true,
        Op::Batch { ops } => ops.iter().any(deletes),
        _ => false,
    }
}

impl Change {
    pub fn deletes(&self) -> bool {
        deletes(&self.op)
    }
}

impl Notice {
    pub fn ways(&self) -> &'static [Settle] {
        match &self.what {
            What::Replaced { .. } => &[Settle::Theirs, Settle::Mine],
            What::Clash { .. } => &[Settle::Theirs, Settle::Mine, Settle::Both],
            What::Refused { why: Refusal::Gone { .. }, .. } => &[Settle::BringBack, Settle::Drop],
            // What someone changed since can't be undone, however often it's tried.
            What::Refused { change, why: Refusal::ChangedSince { .. }, .. } if change.undoes.is_some() => &[Settle::Drop],
            What::Refused { why: Refusal::NotShared, .. } => &[Settle::Drop],
            What::Refused { .. } => &[Settle::Again, Settle::Drop],
            _ => &[Settle::Drop],
        }
    }
}

/// The patches of card `id` in `op`.
fn patches<'a>(op: &'a Op, id: &str, out: &mut Vec<&'a CardPatch>) {
    match op {
        Op::UpdateCard { card_id, patch } if card_id == id => out.push(patch),
        Op::Batch { ops } => ops.iter().for_each(|o| patches(o, id, out)),
        _ => {}
    }
}

/// Whether `mine` set all that `theirs` is about, and the card still has it.
fn still_mine(card: &Card, mine: &CardPatch, theirs: &CardPatch) -> bool {
    macro_rules! same {
        ($($f:ident),*) => { true $( && (theirs.$f.is_none() || mine.$f.as_ref() == Some(&card.$f)) )* };
    }
    let words = |list: &[crate::model::ChecklistItem], id: &Option<String>| list.iter().find(|i| i.id == *id).map(|i| i.text.clone());
    same!(title, description, card_type, priority, color, links, tags, due, people)
        && theirs.checklist.iter().flatten().all(|i| {
            let now = words(&card.checklist, &i.id);
            now.is_some() && mine.checklist.as_ref().is_some_and(|m| words(m, &i.id) == now)
        })
}

/// What `op` needs: cards and pages, and whether a card has to be in the archive.
fn needs(op: &Op, names: &[Named], out: &mut Vec<(Thing, bool)>) {
    let page = |title: &str| names.iter().find(|n| n.kind == Shelved::Page && same(&n.name, title)).map(|n| (Thing::Page(n.id.clone()), false));
    match op {
        Op::RemoveCard { card_id } | Op::UpdateCard { card_id, .. } | Op::MoveCard { card_id, .. } | Op::AddComment { card_id, .. } | Op::RemoveComment { card_id, .. } | Op::ArchiveCard { card_id } => {
            out.push((Thing::Card(card_id.clone()), false));
        }
        Op::RestoreCard { card_id, .. } | Op::PurgeArchived { card_id } => out.push((Thing::Card(card_id.clone()), true)),
        Op::WriteDoc { title, .. } | Op::RenameDoc { from: title, .. } => out.extend(page(title)),
        Op::Batch { ops } => ops.iter().for_each(|o| needs(o, names, out)),
        _ => {}
    }
}

fn removes(op: &Op, names: &[Named], thing: &Thing) -> bool {
    match (op, thing) {
        (Op::RemoveCard { card_id } | Op::ArchiveCard { card_id } | Op::PurgeArchived { card_id }, Thing::Card(id)) => card_id == id,
        (Op::WriteDoc { title, text: None }, Thing::Page(id)) => names.iter().any(|n| n.kind == Shelved::Page && n.id == *id && same(&n.name, title)),
        (Op::Batch { ops }, _) => ops.iter().any(|o| removes(o, names, thing)),
        _ => false,
    }
}

impl Loaded {
    fn there(&self, thing: &Thing, archived: bool) -> bool {
        let shown = &self.mirror.shown;
        match thing {
            Thing::Card(id) if archived => shown.ctx.archive.iter().any(|a| a.card.id == *id),
            Thing::Card(id) => shown.ctx.board.find_card(id).is_some(),
            Thing::Page(id) => shown.known(Shelved::Page, id).is_some_and(|k| !k.gone),
            Thing::File(_) => true,
        }
    }

    /// Takes back what removed the things that `change` needs.
    fn bring_back(&mut self, change: &Change, write_id: &str) -> Result<(), Refusal> {
        let gone = || Refusal::Invalid("That can't be brought back any more".into());
        let mut all = Vec::new();
        needs(&change.op, &change.names, &mut all);
        for (thing, archived) in all {
            if self.there(&thing, archived) {
                continue;
            }
            let mut log = self.heard.iter().rev().filter_map(|id| self.mirror.log.get(id));
            // What was deleted from the archive is gone for good.
            let entry = &log.find(|n| removes(&n.entry.op, &n.names, &thing)).filter(|n| n.entry.inverse.is_some()).ok_or_else(gone)?.entry;
            let (id, line) = (entry.id.clone(), Line { text: undo_text(&entry.text), card_id: entry.card_id.clone(), kind: "undo".into(), write_id: write_id.into() });
            let back = self.mirror.undo(&id, Author::User, Timestamp::now())?;
            self.lines.insert(back.id, line);
        }
        Ok(())
    }
}

impl Cloud {
    /// The message goes once what `how` stands for is done.
    pub fn settle(&self, notice: &str, how: Settle, write_id: &str) -> Result<(), StoreError> {
        let Some(n) = self.notices()?.into_iter().find(|n| n.id == notice) else { return Ok(()) };
        if !n.ways().contains(&how) {
            return Err(no("That doesn't go with this message"));
        }
        let board = n.board.as_deref().unwrap_or_default();
        match (&n.what, how) {
            (What::Replaced { replaced, .. }, Settle::Theirs) => self.use_theirs(board, replaced, n.at, write_id)?,
            (What::Clash { parts, .. }, Settle::Mine | Settle::Both) => self.use_mine(board, parts, how == Settle::Both, write_id)?,
            (What::Refused { change, text, .. }, Settle::Again | Settle::BringBack) => self.again(board, change, text, how == Settle::BringBack, write_id)?,
            _ => {}
        }
        self.done_with(notice)
    }

    fn done_with(&self, notice: &str) -> Result<(), StoreError> {
        let _lock = Lock::acquire(&self.dir.join("notices.lock"))?;
        let path = self.dir.join(NOTICES);
        let mut all: Vec<Notice> = lines(&path)?;
        all.retain(|n| n.id != notice);
        Ok(atomic_write(&path, &to_lines(&all)?)?)
    }

    fn use_theirs(&self, board: &str, r: &Replaced, told: Timestamp, write_id: &str) -> Result<(), StoreError> {
        let me = self.account()?.me;
        let patch = self.look(board, &me, |l| {
            let b = &l.mirror.shown.ctx.board;
            let card = b.find_card(&r.card).map(|(c, k)| &b.columns[c].cards[k])?;
            let log = l.activity(&me);
            // Its own newest change from before the message.
            let mine = log.iter().rev().filter(|e| e.who.as_ref() == Some(&me) && e.at <= told).find_map(|e| {
                let mut all = Vec::new();
                patches(&e.op, &r.card, &mut all);
                all.into_iter().rev().find(|p| about(p, &r.value))
            })?;
            let mut patch = r.value.clone();
            if let Some(theirs) = &mut patch.checklist {
                let mut list = card.checklist.clone();
                for item in &mut list {
                    if let Some(t) = theirs.iter().find(|t| t.id == item.id) {
                        item.text.clone_from(&t.text);
                    }
                }
                *theirs = list;
            }
            still_mine(card, mine, &r.value).then_some(patch)
        })?;
        let patch = patch.ok_or_else(|| no("It was changed again since"))?;
        self.execute(board, Op::UpdateCard { card_id: r.card.clone(), patch }, None, Author::User, write_id).map(drop)
    }

    fn use_mine(&self, board: &str, parts: &[(Thing, Clash)], both: bool, write_id: &str) -> Result<(), StoreError> {
        let me = self.account()?.me;
        let ops = self.look(board, &me, |l| {
            let shown = &l.mirror.shown;
            let mut ops = Vec::new();
            let mut left = parts;
            // All of one page or description stand together.
            while let Some((thing, _)) = left.first() {
                let (these, rest) = left.split_at(left.iter().take_while(|p| p.0 == *thing).count());
                left = rest;
                let new = |text: &str| these.iter().fold(text.to_string(), |t, (_, c)| put_back(&t, c, both));
                ops.push(match thing {
                    Thing::Card(id) => {
                        let (c, k) = shown.ctx.board.find_card(id)?;
                        let description = Some(new(&shown.ctx.board.columns[c].cards[k].description));
                        Op::UpdateCard { card_id: id.clone(), patch: CardPatch { description, ..Default::default() } }
                    }
                    Thing::Page(id) => {
                        let title = &shown.known(Shelved::Page, id).filter(|k| !k.gone)?.name;
                        Op::WriteDoc { title: title.clone(), text: Some(new(shown.shelf.pages.get(title)?)) }
                    }
                    Thing::File(_) => return None,
                });
            }
            Some(ops)
        })?;
        let mut ops = ops.ok_or_else(|| no("It isn't on the board any more"))?;
        let op = if ops.len() == 1 { ops.remove(0) } else { Op::Batch { ops } };
        self.execute(board, op, None, Author::User, write_id).map(drop)
    }

    fn again(&self, board: &str, old: &Change, text: &str, back: bool, write_id: &str) -> Result<(), StoreError> {
        let account = self.may_change()?;
        let say = self.edit(board, &account.me, |l| {
            let refuse = |r: Refusal| no(account.reason(&r));
            if back {
                l.bring_back(old, write_id).map_err(refuse)?;
            }
            let shown = &l.mirror.shown;
            let (_, card_id) = describe_on(&old.op, &shown.ctx, &shown.shelf);
            let mut say: Vec<What> = Vec::new();
            if old.undoes.is_none() {
                say.extend(l.mirror.replaces(old).into_iter().map(|r| What::Replaced { title: shown.card_title(&r.card).unwrap_or_default(), replaced: Box::new(r) }));
            }
            let made = l.mirror.again(old, Timestamp::now()).map_err(refuse)?;
            let kind = if old.undoes.is_some() { "undo".into() } else { kind(&old.op) };
            l.lines.insert(made.change.id.clone(), Line { text: text.into(), card_id, kind, write_id: write_id.into() });
            if !made.clashes.is_empty() {
                say.push(What::Clash { change: Box::new(made.change), parts: made.clashes });
            }
            Ok(say)
        })?;
        say.into_iter().try_for_each(|w| self.tell(Some(board), w))
    }

    /// Oldest first.
    pub fn waiting(&self) -> Result<Vec<Waits>, StoreError> {
        let me = self.account()?.me;
        let mut all = Vec::new();
        for board in self.boards() {
            all.extend(self.look(&board, &me, |l| {
                let waits = l.mirror.pending.iter().filter(|c| matches!(c.stage, Stage::Waiting | Stage::Sent) && !l.mirror.log.contains_key(&c.id));
                waits.map(|c| Waits { board: board.clone(), text: l.line(&c.id).map(|l| l.text.clone()).unwrap_or_default(), at: c.at }).collect::<Vec<_>>()
            })?);
        }
        all.sort_by_key(|w| w.at);
        Ok(all)
    }
}

/// Whether `p` sets something that `value` is about.
fn about(p: &CardPatch, value: &CardPatch) -> bool {
    macro_rules! any {
        ($($f:ident),*) => { false $( || (p.$f.is_some() && value.$f.is_some()) )* };
    }
    any!(title, description, card_type, priority, color, links, tags, due, people, checklist)
}
