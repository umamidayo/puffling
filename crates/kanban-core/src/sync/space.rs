//! A shared board with its pages and files, and what is remembered about each thing on it.
use super::change::{Named, Shelved, id_of, mentions};
use super::fit::{Refusal, Thing};
use super::list::give_ids;
use super::referee::Numbered;
use super::wire::MAX_PAGE;
use crate::ids::is_safe;
use crate::model::Layout;
use crate::ops::docs::sanitize_title;
use crate::ops::{BoardCtx, Op, OpError, Stamp, apply_on};
use crate::shelf::{Memory, Shelf, same};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// A change's number and whose it was.
type Touch = (u64, String);

/// What is remembered about a card, page or file, also after it's gone.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Known {
    /// A page's or file's name; a deleted card's title.
    pub name: String,
    pub gone: bool,
    /// The last change to it, and the last one by anyone else than that person.
    last: Option<Touch>,
    other: Option<Touch>,
    /// The last change to each of a card's fields.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    fields: BTreeMap<String, Touch>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Space<S = Memory> {
    pub ctx: BoardCtx,
    pub shelf: S,
    cards: BTreeMap<String, Known>,
    pages: BTreeMap<String, Known>,
    files: BTreeMap<String, Known>,
}

impl Space {
    /// A board that someone sends to be shared. What it says about people isn't taken over, as the sender could have
    /// made that up.
    pub fn received(mut ctx: BoardCtx, pages: Vec<(Named, String)>, files: Vec<Named>) -> Result<Space, Refusal> {
        let no = |why: String| Err(Refusal::Invalid(why));
        if !is_safe(&ctx.board.id) {
            return no("the board has no proper id".into());
        }
        ctx.board.layout = Layout::default();
        let (mut ids, mut columns) = (BTreeSet::new(), BTreeSet::new());
        for card in ctx.board.columns.iter_mut().flat_map(|c| &mut c.cards).chain(ctx.archive.iter_mut().map(|a| &mut a.card)) {
            if !ids.insert(card.id.clone()) {
                return no(format!("two cards have the id {}", card.id));
            }
            card.comments.iter_mut().for_each(|c| c.who = None);
            (card.people, card.last_moved_who) = (Vec::new(), None);
        }
        if !ctx.board.columns.iter().all(|c| columns.insert(&c.id)) {
            return no("two columns have the same id".into());
        }
        let mut space = Space::new(ctx, Memory::default());
        let mut names = BTreeSet::new();
        for (named, text) in pages.iter().map(|(n, t)| (n, Some(t))).chain(files.iter().map(|n| (n, None))) {
            if sanitize_title(&named.name) != named.name || named.name.starts_with('.') && named.kind == Shelved::File {
                return no(format!("“{}” can't be a name", named.name));
            }
            if (named.kind == Shelved::Page) != text.is_some() || !is_safe(&named.id) {
                return no(format!("“{}” has no proper id", named.name));
            }
            if space.known(named.kind, &named.id).is_some() || !names.insert((named.kind, named.name.to_lowercase())) {
                return no(format!("there are two called “{}”", named.name));
            }
            match text {
                Some(t) if t.len() > MAX_PAGE => return no(format!("the page “{}” is over 5 MB", named.name)),
                Some(t) => drop(space.shelf.pages.insert(named.name.clone(), t.clone())),
                None => drop(space.shelf.files.insert(named.name.clone())),
            }
            space.name(named);
        }
        Ok(space)
    }
}

impl<S: Shelf> Space<S> {
    /// An empty shelf, or one whose pages and files get their ids from [`Space::name`].
    pub fn new(mut ctx: BoardCtx, shelf: S) -> Space<S> {
        // Once for everyone: ids that each computer made up would make one list look like two.
        let cards = ctx.board.columns.iter_mut().flat_map(|c| &mut c.cards).chain(ctx.archive.iter_mut().map(|a| &mut a.card));
        cards.for_each(|c| give_ids(&mut c.checklist));
        Space { ctx, shelf, cards: BTreeMap::new(), pages: BTreeMap::new(), files: BTreeMap::new() }
    }

    fn all(&self, kind: Shelved) -> &BTreeMap<String, Known> {
        match kind {
            Shelved::Page => &self.pages,
            Shelved::File => &self.files,
        }
    }

    fn all_mut(&mut self, kind: Shelved) -> &mut BTreeMap<String, Known> {
        match kind {
            Shelved::Page => &mut self.pages,
            Shelved::File => &mut self.files,
        }
    }

