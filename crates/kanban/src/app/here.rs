//! Where I am on the team's boards, and where the others are.
use super::docs::editor::Editor;
use super::docs::spans::offset_of;
use super::menus::{Group, MenuId, Msg as MenuMsg};
use super::people::{Who, faces};
use super::{App, BoardTab, Message, Modal};
use crate::theme::{tok, ts};
use crate::widgets::carets::{Mark, SHINE};
use crate::widgets::controls::{Badge, Strip, hint};
use crate::widgets::live::live;
use crate::widgets::popup::At;
use iced::widget::{container, tooltip::Position};
use iced::{Element, Task};
use kanban_core::markdown::Block;
use kanban_core::model::Author;
use kanban_core::sync::wire::{Caret, NEAR, On, Spot};
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// Someone types until so long after their last key.
const TYPES: Duration = Duration::from_secs(2);
/// Someone whose cursor stays in its place for so long isn't typing: their connection is gone.
const STILL: Duration = Duration::from_secs(5);
/// So many faces at the top; the rest is a number.
const FACES: usize = 4;
/// A cursor isn't looked for further away than so many blocks.
const FAR: usize = 50;

#[derive(Default)]
pub struct Here {
    pub others: Vec<Other>,
    /// What the server was told.
    told: Option<Spot>,
    /// The last key in a page.
    typed: Option<Instant>,
}

pub struct Other {
    pub person: String,
    pub spot: Spot,
    /// The name of the page they're in.
    pub page: Option<String>,
    since: Instant,
    still: bool,
}

impl Other {
    fn types(&self) -> bool {
        !self.still && matches!(self.spot.on, On::Page { caret: Some(Caret { typing: true, .. }), .. })
    }
}

#[derive(Debug, Clone)]
pub enum Msg {
    /// Goes to where they are.
    Go(String),
}

impl Here {
    pub fn typing(&self) -> bool {
        self.typed.is_some()
    }
    pub fn key(&mut self) {
        self.typed = Some(Instant::now());
    }
    pub fn tick(&mut self, now: Instant) {
        self.typed = self.typed.filter(|t| now.saturating_duration_since(*t) < TYPES);
        self.others.iter_mut().for_each(|o| o.still = now.saturating_duration_since(o.since) >= STILL);
    }
    pub fn others_type(&self) -> bool {
        self.others.iter().any(Other::types)
    }
    /// A new connection hasn't heard anything.
    pub fn untold(&mut self) {
        self.told = None;
    }
}

/// Where `c` is in one's own version of the page: block and byte.
pub fn find(c: &Caret, blocks: &[Block]) -> Option<(usize, usize)> {
    let own = &blocks.get(c.block)?.text;
    let byte = |t: &str, chars: usize| t.char_indices().nth(chars).map_or(t.len(), |x| x.0);
    let at = byte(own, c.at);
    if own[..at].ends_with(&c.near) {
        return Some((c.block, at));
    }
    // The nearest place after these words.
    let after = |t: &str, words: &str| {
        let at = byte(t, c.at);
        t.match_indices(words).map(|(i, w)| i + w.len()).min_by_key(|e| e.abs_diff(at))
    };
    let mut near: Vec<usize> = (c.block.saturating_sub(FAR)..blocks.len().min(c.block + FAR)).collect();
    near.sort_by_key(|i| i.abs_diff(c.block));
    let full = near.iter().find_map(|i| Some((*i, after(&blocks[*i].text, &c.near)?)));
    // What they just typed may not be here yet, so the words before that count too.
    let ends = c.near.char_indices().map(|x| x.0).rev().take_while(|e| *e >= 4);
    full.or_else(|| ends.filter_map(|e| after(own, &c.near[..e])).next().map(|at| (c.block, at))).or(Some((c.block, at)))
}

