//! Fitting a change to a board that others have changed since: merged where it can be, refused where it can't.
use super::change::{Change, Named, Shelved, id_of};
use super::list::{MAX_MERGED, give_ids, merge_checklist, merge_set, reworded};
use super::space::Space;
use super::text::{Clash, Merged, merge_text};
use super::wire::{MAX_DEPTH, MAX_PAGE, MAX_PARTS};
use crate::model::Card;
use crate::ops::docs::{free_title, relink_all, sanitize_title};
use crate::ops::files::free_name;
use crate::ops::{BoardCtx, CardPatch, Op, OpError, Stamp, apply_on, still_current};
use crate::shelf::{Memory, Shelf, same};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Thing {
    Card(String),
    Page(String),
    File(String),
}

/// Values of a card that this change replaced, set by `who` and never seen by the sender. Of a checklist, only the
/// items whose words were replaced.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Replaced {
    pub card: String,
    pub value: CardPatch,
    pub who: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Refusal {
    Gone { what: String, who: Option<String> },
    ChangedSince { what: String, who: Option<String> },
    /// The layout is everyone's own.
    NotShared,
    Invalid(String),
}

pub struct Fitted {
    pub op: Op,
    /// Ids of the page or file it's about, by the name it has now.
    pub names: Vec<Named>,
    pub replaced: Vec<Replaced>,
    pub clashes: Vec<(Thing, Clash)>,
    pub renamed: Vec<(Shelved, String, String)>,
}

/// A change to take back: the op that does it, what it did, the names in both, and its number if it has one.
#[derive(Clone, Copy)]
pub struct Undone<'a> {
    pub op: &'a Op,
    pub was: &'a Op,
    pub names: &'a [Named],
    pub since: Option<u64>,
}

fn invalid(why: &str) -> Refusal {
    Refusal::Invalid(why.into())
}

fn count(op: &Op) -> usize {
    if let Op::Batch { ops } = op { 1 + ops.iter().map(count).sum::<usize>() } else { 1 }
}

fn depth(op: &Op) -> usize {
    if let Op::Batch { ops } = op { 1 + ops.iter().map(depth).max().unwrap_or(0) } else { 0 }
}

/// What each part of a batch replaced. A batch is taken back from its last part to its first.
fn parts(count: usize, was: Option<&Op>) -> Vec<Option<&Op>> {
    match was {
        Some(Op::Batch { ops: w }) if w.len() == count => w.iter().rev().map(Some).collect(),
        Some(Op::Batch { .. }) | None => vec![None; count],
        Some(one) => std::iter::once(Some(one)).chain(std::iter::repeat(None)).take(count).collect(),
    }
}

/// Where something goes among `ids` (itself left out): after its neighbour, or else by number.
fn place(ids: Vec<&String>, after: Option<&Option<String>>, index: usize) -> usize {
    match after {
        Some(None) => 0,
        Some(Some(a)) => ids.iter().position(|i| *i == a).map_or(index, |i| i + 1),
        None => index,
    }
    .min(ids.len())
}

impl<S: Shelf> Space<S> {
    /// `change` by `who` as it counts on this board.
    pub fn fit(&self, change: &Change, who: &str, undone: Option<Undone>) -> Result<Fitted, Refusal> {
        let (op, was, names, since) = match undone {
            Some(u) => (u.op, Some(u.was), u.names, u.since.unwrap_or(change.seen)),
            None => (&change.op, change.was.as_ref(), &change.names[..], change.seen),
        };
        // Each part is tried on a copy of the board.
        if count(op) > MAX_PARTS + 1 || depth(op) > MAX_DEPTH {
            return Err(invalid("that's too many changes at once"));
        }
        // One name for each id, whatever was sent.
        let by_id: BTreeMap<_, _> = names.iter().map(|n| ((n.kind, &n.id), &n.name)).collect();
        let renames = by_id
            .into_iter()
            .filter_map(|((kind, id), old)| Some((old.clone(), self.known(kind, id)?.name.clone())))
            .filter(|(old, now)| old != now)
            .collect();
        let stamp = Stamp { by: change.by, who: Some(who), now: change.at };
        let out = Fitted { op: op.clone(), names: Vec::new(), replaced: Vec::new(), clashes: Vec::new(), renamed: Vec::new() };
        let mut fit = Fit { space: self, stamp, who, names, renames, since, undo: undone.is_some(), after: change.after.iter(), out };
        let op = fit.one(op, was, &self.ctx)?;
        if matches!(&op, Op::WriteDoc { text: Some(t), .. } if t.len() > MAX_PAGE) {
            return Err(invalid("a page can't be over 5 MB"));
        }
        Ok(Fitted { op, ..fit.out })
    }