    pub fn known(&self, kind: Shelved, id: &str) -> Option<&Known> {
        self.all(kind).get(id)
    }

    /// The id of the page or file that has this name now.
    pub fn id(&self, kind: Shelved, name: &str) -> Option<&str> {
        let name = sanitize_title(name);
        self.all(kind).iter().find(|(_, k)| !k.gone && same(&k.name, &name)).map(|(id, _)| id.as_str())
    }

    /// The names of all pages or files that have an id and are there, sorted ignoring case.
    #[cfg(test)]
    pub(super) fn names(&self, kind: Shelved) -> Vec<String> {
        let mut v: Vec<String> = self.all(kind).values().filter(|k| !k.gone).map(|k| k.name.clone()).collect();
        v.sort_by_key(|n| n.to_lowercase());
        v
    }

    /// Says that a page or file is there and what it's called.
    pub fn name(&mut self, named: &Named) {
        let known = self.all_mut(named.kind).entry(named.id.clone()).or_default();
        (known.name, known.gone) = (sanitize_title(&named.name), false);
    }

    /// The last change to a thing by someone other than `who`.
    pub fn touched(&self, thing: &Thing, who: &str) -> Option<&Touch> {
        let known = match thing {
            Thing::Card(id) => self.cards.get(id),
            Thing::Page(id) => self.pages.get(id),
            Thing::File(id) => self.files.get(id),
        }?;
        [&known.last, &known.other].into_iter().flatten().find(|(_, w)| w != who)
    }

    /// The last change to a field of a card, named as in its file.
    pub(super) fn set_by(&self, card: &str, field: &str) -> Option<&Touch> {
        self.cards.get(card)?.fields.get(field)
    }

    pub fn card_title(&self, id: &str) -> Option<String> {
        let cards = self.ctx.board.columns.iter().flat_map(|c| &c.cards).chain(self.ctx.archive.iter().map(|a| &a.card));
        cards.into_iter().find(|c| c.id == id).map(|c| c.title.clone()).or_else(|| self.cards.get(id).map(|k| k.name.clone()))
    }

    /// `names`, and the ids of everything else that `ops` name and that is there.
    pub(super) fn named(&self, ops: &[&Op], names: &[Named]) -> Vec<Named> {
        let mut out: Vec<Named> = names.to_vec();
        // Each name once, as a page can have very many links.
        let there: HashMap<_, _> = [(Shelved::Page, &self.pages), (Shelved::File, &self.files)]
            .into_iter()
            .flat_map(|(kind, all)| all.iter().filter(|(_, k)| !k.gone).map(move |(id, k)| ((kind, k.name.to_lowercase()), (id, k))))
            .collect();
        let mentioned: BTreeSet<_> = ops.iter().flat_map(|o| mentions(o)).map(|(kind, name)| (kind, sanitize_title(&name).to_lowercase())).collect();
        for key in mentioned {
            if let Some((id, k)) = there.get(&key)
                && id_of(&out, key.0, &k.name).is_none()
            {
                out.push(Named { kind: key.0, name: k.name.clone(), id: id.to_string() });
            }
        }
        out
    }

    /// Applies an op that fits, and keeps the names in step. `names` has the ids of new pages and files.
    pub fn play(&mut self, op: &Op, stamp: &Stamp, names: &[Named]) -> Result<Option<Op>, OpError> {
        if op.has_patch() {
            return Err(OpError::Invalid("only a log on one computer has this".into()));
        }
        let mut titles = Vec::new();
        for thing in self.things(op, names) {
            if let Thing::Card(id) = thing {
                titles.push((self.card_title(&id), id));
            }
        }
        let old = match op {
            Op::WriteDoc { title, .. } | Op::RenameDoc { from: title, .. } => self.id(Shelved::Page, title).map(String::from),
            Op::RemoveFile { name } => self.id(Shelved::File, name).map(String::from),
            _ => None,
        };
        let inverse = apply_on(&mut self.ctx, &mut self.shelf, op, stamp)?;
        for (title, id) in titles {
            self.cards.entry(id).or_default().name = title.unwrap_or_default();
        }
        let name = |kind, name: &str, id: Option<String>| id.map(|id| Named { kind, name: name.into(), id });
        let given = |kind, name: &str| id_of(names, kind, name).map(String::from);
        match (op, &inverse) {
            (Op::WriteDoc { title, text: Some(_) }, _) => {
                if let Some(n) = name(Shelved::Page, title, old.or_else(|| given(Shelved::Page, title))) {
                    self.name(&n);
                }
            }
            (Op::RenameDoc { .. }, Some(Op::RenameDoc { from: now, .. })) => {
                if let Some(n) = name(Shelved::Page, now, old) {
                    self.name(&n);
                }
            }
            (Op::AddFile { name: file, .. } | Op::RestoreFile { name: file }, _) => {
                if let Some(n) = name(Shelved::File, file, given(Shelved::File, file)) {
                    self.name(&n);
                }
            }
            (Op::WriteDoc { text: None, .. } | Op::RemoveFile { .. }, _) => {
                let kind = if matches!(op, Op::WriteDoc { .. }) { Shelved::Page } else { Shelved::File };
                if let Some(k) = old.and_then(|id| self.all_mut(kind).get_mut(&id)) {
                    k.gone = true;
                }
            }
            _ => {}
        }
        Ok(inverse)
    }