impl App {
    /// Where I am. `None`: at no shared board, or in no window.
    fn my_spot(&self) -> Option<Spot> {
        if !self.shows_cloud() || self.tray.hidden {
            return None;
        }
        let board = self.current.clone()?;
        let page = || self.docs.open.as_ref().filter(|_| self.tab == BoardTab::Docs).and_then(|e| Some((e, e.id.clone()?)));
        let on = match &self.modal {
            Modal::CardEditor(s) if self.card(&s.card.id).is_some() => On::Card { id: s.card.id.clone() },
            _ => page().map_or(On::Board, |(e, id)| On::Page { id, caret: self.my_caret(e) }),
        };
        Some(Spot { board, on })
    }

    fn my_caret(&self, e: &Editor) -> Option<Caret> {
        let block = e.focus?;
        let text = &e.page.blocks.get(block)?.text;
        let before = &text[..offset_of(text, e.contents.get(block)?.cursor().position)];
        let near = before.char_indices().rev().take(NEAR).last().map_or("", |(i, _)| &before[i..]);
        Some(Caret { block, at: before.chars().count(), near: near.into(), typing: self.here.typing() })
    }

    /// Tells the others if I'm somewhere else now.
    pub(super) fn say_where(&mut self) {
        let Some(line) = self.cloud.as_ref().and_then(|c| c.line.as_ref()) else { return };
        let spot = self.my_spot();
        if spot != self.here.told {
            line.here(spot.clone());
            self.here.told = spot;
        }
    }

    pub(super) fn they_are(&mut self, all: Vec<(String, Spot)>) {
        let me = self.account.as_ref().map(|a| a.me.as_str());
        let old = std::mem::take(&mut self.here.others);
        let other = |(person, spot)| {
            let (since, still) = old.iter().find(|o| o.person == person && o.spot == spot).map_or((Instant::now(), false), |o| (o.since, o.still));
            Other { person, spot, page: None, since, still }
        };
        self.here.others = all.into_iter().filter(|p| Some(p.0.as_str()) != me).map(other).collect();
        self.name_places();
        if self.others().next().is_none() && self.menu_open(&MenuId::Here) {
            self.menu = None;
        }
    }

    /// Pages can get other names.
    pub(super) fn name_places(&mut self) {
        for o in &mut self.here.others {
            o.page = match &o.spot.on {
                On::Page { id, .. } => self.store.page_called(&o.spot.board, id).ok().flatten(),
                _ => None,
            };
        }
    }

    /// Everyone else who's at one of the shown boards.
    pub fn others(&self) -> impl Iterator<Item = (Who, &Other)> {
        self.here.others.iter().filter(|_| self.shows_cloud()).map(|o| (self.who(Author::User, Some(&o.person)), o))
    }

    /// Who has this card open.
    pub fn at_card(&self, id: &str) -> Option<Who> {
        self.others().find(|(_, o)| Some(&o.spot.board) == self.current.as_ref() && matches!(&o.spot.on, On::Card { id: c } if c == id)).map(|o| o.0)
    }

    pub fn at_page(&self, title: &str) -> Vec<Who> {
        self.others().filter(|(_, o)| Some(&o.spot.board) == self.current.as_ref() && o.page.as_deref() == Some(title)).map(|o| o.0).collect()
    }

    fn doing(&self, o: &Other) -> String {
        if Some(&o.spot.board) != self.current.as_ref() {
            let name = self.boards.iter().find(|b| b.0 == o.spot.board).map(|b| format!("“{}”", b.1));
            return format!("Looking at {}", name.unwrap_or_else(|| "another board".into()));
        }
        match (&o.spot.on, &o.page) {
            (On::Page { .. }, Some(page)) if o.types() => format!("Typing in {page}"),
            (On::Page { .. }, Some(page)) => format!("Reading {page}"),
            (On::Card { id }, _) if let Some(c) = self.card(id) => format!("Has “{}” open", c.title),
            _ => "Looking at the board".into(),
        }
    }

    pub(super) fn here_groups(&self) -> Vec<Group> {
        let strip = |(w, o): (Who, &Other)| Strip::new(w.words(), Badge::letter(w.letter.clone(), w.color), Some(Message::Here(Msg::Go(o.person.clone())))).note(self.doing(o));
        vec![Group { title: "", strips: self.others().map(strip).collect() }]
    }