    /// Why `apply` said no, in words for people.
    pub(super) fn refusal(&self, e: OpError, who: &str) -> Refusal {
        match e {
            OpError::CardNotFound(id) => self.gone(&Thing::Card(id), who),
            OpError::ColumnNotFound(_) => invalid("that column was deleted"),
            OpError::ColumnNotEmpty(_) => invalid("that column has cards"),
            OpError::EntryNotFound(_) => invalid("that priority, type or tag was deleted"),
            OpError::Invalid(why) => Refusal::Invalid(why),
            e => Refusal::Invalid(e.to_string()),
        }
    }

    fn what(&self, thing: &Thing) -> String {
        match thing {
            Thing::Card(id) => self.card_title(id),
            Thing::Page(id) => self.known(Shelved::Page, id).map(|k| k.name.clone()),
            Thing::File(id) => self.known(Shelved::File, id).map(|k| k.name.clone()),
        }
        .unwrap_or_default()
    }

    fn gone(&self, thing: &Thing, who: &str) -> Refusal {
        Refusal::Gone { what: self.what(thing), who: self.touched(thing, who).map(|t| t.1.clone()) }
    }

    fn changed(&self, thing: &Thing, who: &str) -> Refusal {
        Refusal::ChangedSince { what: self.what(thing), who: self.touched(thing, who).map(|t| t.1.clone()) }
    }
}

struct Fit<'a, S> {
    space: &'a Space<S>,
    stamp: Stamp<'a>,
    who: &'a str,
    names: &'a [Named],
    /// Pages and files that have another name now than the sender knew.
    renames: Vec<(String, String)>,
    since: u64,
    undo: bool,
    after: std::slice::Iter<'a, Option<String>>,
    out: Fitted,
}