    /// Remembers who made change `seq`, for the things it changed.
    pub fn touch(&mut self, op: &Op, names: &[Named], seq: u64, who: &str) {
        if let Op::Batch { ops } = op {
            return ops.iter().for_each(|o| self.touch(o, names, seq, who));
        }
        if let Op::UpdateCard { card_id, patch } = op
            && let Ok(serde_json::Value::Object(set)) = serde_json::to_value(patch)
        {
            let fields = &mut self.cards.entry(card_id.clone()).or_default().fields;
            fields.extend(set.into_iter().map(|(field, _)| (field, (seq, who.to_string()))));
        }
        for thing in self.things(op, names) {
            let known = match thing {
                Thing::Card(id) => self.cards.entry(id).or_default(),
                Thing::Page(id) => self.pages.entry(id).or_default(),
                Thing::File(id) => self.files.entry(id).or_default(),
            };
            if known.last.as_ref().is_some_and(|(_, w)| w != who) {
                known.other = known.last.take();
            }
            known.last = Some((seq, who.into()));
        }
    }

    /// Does the numbered change that comes next.
    pub fn hear(&mut self, n: &Numbered) -> Result<(), OpError> {
        let (e, who) = (&n.entry, n.entry.who.as_deref());
        self.play(&e.op, &Stamp { by: e.by, who, now: e.at }, &n.names)?;
        self.touch(&e.op, &n.names, n.seq, who.unwrap_or_default());
        Ok(())
    }

    fn things(&self, op: &Op, names: &[Named]) -> Vec<Thing> {
        let on_shelf = |kind, name: &str| id_of(names, kind, name).or_else(|| self.id(kind, name)).map(String::from);
        match op {
            Op::AddCard { card, .. } => vec![Thing::Card(card.id.clone())],
            Op::RemoveCard { card_id }
            | Op::UpdateCard { card_id, .. }
            | Op::MoveCard { card_id, .. }
            | Op::AddComment { card_id, .. }
            | Op::RemoveComment { card_id, .. }
            | Op::ArchiveCard { card_id }
            | Op::RestoreCard { card_id, .. }
            | Op::PurgeArchived { card_id } => vec![Thing::Card(card_id.clone())],
            Op::WriteDoc { title, .. } | Op::RenameDoc { from: title, .. } => on_shelf(Shelved::Page, title).map(Thing::Page).into_iter().collect(),
            Op::AddFile { name, .. } | Op::RemoveFile { name } | Op::RestoreFile { name } => on_shelf(Shelved::File, name).map(Thing::File).into_iter().collect(),
            Op::Batch { ops } => ops.iter().flat_map(|o| self.things(o, names)).collect(),
            _ => Vec::new(),
        }
    }

    /// The same for everyone who has the same board. It finds mistakes; it doesn't protect from anyone.
    pub fn checksum(&self) -> String {
        let board = crate::model::Board { layout: Layout::default(), looks: Default::default(), ..self.ctx.board.clone() };
        let titles = self.shelf.titles().unwrap_or_default();
        let pages: Vec<_> = titles.iter().map(|t| (t, self.shelf.page(t).unwrap_or_default())).collect();
        let names = [&self.pages, &self.files].map(|m| m.iter().map(|(id, k)| (id, &k.name, k.gone)).collect::<Vec<_>>());
        let all = (board, &self.ctx.archive, pages, self.shelf.files(), names);
        let json = serde_json::to_vec(&all).unwrap_or_default();
        // FNV-1a: the same in every Rust version, unlike std's hasher.
        let sum = json.iter().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| (h ^ u64::from(*b)).wrapping_mul(0x100_0000_01b3));
        format!("{sum:016x}")
    }
}