    pub(super) fn here_msg(&mut self, Msg::Go(person): Msg) -> Task<Message> {
        self.menu = None;
        let Some((spot, page)) = self.here.others.iter().find(|o| o.person == person).map(|o| (o.spot.clone(), o.page.clone())) else { return Task::none() };
        if !self.finish_typing() {
            return Task::none();
        }
        let there = self.show_board(&spot.board);
        if self.current.as_ref() != Some(&spot.board) {
            return there;
        }
        let then = match (spot.on, page) {
            (On::Card { id }, _) if self.card(&id).is_some() => {
                self.tab = BoardTab::Board;
                self.open_card(id);
                Task::none()
            }
            (On::Page { .. }, Some(page)) => self.docs_msg(super::docs::Msg::Open(page)),
            _ => self.update(Message::Tab(BoardTab::Board)),
        };
        Task::batch([there, then])
    }

    /// The faces at the top, with what each of them does.
    pub(super) fn here_faces(&self) -> Option<(Element<'_, Message>, f32)> {
        let mut all: Vec<Who> = self.others().map(|o| o.0).collect();
        let names = all.iter().map(Who::words).collect::<Vec<_>>().join(", ");
        let more = all.len().checked_sub(FACES).filter(|n| *n > 1);
        if let Some(n) = more {
            all.truncate(FACES);
            all.push(Who { name: String::new(), letter: format!("+{}", n), color: tok().badge, me: false, ai: false });
        }
        let last = all.len().checked_sub(1)?;
        let across = ts(28.0);
        let open = self.menu_open(&MenuId::Here);
        let row = live(container(faces(&all, across)).padding([ts(5.0), ts(4.0)]), |p, l| {
            p.fill(p.bounds, ts(19.0), crate::theme::alpha(tok().text, 0.08 * l.hover.max(l.on)));
        });
        let row = hint(row.on(open).on_press(Message::Menu(MenuMsg::Toggle(MenuId::Here))), names, Position::Bottom);
        Some((container(self.with_menu(MenuId::Here, At::BelowEnd, row)).id("faces").into(), across * (1.0 + 0.75 * last as f32) + ts(8.0)))
    }

    /// Whose new words these are; one's own don't shine.
    pub(super) fn sign_washes(&mut self) {
        let Some(open) = self.docs.open.as_mut().filter(|e| e.washes.iter().any(|w| w.who.is_none())) else { return };
        let me = self.account.as_ref().map(|a| &a.me);
        let wrote = |op: &kanban_core::ops::Op| matches!(op, kanban_core::ops::Op::WriteDoc { title, .. } if *title == open.title);
        let who = self.log.iter().rev().find(|e| wrote(&e.op)).and_then(|e| e.who.clone()).filter(|w| Some(w) != me);
        open.washes.retain_mut(|w| {
            w.who = w.who.take().or_else(|| who.clone());
            w.who.is_some()
        });
    }

    /// What's drawn over the open page, by block.
    pub fn marks(&self, e: &Editor) -> HashMap<usize, Vec<Mark>> {
        let mut all: HashMap<usize, Vec<Mark>> = HashMap::new();
        for w in e.washes.iter().filter(|w| w.since.elapsed() < SHINE) {
            if let Some(i) = e.block_of(w.key) {
                let color = self.who(Author::User, w.who.as_deref()).color;
                all.entry(i).or_default().push(Mark::Wash { range: w.range.clone(), color, since: w.since });
            }
        }
        for (who, o) in self.others().filter(|(_, o)| Some(&o.spot.board) == self.current.as_ref()) {
            if let On::Page { id, caret: Some(c) } = &o.spot.on
                && e.id.as_ref() == Some(id)
                && let Some((i, at)) = find(c, &e.page.blocks)
            {
                all.entry(i).or_default().push(Mark::Caret { at, name: who.name, color: who.color, typing: o.types() });
            }
        }
        all
    }
}

#[cfg(test)]
#[path = "here_tests.rs"]
mod tests;