impl<S: Shelf> Fit<'_, S> {
    fn text(&self, text: &str) -> String {
        relink_all(text, &self.renames).unwrap_or_else(|| text.into())
    }

    fn links(&self, links: &[String]) -> Vec<String> {
        links.iter().map(|l| self.renames.iter().find(|(old, _)| old == l).map_or(l, |(_, now)| now).clone()).collect()
    }

    fn gone(&self, thing: &Thing) -> Refusal {
        self.space.gone(thing, self.who)
    }

    /// Someone else changed it, and the sender hadn't seen that.
    fn unseen(&self, thing: &Thing) -> Option<String> {
        self.space.touched(thing, self.who).filter(|(seq, _)| *seq > self.since).map(|t| t.1.clone())
    }

    fn delete(&self, thing: &Thing) -> Result<(), Refusal> {
        if self.unseen(thing).is_some() { Err(self.space.changed(thing, self.who)) } else { Ok(()) }
    }

    fn merge(&mut self, thing: &Thing, base: &str, mine: &str, now: &str) -> Result<String, Refusal> {
        let Merged { text, clashes } = merge_text(base, mine, now);
        if self.undo && !clashes.is_empty() {
            return Err(self.space.changed(thing, self.who));
        }
        self.out.clashes.extend(clashes.into_iter().map(|c| (thing.clone(), c)));
        Ok(text)
    }

    fn id(&self, kind: Shelved, name: &str) -> Result<String, Refusal> {
        id_of(self.names, kind, name).map(String::from).ok_or_else(|| invalid("that page or file has no id"))
    }

    fn one(&mut self, op: &Op, was: Option<&Op>, ctx: &BoardCtx) -> Result<Op, Refusal> {
        let mut op = op.clone();
        let on_board = |id: &str| ctx.board.find_card(id).map(|(c, k)| &ctx.board.columns[c].cards[k]);
        let archived = |id: &str| ctx.archive.iter().find(|a| a.card.id == id);
        // The cards of the column it goes to; the first one when that's gone, as `apply` does.
        let cards_of = |column: &str, but: &str| -> Vec<&String> {
            let i = ctx.board.column_index(column).unwrap_or(0);
            ctx.board.columns.get(i).into_iter().flat_map(|c| &c.cards).map(|c| &c.id).filter(|i| *i != but).collect()
        };
        let columns = |but: &str| -> Vec<&String> { ctx.board.columns.iter().map(|c| &c.id).filter(|i| *i != but).collect() };
        match &mut op {
            Op::SetLayout { .. } => return Err(Refusal::NotShared),
            Op::Batch { ops } => {
                let mut ctx = ctx.clone();
                let parts = parts(ops.len(), was);
                for (op, was) in ops.iter_mut().zip(parts) {
                    if matches!(op, Op::WriteDoc { .. } | Op::RenameDoc { .. } | Op::AddFile { .. } | Op::RemoveFile { .. } | Op::RestoreFile { .. }) {
                        return Err(invalid("pages and files can't be changed together with other things"));
                    }
                    *op = self.one(op, was, &ctx)?;
                    apply_on(&mut ctx, &mut Memory::default(), op, &self.stamp).map_err(|e| self.space.refusal(e, self.who))?;
                }
            }
            Op::UpdateCard { card_id, patch } => {
                let thing = Thing::Card(card_id.clone());
                let card = on_board(card_id).ok_or_else(|| self.gone(&thing))?;
                let was = match was {
                    Some(Op::UpdateCard { card_id: id, patch }) if id == card_id => patch.clone(),
                    _ => CardPatch::default(),
                };
                self.card(&thing, card, patch, &was)?;
            }
            Op::AddCard { column_id, index, card } => {
                if archived(&card.id).is_some() {
                    return Err(invalid("that card is in the archive"));
                }
                card.links = self.links(&card.links);
                give_ids(&mut card.checklist);
                *index = place(cards_of(column_id, &card.id), self.after.next(), *index);
            }
            Op::MoveCard { card_id, to_column, to_index } => {
                on_board(card_id).ok_or_else(|| self.gone(&Thing::Card(card_id.clone())))?;
                *to_index = place(cards_of(to_column, card_id), self.after.next(), *to_index);
            }
            Op::RestoreCard { card_id, to_column, to_index } => {
                if on_board(card_id).is_some() {
                    return Err(invalid("that card is already back"));
                }
                let from = archived(card_id).ok_or_else(|| self.gone(&Thing::Card(card_id.clone())))?;
                let cards = cards_of(to_column.as_ref().unwrap_or(&from.from_column_id), card_id);
                let after = self.after.next();
                *to_index = to_index.map(|i| place(cards, after, i));
            }
            Op::AddComment { card_id, .. } | Op::RemoveComment { card_id, .. } | Op::ArchiveCard { card_id } => {
                on_board(card_id).ok_or_else(|| self.gone(&Thing::Card(card_id.clone())))?;
            }
            Op::RemoveCard { card_id } => {
                let thing = Thing::Card(card_id.clone());
                on_board(card_id).ok_or_else(|| self.gone(&thing))?;
                self.delete(&thing)?;
            }
            Op::PurgeArchived { card_id } => {
                let thing = Thing::Card(card_id.clone());
                if on_board(card_id).is_some() || archived(card_id).is_some() {
                    self.delete(&thing)?;
                }
            }
            Op::AddColumn { column, index } => {
                if !column.cards.is_empty() {
                    return Err(invalid("a new column can't have cards"));
                }
                *index = place(columns(&column.id), self.after.next(), *index);
            }
            Op::MoveColumn { column_id, to_index } => *to_index = place(columns(column_id), self.after.next(), *to_index),
            Op::WriteDoc { title, text: Some(text) } => {
                let id = self.id(Shelved::Page, title)?;
                let (mine, thing) = (self.text(text), Thing::Page(id.clone()));
                match self.space.known(Shelved::Page, &id) {
                    // The delete that this undoes has been undone by someone's writing.
                    Some(k) if !k.gone && self.undo && matches!(was, Some(Op::WriteDoc { text: None, .. })) => return Err(self.space.changed(&thing, self.who)),
                    Some(k) if !k.gone => {
                        let now = self.space.shelf.page(&k.name).map_err(|e| self.space.refusal(e, self.who))?;
                        let base = match was {
                            Some(Op::WriteDoc { text, .. }) => self.text(text.as_deref().unwrap_or_default()),
                            _ => now.clone(),
                        };
                        *text = self.merge(&thing, &base, &mine, &now)?;
                        *title = k.name.clone();
                    }
                    // Undoing what someone wrote on a page that's gone doesn't bring the page back.
                    Some(_) if self.undo && matches!(was, Some(Op::WriteDoc { text: Some(_), .. })) => return Err(self.gone(&thing)),
                    known => {
                        let wanted = known.map_or_else(|| sanitize_title(title), |k| k.name.clone());
                        let name = free_title(&self.space.shelf, &wanted, None);
                        if name != wanted {
                            self.out.renamed.push((Shelved::Page, title.clone(), name.clone()));
                        }
                        (*title, *text) = (name, mine);
                    }
                }
                self.out.names.push(Named { kind: Shelved::Page, name: title.clone(), id });
            }
            Op::WriteDoc { title, text: None } => {
                (*title, _) = self.there(Shelved::Page, title)?;
                self.delete(&Thing::Page(self.out.names[0].id.clone()))?;
            }
            Op::RenameDoc { from, to } => {
                let (name, thing) = self.there(Shelved::Page, from)?;
                if self.undo && !same(&name, &sanitize_title(from)) {
                    return Err(self.space.changed(&thing, self.who));
                }
                let free = free_title(&self.space.shelf, to, Some(&name));
                if free != sanitize_title(to) {
                    self.out.renamed.push((Shelved::Page, to.clone(), free.clone()));
                }
                (*from, *to) = (name, free);
            }
            Op::AddFile { name, .. } => {
                let id = self.id(Shelved::File, name)?;
                if self.space.known(Shelved::File, &id).is_some() {
                    return Err(invalid("that file is already here"));
                }
                let free = free_name(&self.space.shelf, name);
                if free != *name {
                    self.out.renamed.push((Shelved::File, name.clone(), free.clone()));
                }
                *name = free;
                self.out.names.push(Named { kind: Shelved::File, name: name.clone(), id });
            }
            Op::RemoveFile { name } => {
                let (now, thing) = self.there(Shelved::File, name)?;
                self.delete(&thing)?;
                *name = now;
            }
            Op::RestoreFile { name } => {
                let id = self.id(Shelved::File, name)?;
                let known = self.space.known(Shelved::File, &id).ok_or_else(|| self.gone(&Thing::File(id.clone())))?;
                if !known.gone {
                    return Err(invalid("that file is already back"));
                }
                if self.space.id(Shelved::File, &known.name).is_some() {
                    return Err(invalid("another file has that name now"));
                }
                *name = known.name.clone();
                self.out.names.push(Named { kind: Shelved::File, name: name.clone(), id });
            }
            _ => {
                let same = match was {
                    Some(Op::RenameBoard { name }) => ctx.board.name == *name,
                    Some(Op::SetBoardIcon { icon }) => ctx.board.icon == *icon,
                    Some(Op::SetBoardColor { color }) => ctx.board.color == *color,
                    Some(was) => still_current(ctx, was),
                    None => true,
                };
                if self.undo && !same {
                    return Err(Refusal::ChangedSince { what: ctx.board.name.clone(), who: None });
                }
            }
        }
        Ok(op)
    }

    /// A page or file that must be there: the name it has now.
    fn there(&mut self, kind: Shelved, name: &str) -> Result<(String, Thing), Refusal> {
        let id = self.id(kind, name)?;
        let thing = match kind {
            Shelved::Page => Thing::Page(id.clone()),
            Shelved::File => Thing::File(id.clone()),
        };
        let Some(k) = self.space.known(kind, &id).filter(|k| !k.gone) else { return Err(self.gone(&thing)) };
        self.out.names.push(Named { kind, name: k.name.clone(), id });
        Ok((k.name.clone(), thing))
    }

    /// Tells that this change replaces another person's value that its sender hadn't seen.
    fn replaced(&mut self, card: &Card, field: &str, set: impl FnOnce(&mut CardPatch)) {
        let Some((_, who)) = self.space.set_by(&card.id, field).filter(|(seq, who)| *seq > self.since && who != self.who) else { return };
        let at = self.out.replaced.iter().position(|r| r.card == card.id && r.who.as_ref() == Some(who)).unwrap_or_else(|| {
            self.out.replaced.push(Replaced { card: card.id.clone(), value: CardPatch::default(), who: Some(who.clone()) });
            self.out.replaced.len() - 1
        });
        set(&mut self.out.replaced[at].value);
    }

    fn card(&mut self, thing: &Thing, card: &Card, patch: &mut CardPatch, was: &CardPatch) -> Result<(), Refusal> {
        // The last value counts. The other one is told about, with who set it.
        macro_rules! single {
            ($($f:ident $name:literal),*) => { $(
                if let (Some(mine), Some(was)) = (&patch.$f, &was.$f)
                    && *was != card.$f
                    && *mine != card.$f
                {
                    if self.undo {
                        return Err(self.space.changed(thing, self.who));
                    }
                    self.replaced(card, $name, |p| p.$f = Some(card.$f.clone()));
                }
            )* };
        }
        single!(title "title", card_type "type", priority "priority", color "color", due "due");
        // A list too long to merge is one value, like a title.
        macro_rules! whole {
            ($f:ident $name:literal) => {{
                let long = [&patch.$f, &was.$f, &Some(card.$f.clone())].into_iter().flatten().any(|l| l.len() > MAX_MERGED);
                if long {
                    single!($f $name);
                }
                long
            }};
        }
        if let Some(mine) = &mut patch.description {
            *mine = self.merge(thing, was.description.as_ref().unwrap_or(&card.description), mine, &card.description)?;
        }
        patch.links = patch.links.as_ref().map(|l| self.links(l));
        if !whole!(links "links")
            && let Some(mine) = &mut patch.links
        {
            let base = was.links.as_ref().map_or_else(|| card.links.clone(), |l| self.links(l));
            *mine = merge_set(&base, mine, &card.links);
        }
        if !whole!(tags "tags")
            && let Some(mine) = &mut patch.tags
        {
            *mine = merge_set(was.tags.as_ref().unwrap_or(&card.tags), mine, &card.tags);
        }
        if !whole!(people "people")
            && let Some(mine) = &mut patch.people
        {
            *mine = merge_set(was.people.as_ref().unwrap_or(&card.people), mine, &card.people);
        }
        if !whole!(checklist "checklist")
            && let Some(mine) = &mut patch.checklist
        {
            let base = was.checklist.as_ref().unwrap_or(&card.checklist);
            let lost = reworded(base, mine, &card.checklist);
            if self.undo && !lost.is_empty() {
                return Err(self.space.changed(thing, self.who));
            }
            if !lost.is_empty() {
                self.replaced(card, "checklist", |p| p.checklist = Some(lost));
            }
            *mine = merge_checklist(base, mine, &card.checklist);
        }
        patch.checklist.iter_mut().for_each(|l| give_ids(l));
        Ok(())
    }
}
