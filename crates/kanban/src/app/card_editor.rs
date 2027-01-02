//! The card window: a sheet made for reading, where each piece is changed on its own and saved at once.
use super::details::{self, Detail, diff, pencil};
use super::docs::editor::Goal;
use super::docs::spans::{byte_range, offset_of, position_of};
use super::{App, Message, Modal};
use crate::code;
use crate::theme::{self, MEDIUM, MONO, SOFT, alpha, mix, resolve, tok, ts};
use crate::widgets::away::away;
use crate::widgets::controls::{dot, heading, hint, round_in, small, tick_row, well};
use crate::widgets::live::{glyph, live};
use crate::widgets::scroll::scroll;
use iced::widget::text_editor::{self, Action, Binding, Content, Cursor, Edit, Motion};
use iced::widget::{Space, button, column, container, row, scrollable, text, tooltip::Position};
use iced::{Alignment, Element, Fill, Padding, Point, Task};
use kanban_core::markdown::{self, Kind};
use kanban_core::model::{Author, Board, Card, ChecklistItem, Comment, Entry, PALETTE};
use kanban_core::ops::{Op, docs::sanitize_title};
use std::collections::HashSet;
use std::time::{Duration, Instant};

pub const WIDTH: f32 = 490.0;
/// The box being typed in.
pub const TYPE_ID: &str = "card-typing";

pub struct State {
    /// The card as last seen on the board.
    pub card: Card,
    /// It was archived or deleted while something here was still being typed.
    pub gone: bool,
    pub typing: Option<Typing>,
    /// Long snippets in comments that were opened: (comment id, which part).
    pub open_code: HashSet<(String, usize)>,
    /// Newest first: (text, when).
    pub history: Vec<(String, String)>,
    pub show_history: bool,
    /// The piece the keyboard is on.
    pub lit: Option<Stop>,
}

/// Where Tab stops in the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stop {
    Piece(Piece),
    Detail(Detail),
}

/// The pieces that are typed in place.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Piece {
    Title,
    Description,
    Item(usize),
    NewItem,
    Comment,
}

impl Piece {
    fn many_lines(self) -> bool {
        matches!(self, Piece::Description | Piece::Comment)
    }
}

pub struct Typing {
    pub piece: Piece,
    /// What was saved when the typing began.
    was: String,
    pub text: Content,
    /// Earlier texts, for Ctrl+Z.
    past: Vec<String>,
    last: Option<Instant>,
    /// The piece was changed elsewhere meanwhile: to this, or (`None`) it is gone.
    pub theirs: Option<Option<String>>,
    /// Tells this typing from the one before it.
    nth: u64,
}

#[derive(Debug, Clone)]
pub enum Msg {
    /// A link in the card's text was clicked.
    Go(Goal),
    Start(Piece),
    /// Tab, and Shift+Tab (`true`) for back.
    Step(bool),
    /// Enter on the piece the keyboard is on.
    OpenLit,
    Type(Action),
    /// Enter: saves, posts, or adds a line inside an open code fence.
    Enter,
    /// A click outside the box of typing number n.
    Leave(u64),
    KeepMine,
    ShowTheirs,
    /// Ctrl+Z while typing.
    TypeBack,
    /// Place and text of the item, since items have no ids and Claude may have moved it.
    Tick(usize, String),
    RemoveItem(usize, String),
    Fence,
    Post,
    CopyCode(String),
    ShowCode(String, usize),
    History,
    Archive,
    Delete,
    /// Closes the window of a card that is gone, with what was typed.
    Discard,
    /// Takes back the archiving or deleting.
    BringBack,
}

impl State {
    pub fn new(card: Card, history: Vec<(String, String)>) -> State {
        State { card, gone: false, typing: None, open_code: HashSet::new(), history, show_history: false, lit: None }
    }

    /// What would be lost if the window closed now, with a name for its file.
    pub(super) fn unsaved(&self) -> Option<(String, String)> {
        let t = self.typing.as_ref().filter(|_| self.unfinished())?;
        Some((sanitize_title(&self.card.title), t.now()))
    }

    /// Something typed would be lost if the window closed now.
    fn unfinished(&self) -> bool {
        self.typing.as_ref().is_some_and(|t| t.now() != t.was)
    }
}

impl Typing {
    fn new(piece: Piece, was: String, start: &str, nth: u64) -> Typing {
        let mut text = Content::with_text(start);
        text.perform(if piece.many_lines() { Action::Move(Motion::DocumentEnd) } else { Action::SelectAll });
        Typing { piece, was, text, past: Vec::new(), last: None, theirs: None, nth }
    }

    /// The text as it would be saved.
    pub fn now(&self) -> String {
        let t = self.text.text().replace("\r\n", "\n");
        if self.piece.many_lines() { t.trim_end().into() } else { t.trim().into() }
    }

    /// The text, the caret in it, and the selected bytes.
    fn at(&self) -> (String, usize, Option<std::ops::Range<usize>>) {
        let text = self.text.text().replace("\r\n", "\n");
        let cursor = self.text.cursor();
        let (at, sel) = (offset_of(&text, cursor.position), byte_range(&text, cursor));
        (text, at, sel)
    }

    fn act(&mut self, a: Action) {
        if !a.is_edit() {
            return self.text.perform(a);
        }
        let now = Instant::now();
        let inside_a_word = matches!(&a, Action::Edit(Edit::Insert(c)) if !c.is_whitespace());
        // Ctrl+Z goes back a word or a pause at a time, not a letter.
        if !inside_a_word || self.past.is_empty() || self.last.is_none_or(|l| now - l > Duration::from_secs(1)) {
            self.past.push(self.text.text());
        }
        self.last = Some(now);
        match a {
            Action::Edit(Edit::Paste(s)) if self.piece == Piece::Comment => self.paste_comment(&s),
            Action::Edit(Edit::Paste(s)) if !self.piece.many_lines() => {
                let one_line = code::newlines(&s).lines().map(str::trim).collect::<Vec<_>>().join(" ");
                self.text.perform(Action::Edit(Edit::Paste(one_line.into())));
            }
            Action::Edit(Edit::Paste(s)) => self.text.perform(Action::Edit(Edit::Paste(code::newlines(&s).into()))),
            a => self.text.perform(a),
        }
    }

    fn back(&mut self) {
        if let Some(t) = self.past.pop() {
            self.text = Content::with_text(&t);
            self.text.perform(Action::Move(Motion::DocumentEnd));
            self.last = None;
        }
    }

    /// Several lines pasted into a comment become a snippet.
    fn paste_comment(&mut self, s: &str) {
        let pasted = code::newlines(s);
        let lines = pasted.trim_end_matches('\n').to_string();
        if !lines.contains('\n') {
            return self.text.perform(Action::Edit(Edit::Paste(pasted.into())));
        }
        let (text, at, sel) = self.at();
        let sel = sel.unwrap_or(at..at);
        if !markdown::fence_open(&text[..sel.start]) {
            return self.put_code(&lines);
        }
        let (text, end) = markdown::paste_into_fence(&text, sel, &lines);
        self.text = Content::with_text(&text);
        self.text.move_to(Cursor { position: position_of(&text, end), selection: None });
    }

    fn fence(&mut self) {
        let (text, at, sel) = self.at();
        let sel = sel.unwrap_or(at..at);
        if !markdown::fence_open(&text[..sel.start]) {
            self.past.push(text.clone());
            self.put_code(&text[sel]);
        }
    }

    /// Replaces the selection with `code` in a fence on lines of its own. Without code, the caret
    /// goes inside; otherwise on the line after.
    fn put_code(&mut self, code: &str) {
        let (text, at, sel) = self.at();
        let sel = sel.unwrap_or(at..at);
        let lead = if sel.start == 0 || text[..sel.start].ends_with('\n') { "" } else { "\n" };
        let trail = if text[sel.end..].starts_with('\n') { "" } else { "\n" };
        let code = code.trim_matches('\n');
        let fenced = if code.is_empty() {
            "```\n\n```".to_string()
        } else {
            markdown::render(&Kind::Code { lang: code::detect(code).tag().into(), file: None }, code, &[])
        };
        self.text.perform(Action::Edit(Edit::Paste(format!("{lead}{fenced}{trail}").into())));
        if code.is_empty() {
            let (text, ..) = self.at();
            let inside = sel.start + lead.len() + "```\n".len();
            self.text.move_to(Cursor { position: position_of(&text, inside), selection: None });
        }
    }
}

/// Where the item that read `text` at place `i` is now: there, or the nearest one that reads the same.
fn find_item(list: &[ChecklistItem], i: usize, text: &str) -> Option<usize> {
    list.iter().enumerate().filter(|(_, c)| c.text == text).map(|(n, _)| n).min_by_key(|n| n.abs_diff(i))
}

/// What is saved for `piece` now; `None` when that item is gone. An item that moved is followed.
fn saved(card: &Card, piece: &mut Piece, was: &str, items_before: usize) -> Option<String> {
    match piece {
        Piece::Title => Some(card.title.clone()),
        Piece::Description => Some(card.description.trim_end().replace("\r\n", "\n")),
        Piece::NewItem | Piece::Comment => Some(was.into()),
        Piece::Item(i) => match find_item(&card.checklist, *i, was) {
            Some(n) => {
                *i = n;
                Some(was.into())
            }
            // Nothing was added or removed, so it was reworded.
            None if card.checklist.len() == items_before => card.checklist.get(*i).map(|c| c.text.clone()),
            None => None,
        },
    }
}

impl App {
    /// The card window, also while a color panel is open over it.
    pub(super) fn sheet(&mut self) -> Option<&mut State> {
        match &mut self.modal {
            Modal::CardEditor(s) => Some(s),
            Modal::Picker { back: Some(b), .. } => match &mut **b {
                Modal::CardEditor(s) => Some(s),
                _ => None,
            },
            _ => None,
        }
    }

    /// The card as it is on disk right now, maybe changed by Claude a moment ago.
    pub(super) fn newest_card(&mut self, id: &str) -> Option<Card> {
        let found = self.current.as_ref().and_then(|b| self.store.load_board(b).ok()).and_then(|ctx| {
            let (c, i) = ctx.board.find_card(id)?;
            Some(ctx.board.columns[c].cards[i].clone())
        });
        if found.is_none() {
            self.error("That card isn't on the board any more");
            self.reload();
        }
        found
    }

    /// Brings the open card window up to date after the board was read again.
    pub(super) fn sync_sheet(&mut self) {
        let Some(id) = self.sheet().map(|s| s.card.id.clone()) else { return };
        let (card, history) = (self.card(&id).cloned(), self.card_history(&id));
        let Some(s) = self.sheet() else { return };
        s.history = history;
        let Some(card) = card else {
            s.gone = true;
            if !s.unfinished() {
                self.shut();
                self.menu = None;
            }
            return;
        };
        s.gone = false;
        if let Some(t) = &mut s.typing {
            let typed = t.now();
            match saved(&card, &mut t.piece, &t.was, s.card.checklist.len()) {
                Some(now) if now == t.was => t.theirs = None,
                Some(now) if now == typed => (t.was, t.theirs) = (now, None),
                // Nothing was typed yet, so the new text simply takes its place.
                Some(now) if typed == t.was => *t = Typing::new(t.piece, now.clone(), &now, t.nth),
                None if typed == t.was => s.typing = None,
                now => t.theirs = Some(now),
            }
        }
        s.card = card;
    }

    /// Saves what is being typed, if it may be. `false`: it stays open.
    pub(super) fn finish_typing(&mut self) -> bool {
        let Some(s) = self.sheet() else { return true };
        if s.gone {
            return !s.unfinished();
        }
        let Some(mut t) = s.typing.take() else { return true };
        let (id, typed, items) = (s.card.id.clone(), t.now(), s.card.checklist.len());
        // A comment waits as a draft, and an emptied title or new item changes nothing.
        let nothing = t.piece == Piece::Comment || (typed == t.was && t.theirs.is_none()) || (typed.is_empty() && matches!(t.piece, Piece::Title | Piece::NewItem));
        if nothing {
            return true;
        }
        let ok = t.theirs.is_none() && self.save_typed(&id, &mut t, &typed, items);
        if !ok
            && let Some(s) = self.sheet()
        {
            s.typing = Some(t);
        }
        ok
    }

    fn save_typed(&mut self, id: &str, t: &mut Typing, typed: &str, items: usize) -> bool {
        let Some(card) = self.newest_card(id) else { return false };
        let now = saved(&card, &mut t.piece, &t.was, items);
        if now.as_ref() != Some(&t.was) {
            t.theirs = Some(now);
            return false;
        }
        let mut to = card.clone();
        match t.piece {
            Piece::Title => to.title = typed.into(),
            Piece::Description => to.description = typed.into(),
            Piece::Item(i) if typed.is_empty() => {
                to.checklist.remove(i);
            }
            Piece::Item(i) => to.checklist[i].text = typed.into(),
            Piece::NewItem => to.checklist.push(ChecklistItem::new(typed.into(), false)),
            Piece::Comment => {}
        }
        diff(&card, &to).is_none_or(|op| self.run_op(op).is_some())
    }

    /// Changes one checklist item on the newest saved list, so other changes to it are kept.
    // shortcut: a change Claude makes between this read and the write (a millisecond) is lost, give items ids if it ever happens.
    fn change_item(&mut self, id: &str, i: usize, text: &str, f: impl Fn(&mut Vec<ChecklistItem>, usize)) {
        let Some(card) = self.newest_card(id) else { return };
        let Some(n) = find_item(&card.checklist, i, text) else {
            self.reload();
            return self.error("That item was changed meanwhile");
        };
        let mut to = card.clone();
        f(&mut to.checklist, n);
        if let Some(op) = diff(&card, &to) {
            self.run_op(op);
        }
    }

    fn start_typing(&mut self, piece: Piece) -> Task<Message> {
        if !self.finish_typing() {
            return Task::none();
        }
        self.menu = None;
        self.typings += 1;
        let nth = self.typings;
        let Modal::CardEditor(s) = &mut self.modal else { return Task::none() };
        let was = match piece {
            Piece::Title => s.card.title.clone(),
            Piece::Description => s.card.description.trim_end().replace("\r\n", "\n"),
            Piece::Item(i) => match s.card.checklist.get(i) {
                Some(c) => c.text.clone(),
                None => return Task::none(),
            },
            Piece::NewItem | Piece::Comment => String::new(),
        };
        let start = if piece == Piece::Comment { self.drafts.get(&s.card.id).cloned().unwrap_or_default() } else { was.clone() };
        s.typing = Some(Typing::new(piece, was, &start, nth));
        iced::widget::operation::focus(TYPE_ID)
    }

    pub(super) fn card_msg(&mut self, msg: Msg) -> Task<Message> {
        let Modal::CardEditor(s) = &mut self.modal else { return Task::none() };
        let id = s.card.id.clone();
        match msg {
            Msg::Start(p) => {
                s.lit = s.lit.filter(|l| *l == Stop::Piece(p));
                return self.start_typing(p);
            }
            Msg::Step(back) => {
                let from = s.typing.as_ref().map(|t| Stop::Piece(t.piece)).or(s.lit);
                if !self.finish_typing() {
                    return Task::none();
                }
                let shared = self.shows_cloud();
                let Modal::CardEditor(s) = &mut self.modal else { return Task::none() };
                let all = stops(&s.card, shared);
                let n = all.len();
                let at = match from.and_then(|f| all.iter().position(|a| *a == f)) {
                    Some(i) => (i + if back { n - 1 } else { 1 }) % n,
                    None => if back { n - 1 } else { 0 },
                };
                s.lit = Some(all[at]);
                return reveal_lit();
            }
            Msg::OpenLit => match s.lit {
                Some(Stop::Piece(p)) => return self.start_typing(p),
                Some(Stop::Detail(d)) => return self.update(Message::Menu(super::menus::Msg::Toggle(super::menus::MenuId::Detail(d)))),
                None => {}
            },
            Msg::Type(a) => {
                if let Some(t) = &mut s.typing {
                    t.act(a);
                }
            }
            Msg::TypeBack => {
                if let Some(t) = &mut s.typing {
                    t.back();
                }
            }
            Msg::Fence => {
                if let Some(t) = &mut s.typing {
                    t.fence();
                }
                self.keep_draft();
                return iced::widget::operation::focus(TYPE_ID);
            }
            Msg::Enter => {
                let Some(t) = &mut s.typing else { return Task::none() };
                let (text, caret, _) = t.at();
                match t.piece {
                    Piece::Comment if markdown::fence_open(&text[..caret]) => t.act(Action::Edit(Edit::Enter)),
                    Piece::Comment => return self.card_msg(Msg::Post),
                    Piece::NewItem => {
                        let more = !t.now().is_empty();
                        if self.finish_typing() && more {
                            return self.start_typing(Piece::NewItem);
                        }
                    }
                    _ => {
                        self.finish_typing();
                    }
                }
            }
            Msg::Leave(n) => {
                if s.typing.as_ref().is_some_and(|t| t.nth == n) {
                    self.finish_typing();
                }
            }
            Msg::KeepMine => {
                let Some(t) = &mut s.typing else { return Task::none() };
                match t.theirs.take() {
                    Some(Some(now)) => t.was = now,
                    // The item is gone, so mine comes back as a new one.
                    Some(None) => (t.piece, t.was) = (Piece::NewItem, String::new()),
                    None => {}
                }
                self.finish_typing();
            }
            Msg::ShowTheirs => s.typing = None,
            Msg::Tick(i, text) => self.change_item(&id, i, &text, |l, i| l[i].done = !l[i].done),
            Msg::RemoveItem(i, text) => self.change_item(&id, i, &text, |l, i| {
                l.remove(i);
            }),
            Msg::Post => {
                let text = s.typing.as_ref().filter(|t| t.piece == Piece::Comment).map_or(String::new(), |t| t.now().trim().to_string());
                if text.is_empty() {
                    return Task::none();
                }
                let comment = Comment { id: kanban_core::ids::new_id(), author: Author::User, text, at: jiff::Timestamp::now(), who: None };
                // A failed post keeps the text.
                if self.run_op(Op::AddComment { card_id: id.clone(), comment }).is_some() {
                    self.drafts.remove(&id);
                    if let Some(s) = self.sheet() {
                        s.typing = None;
                    }
                }
            }
            Msg::Go(Goal::Page(p)) => return self.update(Message::Detail(details::Pick::Open(p))),
            Msg::Go(goal) => return self.update(Message::Docs(super::docs::Msg::Go(goal))),
            Msg::CopyCode(t) => return iced::clipboard::write(t),
            Msg::ShowCode(id, n) => {
                if !s.open_code.remove(&(id.clone(), n)) {
                    s.open_code.insert((id, n));
                }
            }
            Msg::History => s.show_history = !s.show_history,
            Msg::Archive | Msg::Delete => {
                // The window closes when the card has left the board.
                if self.finish_typing() {
                    self.run_op(if matches!(msg, Msg::Archive) { Op::ArchiveCard { card_id: id } } else { Op::RemoveCard { card_id: id } });
                }
            }
            Msg::Discard => self.shut(),
            Msg::BringBack => {
                if let (Some(entry), Some(board)) = (self.gone_by(&id), self.current.clone()) {
                    self.undo_entry(board, entry);
                }
            }
        }
        self.keep_draft();
        Task::none()
    }

    /// An unposted comment waits on its card until the app closes.
    fn keep_draft(&mut self) {
        if let Modal::CardEditor(s) = &self.modal
            && let Some(t) = s.typing.as_ref().filter(|t| t.piece == Piece::Comment)
        {
            let text = t.now();
            if text.is_empty() {
                self.drafts.remove(&s.card.id);
            } else {
                self.drafts.insert(s.card.id.clone(), text);
            }
        }
    }

    /// The change that took the card off the board, if it can be taken back.
    fn gone_by(&self, id: &str) -> Option<String> {
        let e = self.log.iter().rev().find(|e| e.card_id.as_deref() == Some(id))?;
        self.log_undoable.contains(&e.id).then(|| e.id.clone())
    }

    /// Esc: typing ends first, without saving. `false`: there was none.
    pub(super) fn stop_typing(&mut self) -> bool {
        let Modal::CardEditor(s) = &mut self.modal else { return false };
        let typing = s.typing.take().is_some();
        if typing && s.gone {
            self.shut();
        }
        typing
    }
}

/// The details as they lie in the window: what is set comes first.
fn details_in_order(card: &Card, shared: bool) -> impl Iterator<Item = Detail> {
    let (set, empty): (Vec<_>, Vec<_>) = details::all(shared).iter().copied().partition(|d| details::is_set(card, *d));
    set.into_iter().chain(empty)
}

fn stops(card: &Card, shared: bool) -> Vec<Stop> {
    let items = (0..card.checklist.len()).map(Piece::Item);
    std::iter::once(Stop::Piece(Piece::Title))
        .chain(details_in_order(card, shared).map(Stop::Detail))
        .chain([Piece::Description].into_iter().chain(items).chain([Piece::NewItem, Piece::Comment]).map(Stop::Piece))
        .collect()
}

const SCROLL_ID: &str = "card-scroll";
const LIT_ID: &str = "card-lit";

/// Scrolls the window so that the piece the keyboard is on can be seen.
fn reveal_lit() -> Task<Message> {
    reveal(SCROLL_ID, LIT_ID, false)
}

/// Scrolls `area` so that `piece` in it can be seen; `top`: so that it's at the top.
pub fn reveal(area: &'static str, piece: &'static str, top: bool) -> Task<Message> {
    use iced::advanced::widget::{Id, Operation, operate, operation};
    struct Find {
        area: &'static str,
        piece: &'static str,
        top: bool,
        seen: Option<(iced::Rectangle, iced::Vector)>,
        lit: Option<iced::Rectangle>,
    }
    impl Operation<f32> for Find {
        fn traverse(&mut self, next: &mut dyn FnMut(&mut dyn Operation<f32>)) {
            next(self);
        }
        fn scrollable(&mut self, id: Option<&Id>, bounds: iced::Rectangle, _: iced::Rectangle, by: iced::Vector, _: &mut dyn operation::Scrollable) {
            if id == Some(&Id::new(self.area)) {
                self.seen = Some((bounds, by));
            }
        }
        fn container(&mut self, id: Option<&Id>, bounds: iced::Rectangle) {
            if id == Some(&Id::new(self.piece)) {
                self.lit = Some(bounds);
            }
        }
        fn finish(&self) -> operation::Outcome<f32> {
            let (Some((seen, by)), Some(lit)) = (self.seen, self.lit) else { return operation::Outcome::None };
            let (top, bottom) = (lit.y - by.y - 12.0 - seen.y, lit.y + lit.height - by.y + 12.0 - seen.y - seen.height);
            match if top < 0.0 || self.top { top } else { bottom.max(0.0) } {
                0.0 => operation::Outcome::None,
                y => operation::Outcome::Some(y),
            }
        }
    }
    operate(Find { area, piece, top, seen: None, lit: None }).then(move |y| iced::widget::operation::scroll_by(area, iced::widget::operation::AbsoluteOffset { x: 0.0, y }))
}

/// Around every piece Tab stops at.
fn stop<'a>(content: impl Into<Element<'a, Message>>, lit: bool) -> iced::widget::Container<'a, Message> {
    let c = container(content);
    if lit { c.id(LIT_ID) } else { c }
}

/// A comment, split into what's drawn as text and what's drawn as a snippet.
#[derive(Debug, PartialEq)]
pub enum Part {
    Prose(String),
    Code { lang: String, file: Option<String>, text: String },
}

pub fn parts(comment: &str) -> Vec<Part> {
    let mut out = Vec::new();
    let mut prose = String::new();
    let flush = |prose: &mut String, out: &mut Vec<Part>| {
        let t = prose.trim_start_matches('\n').trim_end();
        if !t.is_empty() {
            out.push(Part::Prose(t.into()));
        }
        prose.clear();
    };
    for b in markdown::parse(&comment.replace("\r\n", "\n")).blocks {
        match b.kind {
            Kind::Code { lang, file } => {
                flush(&mut prose, &mut out);
                out.push(Part::Code { lang, file, text: b.text });
            }
            _ => {
                prose += b.source.as_deref().unwrap_or(&b.text);
                prose += &b.gap;
            }
        }
    }
    flush(&mut prose, &mut out);
    out
}

/// Prose cut at its `` `code` `` pieces: (text, is code).
fn inline_code(s: &str) -> Vec<(&str, bool)> {
    let mut out = Vec::new();
    let (mut done, mut from) = (0, 0);
    while let Some(a) = s[from..].find('`').map(|n| n + from) {
        let rest = &s[a + 1..];
        match rest.find(['`', '\n']).filter(|n| *n > 0 && rest[*n..].starts_with('`')) {
            Some(n) => {
                if a > done {
                    out.push((&s[done..a], false));
                }
                out.push((&rest[..n], true));
                done = a + n + 2;
                from = done;
            }
            None => from = a + 1 + rest.starts_with('`') as usize,
        }
    }
    if done < s.len() {
        out.push((&s[done..], false));
    }
    out
}

/// Where a card's words lead to: pages in `[[ ]]`, web addresses, and commits and branches of the project.
fn leads(app: &App, s: &str) -> Vec<(std::ops::Range<usize>, Goal)> {
    let mut out: Vec<(std::ops::Range<usize>, Goal)> = Vec::new();
    let mut from = 0;
    while let Some(a) = s[from..].find("[[").map(|n| n + from) {
        let Some(b) = s[a..].find("]]").map(|n| n + a) else { break };
        let title = s[a + 2..b].trim();
        if !title.is_empty() && !title.contains(['\n', '[']) {
            out.push((a..b + 2, Goal::Page(title.into())));
        }
        from = b + 2;
    }
    for w in s.split(|c: char| c.is_whitespace() || "`\"'<>|".contains(c)) {
        let w = w.trim_matches(|c: char| ",;:!?()[]{}*…".contains(c)).trim_end_matches('.');
        let at = w.as_ptr() as usize - s.as_ptr() as usize;
        let at = at..at + w.len();
        if w.is_empty() || out.iter().any(|(r, _)| r.start < at.end && at.start < r.end) {
            continue;
        }
        let goal = if kanban_core::model::is_web(w) {
            Goal::Web(w.into())
        } else if app.project().is_none() {
            continue;
        } else if crate::git::is_hash(w) && w.contains(|c: char| c.is_ascii_alphabetic()) {
            Goal::Commit(w.into())
        } else if let Some(b) = app.branch_named(w).filter(|_| w.contains(['/', '-', '_'])) {
            // A branch called `main` is also just a word.
            Goal::Branch(b)
        } else {
            continue;
        };
        out.push((at, goal));
    }
    out.sort_by_key(|(r, _)| r.start);
    out
}

/// Text of a card, with `code` and its links.
fn card_words<'a>(app: &'a App, s: &str, size: f32, color: Option<iced::Color>, struck: bool) -> Element<'a, Message> {
    let body = iced::Font::with_name("Segoe UI");
    let mut out = Vec::new();
    for (t, code) in inline_code(s) {
        if code {
            let to = crate::linked::names(t).then(|| Goal::Code(t.into())).filter(|_| app.project().is_some());
            out.push((t.to_string(), MONO, Some(resolve(if to.is_some() { "blue" } else { "orange" })), to));
            continue;
        }
        let mut done = 0;
        for (at, goal) in leads(app, t) {
            out.push((t[done..at.start].to_string(), body, color, None));
            let words = if matches!(goal, Goal::Page(_)) { t[at.clone()].trim_matches(['[', ']']) } else { &t[at.clone()] };
            out.push((words.to_string(), body, Some(resolve("blue")), Some(goal)));
            done = at.end;
        }
        out.push((t[done..].to_string(), body, color, None));
    }
    out.retain(|p| !p.0.is_empty());
    super::docs::written::linked(app, out, size, body, struck, |g| card_msg(Msg::Go(g)))
}

fn comment_view<'a>(app: &'a App, s: &State, id: &str, comment: &str) -> Element<'a, Message> {
    let mut col = column![].spacing(6);
    for (n, p) in parts(comment).into_iter().enumerate() {
        col = col.push(match p {
            Part::Prose(t) => {
                card_words(app, &t, 13.0, None, false)
            }
            Part::Code { lang, file, text: code } => {
                let lang = code::lang_for(&lang, &code);
                let lines = code::line_count(&code);
                let folded = lines > code::FOLD && !s.open_code.contains(&(id.to_string(), n));
                let body = code::read_only(&code, lang, if folded { code::FOLD } else { lines });
                let more = (lines > code::FOLD).then(|| code::fold_button(folded, lines, card_msg(Msg::ShowCode(id.into(), n))));
                let name = text(lang.to_string()).size(ts(11.0)).color(tok().muted).into();
                container(column![code::header(name, file, lines, card_msg(Msg::CopyCode(code))), body, more].spacing(6)).padding([6, 10]).style(theme::code_box).into()
            }
        });
    }
    col.into()
}

fn typed_style(_: &iced::Theme, _: text_editor::Status) -> text_editor::Style {
    let t = tok();
    text_editor::Style { background: iced::Color::TRANSPARENT.into(), border: Default::default(), placeholder: t.muted, value: t.text, selection: theme::alpha(t.accent, 0.4) }
}

/// A new entry for the "+ New…" fields, colored by the next palette color.
pub fn new_entry(list: &[Entry], name: &str) -> Entry {
    Entry { id: kanban_core::ids::new_id(), name: name.to_string(), color: PALETTE[list.len() % PALETTE.len()].to_string(), icon: None }
}

/// Short relative time, e.g. "5m ago".
pub fn ago(at: jiff::Timestamp) -> String {
    let s = (jiff::Timestamp::now().as_second() - at.as_second()).max(0);
    match s {
        0..60 => "just now".into(),
        60..3600 => format!("{}m ago", s / 60),
        3600..86400 => format!("{}h ago", s / 3600),
        _ => format!("{}d ago", s / 86400),
    }
}

fn card_msg(m: Msg) -> Message {
    Message::Card(m)
}

/// Enter finishes; Shift+Enter adds a line where there can be several.
fn type_key(k: text_editor::KeyPress, many: bool) -> Option<Binding<Message>> {
    use iced::keyboard::{Key, key::Named};
    if !matches!(k.status, text_editor::Status::Focused { .. }) {
        return None;
    }
    if k.key == Key::Named(Named::Enter) {
        return match (k.modifiers.shift(), many) {
            (true, true) => Some(Binding::Enter),
            (true, false) => None,
            _ => Some(Binding::Custom(card_msg(Msg::Enter))),
        };
    }
    Binding::from_key_press(k)
}

/// The box for the piece being typed, with what to do when it was changed elsewhere meanwhile.
fn typing_box<'a>(app: &App, t: &'a Typing, empty: &'a str, size: f32) -> Element<'a, Message> {
    let many = t.piece.many_lines();
    let input = iced::widget::text_editor(&t.text)
        .id(TYPE_ID)
        .placeholder(empty)
        .on_action(|a| card_msg(Msg::Type(a)))
        .key_binding(move |k| type_key(k, many))
        .size(ts(size))
        .padding([8, 12])
        .max_height(ts(260.0))
        .style(typed_style);
    let conflict = t.theirs.as_ref().map(|theirs| {
        let (who, show) = if app.shows_cloud() { ("Someone", "Show theirs") } else { ("The AI", "Show the AI's version") };
        let words = format!("{who} {} this meanwhile.", if theirs.is_some() { "changed" } else { "removed" });
        let words = text(words).size(ts(12.0)).color(resolve("yellow"));
        row![words, small(show, Some(card_msg(Msg::ShowTheirs))), quiet_button("Keep mine", card_msg(Msg::KeepMine))].spacing(8).align_y(Alignment::Center).wrap()
    });
    let tools = (t.piece == Piece::Comment).then(|| {
        row![
            hint(button(text("</>").font(MONO).size(ts(12.0))).style(theme::button_ghost).padding([6, 8]).on_press(card_msg(Msg::Fence)), "Code", Position::Top),
            text("Shift+Enter for a new line").size(ts(11.0)).color(SOFT).width(Fill),
            small("Post", (!t.now().trim().is_empty()).then(|| card_msg(Msg::Post))),
        ]
        .spacing(8)
        .align_y(Alignment::Center)
    });
    away(column![well(input, t.theirs.is_some()), conflict, tools].spacing(6).width(Fill), card_msg(Msg::Leave(t.nth)))
}

fn quiet_button<'a>(word: &'a str, m: Message) -> Element<'a, Message> {
    button(text(word).size(ts(12.0))).padding([6, 10]).style(theme::button_ghost).on_press(m).into()
}

/// Shows where the keyboard is.
pub(super) fn rim(p: &mut crate::widgets::live::Paint<'_>, radius: f32, lit: bool) {
    if lit {
        p.quad(p.bounds, iced::Border { color: tok().accent, width: 2.0, radius: radius.into() }, Default::default(), iced::Color::TRANSPARENT.into());
    }
}

/// Something to read that turns into its text box when clicked.
fn piece<'a>(content: impl Into<Element<'a, Message>>, p: Piece, lit: bool) -> Element<'a, Message> {
    let pen = glyph("pencil");
    let l = live(container(content).padding([ts(8.0), ts(11.0)]).width(Fill), move |p, l| {
        p.fill(p.bounds, ts(15.0), alpha(tok().text, 0.075 * l.hover));
        pencil(p, &pen, l.hover);
        rim(p, ts(15.0), lit);
    })
    .on_press(card_msg(Msg::Start(p)));
    stop(l, lit).into()
}

/// A faint line that starts something new.
fn quiet<'a>(words: &'a str, p: Piece, lit: bool) -> Element<'a, Message> {
    let (across, plus) = (ts(20.0), glyph("plus"));
    let body = row![Space::new().width(across).height(ts(28.0)), text(words).size(ts(13.0))].spacing(ts(10.0)).align_y(Alignment::Center);
    let l = live(container(body).padding([0.0, ts(8.0)]), move |p, l| {
        let t = tok();
        let at = Point::new(p.bounds.x + ts(8.0) + across / 2.0, p.bounds.center_y());
        let edge = iced::Rectangle::new(Point::new(at.x - across / 2.0, at.y - across / 2.0), iced::Size::new(across, across));
        let border = iced::Border { color: mix(t.muted, t.accent, l.hover), width: 1.5, radius: ts(7.0).into() };
        p.quad(edge, border, Default::default(), alpha(t.accent, l.hover).into());
        p.icon(&plus, at, across * 0.6, mix(SOFT, theme::on(t.accent), l.hover), 0.0);
        rim(p, ts(10.0), lit);
    })
    .ink(|l| mix(SOFT, tok().text, l.hover))
    .on_press(card_msg(Msg::Start(p)));
    stop(l, lit).into()
}

pub fn view<'a>(app: &'a App, s: &'a State, b: &'a Board) -> Element<'a, Message> {
    let card = &s.card;
    let typing = |p: Piece| s.typing.as_ref().filter(move |t| t.piece == p);
    let inset = [0.0, ts(11.0)];
    let lit = |p: Piece| s.lit == Some(Stop::Piece(p));

    let title: Element<'a, Message> = match typing(Piece::Title) {
        Some(t) => typing_box(app, t, "Card title", 20.0),
        None => piece(text(&card.title).size(ts(21.0)).font(MEDIUM).line_height(1.3), Piece::Title, lit(Piece::Title)),
    };
    let top = row![container(title).width(Fill), round_in("x", ("Close", "Esc"), tok().text, 32.0, Some(if s.gone { card_msg(Msg::Discard) } else { Message::CloseModal }))].spacing(6);

    // What is set comes first.
    let facts = row(details_in_order(card, app.shows_cloud()).map(|d| {
        let lit = s.lit == Some(Stop::Detail(d));
        stop(app.detail(b, card, d, lit), lit).into()
    }))
    .spacing(3);
    let own_type = || card.card_type.as_ref().and_then(|t| b.settings.types.iter().find(|e| e.id == *t)).map(|e| e.color.as_str());
    let wash = card.color.as_deref().or_else(own_type).map_or(tok().accent, resolve);
    let facts = container(facts.wrap().vertical_spacing(3)).padding(ts(7.0)).width(Fill).style(theme::fill(mix(tok().bg, wash, 0.17), 18.0));

    let gone = s.gone.then(|| {
        let words = text("This card was archived or deleted. What you typed is still here.").size(ts(13.0)).width(Fill);
        let back = app.gone_by(&card.id).map(|_| small("Bring it back", Some(card_msg(Msg::BringBack))));
        container(row![words, back].spacing(10).align_y(Alignment::Center)).padding([10, 14]).style(theme::fill(mix(tok().dialog, resolve("yellow"), 0.18), 14.0))
    });

    let description: Element<'a, Message> = match typing(Piece::Description) {
        Some(t) => typing_box(app, t, "Notes, links, steps…", 14.0),
        None if card.description.trim().is_empty() => quiet("Add a description", Piece::Description, lit(Piece::Description)),
        None => piece(card_words(app, card.description.trim_end(), 14.0, None, false), Piece::Description, lit(Piece::Description)),
    };

    let (done, all) = (card.checklist.iter().filter(|c| c.done).count(), card.checklist.len());
    let ring = (all > 0).then(|| {
        let ring = super::board_view::ring(done as f32 / all as f32, tok().accent, ts(32.0));
        let words = column![heading("Checklist"), text(format!("{done} of {all} done")).size(ts(13.0)).font(MEDIUM)];
        container(row![ring, words].spacing(10).align_y(Alignment::Center)).padding(Padding::from(inset).bottom(5.0))
    });
    let mut checks = column![ring].spacing(3);
    for (i, item) in card.checklist.iter().enumerate() {
        let line: Element<'a, Message> = match typing(Piece::Item(i)) {
            Some(t) => typing_box(app, t, "Empty removes it", 13.0),
            None => {
                let words = card_words(app, &item.text, 13.0, item.done.then_some(SOFT), item.done);
                let lit = lit(Piece::Item(i));
                let words = live(container(words).padding([ts(5.0), ts(7.0)]), move |p, l| {
                    p.fill(p.bounds, ts(8.0), alpha(tok().text, 0.07 * l.hover));
                    rim(p, ts(8.0), lit);
                })
                .on_press(card_msg(Msg::Start(Piece::Item(i))));
                row![stop(words, lit).width(Fill), round_in("x", "Remove", tok().muted, 24.0, Some(card_msg(Msg::RemoveItem(i, item.text.clone()))))].align_y(Alignment::Center).into()
            }
        };
        checks = checks.push(tick_row(&item.text, item.done, line, card_msg(Msg::Tick(i, item.text.clone()))));
    }
    checks = checks.push(match typing(Piece::NewItem) {
        Some(t) => typing_box(app, t, "New item, then Enter", 13.0),
        None => quiet(if all > 0 { "Add an item" } else { "Add a checklist" }, Piece::NewItem, lit(Piece::NewItem)),
    });

    let mut comments = column![(!card.comments.is_empty()).then(|| container(heading("Comments")).padding(inset))].spacing(8);
    for c in &card.comments {
        let who = app.who(c.author, c.who.as_deref());
        let words = column![text(format!("{}, {}", who.words(), ago(c.at))).size(ts(11.0)).color(SOFT), comment_view(app, s, &c.id, &c.text)].spacing(2);
        let bubble = container(words).padding([ts(7.0), ts(12.0)]).style(|_| container::Style {
            background: Some(mix(tok().dialog, tok().strip, 0.6).into()),
            border: iced::border::rounded(iced::border::radius(15).top_left(5)),
            ..Default::default()
        });
        comments = comments.push(container(row![super::people::face(&who, ts(30.0)), bubble].spacing(10)).padding(inset));
    }
    comments = comments.push(match typing(Piece::Comment) {
        Some(t) => typing_box(app, t, "Write a comment, then Enter", 13.0),
        None => quiet(if app.drafts.contains_key(&card.id) { "Finish your comment" } else { "Write a comment" }, Piece::Comment, lit(Piece::Comment)),
    });

    let last = s.history.first().map_or_else(|| format!("Created {}", ago(card.created)), |(t, when)| format!("{t}, {when}"));
    let last = live(container(text(last).size(ts(12.0))).padding([ts(6.0), ts(11.0)]), |p, l| p.fill(p.bounds, ts(10.0), alpha(tok().text, 0.07 * l.hover)))
        .ink(|l| mix(SOFT, tok().text, l.hover))
        .on_press(card_msg(Msg::History));
    let older = (s.show_history && s.history.len() > 1).then(|| {
        let line = |(t, when): &'a (String, String)| row![text(t).size(ts(12.0)).color(SOFT).width(Fill), text(when).size(ts(11.0)).color(tok().muted)].spacing(8).into();
        container(column(s.history.iter().skip(1).map(line)).spacing(4)).padding(inset)
    });
    let bottom = row![
        container(hint(last, if s.show_history { "Hide the history" } else { "Show the card's history" }, Position::Top)).width(Fill),
        hint(dot("archive", SOFT, 26.0, (!s.gone).then(|| card_msg(Msg::Archive))), "Archive", Position::Top),
        hint(dot("trash-2", resolve("red"), 26.0, (!s.gone).then(|| card_msg(Msg::Delete))), "Delete", Position::Top),
    ]
    .spacing(6)
    .align_y(Alignment::Center);

    let body = column![top, gone, facts, description, checks, comments, column![bottom, older].spacing(6)].spacing(ts(10.0)).padding(Padding::from([16.0, 14.0]).bottom(12.0));
    scroll(scrollable(body).id(SCROLL_ID).auto_scroll(true))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::details::Pick;
    use crate::app::keys::Action as Key;
    use crate::app::tests::{add_card, board, test_app};
    use crate::app::watch::DiskEvent;
    use iced::keyboard;

    fn sheet(app: &App) -> &State {
        match &app.modal {
            Modal::CardEditor(s) => s,
            _ => panic!("the card's window isn't open"),
        }
    }
    fn send(app: &mut App, m: Msg) {
        let _ = app.update(Message::Card(m));
    }
    fn insert(app: &mut App, s: &str) {
        for c in s.chars() {
            send(app, Msg::Type(Action::Edit(Edit::Insert(c))));
        }
    }
    fn paste(app: &mut App, s: &str) {
        send(app, Msg::Type(Action::Edit(Edit::Paste(s.to_string().into()))));
    }
    /// A board with one card, whose window is open.
    fn opened() -> (tempfile::TempDir, App, String) {
        let (d, mut app) = test_app();
        app.anims.enabled = false;
        let id = add_card(&mut app, 0, "a");
        app.open_card(id.clone());
        (d, app, id)
    }
    fn change(app: &mut App, piece: Piece, text: &str) {
        send(app, Msg::Start(piece));
        insert(app, text);
        send(app, Msg::Enter);
    }
    fn typed(app: &App) -> String {
        sheet(app).typing.as_ref().map_or(String::new(), Typing::now)
    }
    /// Claude changes the card, and the app hears of it.
    fn claude(app: &mut App, f: impl Fn(&mut Card)) {
        let board = app.current.clone().unwrap();
        let store = kanban_core::store::Store::open(app.store.data_dir().to_path_buf(), Author::Claude).unwrap();
        let card = app.newest_card(&sheet(app).card.id.clone()).unwrap();
        let mut to = card.clone();
        f(&mut to);
        store.execute(&board, diff(&card, &to).unwrap()).unwrap();
        let _ = app.update(Message::Disk(vec![DiskEvent::Board(board)]));
    }
    fn items(app: &App, id: &str) -> Vec<(String, bool)> {
        app.card(id).unwrap().checklist.iter().map(|c| (c.text.clone(), c.done)).collect()
    }

    #[test]
    fn each_piece_saves_at_once_and_goes_back_one_by_one() {
        let (_d, mut app, id) = opened();
        change(&mut app, Piece::Title, "Renamed");
        assert_eq!(app.card(&id).unwrap().title, "Renamed", "typing replaces the selected title");
        change(&mut app, Piece::Description, "Notes");
        let p = board(&app).settings.priorities[0].id.clone();
        let _ = app.update(Message::Detail(Pick::Priority(Some(p.clone()))));
        assert_eq!(app.card(&id).unwrap().priority, Some(p));
        assert_eq!(app.toasts.items.iter().filter(|t| t.card.as_ref() == Some(&id)).count(), 1, "one message for all three");

        let ctrl_z = |app: &mut App| {
            let _ = app.update(Message::RawKey(keyboard::Key::Character("z".into()), keyboard::Modifiers::CTRL));
        };
        ctrl_z(&mut app);
        assert_eq!(app.card(&id).unwrap().priority, None);
        ctrl_z(&mut app);
        assert_eq!(app.card(&id).unwrap().description, "");
        ctrl_z(&mut app);
        assert_eq!(app.card(&id).unwrap().title, "a");
        ctrl_z(&mut app);
        assert!(app.card(&id).is_some(), "stops at this card's first change");
    }

    #[test]
    fn tab_goes_from_piece_to_piece_and_enter_opens_one() {
        use iced::keyboard::{Key, Modifiers, key::Named};
        let (_d, mut app, id) = opened();
        let press = |app: &mut App, k: Named, m: Modifiers| drop(app.update(Message::RawKey(Key::Named(k), m)));
        let tab = |app: &mut App| press(app, Named::Tab, Modifiers::empty());
        press(&mut app, Named::Enter, Modifiers::empty());
        assert!(sheet(&app).typing.is_none(), "nothing is chosen yet");
        tab(&mut app);
        press(&mut app, Named::Enter, Modifiers::empty());
        insert(&mut app, "b");
        tab(&mut app);
        assert_eq!(app.card(&id).unwrap().title, "b", "going on saves");
        assert_eq!(sheet(&app).lit, Some(Stop::Detail(Detail::Type)));
        let _ = app.view();
        press(&mut app, Named::Enter, Modifiers::empty());
        assert!(app.menu_open(&crate::app::menus::MenuId::Detail(Detail::Type)));
        app.menu = None;
        for _ in 0..2 {
            press(&mut app, Named::Tab, Modifiers::SHIFT);
        }
        assert_eq!(sheet(&app).lit, Some(Stop::Piece(Piece::Comment)), "around the end");
    }

    #[test]
    fn ctrl_z_while_typing_only_undoes_typing() {
        let (_d, mut app, id) = opened();
        change(&mut app, Piece::Title, "b");
        send(&mut app, Msg::Start(Piece::Title));
        send(&mut app, Msg::Type(Action::Move(Motion::End)));
        insert(&mut app, " one two");
        let _ = app.update(Message::RawKey(keyboard::Key::Character("z".into()), keyboard::Modifiers::CTRL));
        assert_eq!(typed(&app), "b one", "a word at a time");
        assert_eq!(app.card(&id).unwrap().title, "b");
    }

    #[test]
    fn escape_cancels_typing_then_closes_and_leaving_saves() {
        let (_d, mut app, id) = opened();
        send(&mut app, Msg::Start(Piece::Title));
        insert(&mut app, "no");
        let _ = app.update(Message::Key(Key::Escape));
        assert!(sheet(&app).typing.is_none());
        assert_eq!(app.card(&id).unwrap().title, "a");

        send(&mut app, Msg::Start(Piece::Title));
        insert(&mut app, "yes");
        let n = sheet(&app).typing.as_ref().unwrap().nth;
        send(&mut app, Msg::Leave(n - 1));
        assert!(sheet(&app).typing.is_some(), "a click that ended the typing before this one");
        send(&mut app, Msg::Leave(n));
        assert_eq!(app.card(&id).unwrap().title, "yes");
        send(&mut app, Msg::Start(Piece::Title));
        insert(&mut app, "closed");
        let _ = app.update(Message::CloseModal);
        assert!(matches!(app.modal, Modal::None));
        assert_eq!(app.card(&id).unwrap().title, "closed");
        app.open_card(id.clone());
        send(&mut app, Msg::Start(Piece::Title));
        send(&mut app, Msg::Type(Action::Edit(Edit::Delete)));
        send(&mut app, Msg::Enter);
        assert_eq!(app.card(&id).unwrap().title, "closed", "a card keeps a title");
    }

    #[test]
    fn items_are_added_one_after_another_and_an_emptied_one_goes() {
        let (_d, mut app, id) = opened();
        send(&mut app, Msg::Start(Piece::NewItem));
        insert(&mut app, "x");
        send(&mut app, Msg::Enter);
        insert(&mut app, "y");
        send(&mut app, Msg::Enter);
        send(&mut app, Msg::Enter);
        assert!(sheet(&app).typing.is_none(), "Enter on an empty line ends it");
        assert_eq!(items(&app, &id), [("x".into(), false), ("y".into(), false)]);
        send(&mut app, Msg::Start(Piece::Item(0)));
        send(&mut app, Msg::Type(Action::Edit(Edit::Delete)));
        send(&mut app, Msg::Enter);
        assert_eq!(items(&app, &id), [("y".into(), false)]);
    }

    #[test]
    fn a_tick_keeps_what_claude_did_to_the_list() {
        let (_d, mut app, id) = opened();
        change(&mut app, Piece::NewItem, "x");
        change(&mut app, Piece::NewItem, "y");
        let _ = app.update(Message::Key(Key::Escape));
        // Claude adds an item above before the app has heard of it.
        let board = app.current.clone().unwrap();
        let store = kanban_core::store::Store::open(app.store.data_dir().to_path_buf(), Author::Claude).unwrap();
        let card = app.card(&id).unwrap().clone();
        let mut to = card.clone();
        to.checklist.insert(0, ChecklistItem::new("new".into(), true));
        store.execute(&board, diff(&card, &to).unwrap()).unwrap();
        send(&mut app, Msg::Tick(0, "x".into()));
        assert_eq!(items(&app, &id), [("new".into(), true), ("x".into(), true), ("y".into(), false)]);
    }

    #[test]
    fn claude_changing_the_typed_piece_asks_first() {
        let (_d, mut app, id) = opened();
        send(&mut app, Msg::Start(Piece::Title));
        claude(&mut app, |c| c.title = "untouched".into());
        assert_eq!(typed(&app), "untouched", "nothing typed yet, so the new title takes its place");
        insert(&mut app, "mine");
        claude(&mut app, |c| c.description = "other piece".into());
        assert_eq!((typed(&app).as_str(), sheet(&app).card.description.as_str()), ("mine", "other piece"));
        assert!(sheet(&app).typing.as_ref().unwrap().theirs.is_none());
        claude(&mut app, |c| c.title = "theirs".into());
        let n = sheet(&app).typing.as_ref().unwrap().nth;
        send(&mut app, Msg::Leave(n));
        let _ = app.update(Message::CloseModal);
        send(&mut app, Msg::Enter);
        assert_eq!((typed(&app).as_str(), app.card(&id).unwrap().title.as_str()), ("mine", "theirs"), "nothing is overwritten before choosing");
        let _ = app.view();
        send(&mut app, Msg::KeepMine);
        assert_eq!(app.card(&id).unwrap().title, "mine");
        send(&mut app, Msg::Start(Piece::Title));
        insert(&mut app, "again");
        claude(&mut app, |c| c.title = "theirs 2".into());
        send(&mut app, Msg::ShowTheirs);
        assert!(sheet(&app).typing.is_none());
        assert_eq!(app.card(&id).unwrap().title, "theirs 2");
    }

    #[test]
    fn an_item_claude_removed_while_it_is_typed_in() {
        let (_d, mut app, id) = opened();
        change(&mut app, Piece::NewItem, "x");
        change(&mut app, Piece::NewItem, "y");
        send(&mut app, Msg::Start(Piece::Item(1)));
        insert(&mut app, "mine");
        claude(&mut app, |c| {
            c.checklist.remove(0);
        });
        assert_eq!(sheet(&app).typing.as_ref().unwrap().piece, Piece::Item(0), "it moved up");
        claude(&mut app, |c| c.checklist.clear());
        assert_eq!(sheet(&app).typing.as_ref().unwrap().theirs, Some(None));
        send(&mut app, Msg::KeepMine);
        assert_eq!(items(&app, &id), [("mine".into(), false)]);
    }

    #[test]
    fn claude_archiving_the_card_closes_it_unless_something_is_typed() {
        let archive = |app: &mut App, id: &str| {
            let board = app.current.clone().unwrap();
            let store = kanban_core::store::Store::open(app.store.data_dir().to_path_buf(), Author::Claude).unwrap();
            store.execute(&board, Op::ArchiveCard { card_id: id.into() }).unwrap();
            let _ = app.update(Message::Disk(vec![DiskEvent::Board(board)]));
        };
        let (_d, mut app, id) = opened();
        archive(&mut app, &id);
        assert!(matches!(app.modal, Modal::None));
        assert!(app.toasts.items.last().unwrap().undo.is_some());

        let (_d, mut app, id) = opened();
        send(&mut app, Msg::Start(Piece::Title));
        insert(&mut app, "mine");
        archive(&mut app, &id);
        send(&mut app, Msg::Enter);
        let _ = app.update(Message::CloseModal);
        assert!(sheet(&app).gone && typed(&app) == "mine");
        let _ = app.view();
        send(&mut app, Msg::BringBack);
        assert!(!sheet(&app).gone);
        send(&mut app, Msg::Enter);
        assert_eq!(app.card(&id).unwrap().title, "mine");
    }

    #[test]
    fn details_are_picked_from_circles() {
        use crate::app::details::Detail;
        use crate::app::menus::{MenuId, Msg as Menu};
        use crate::widgets::popup::Press;
        let (_d, mut app, id) = opened();
        let menu = |app: &mut App, m: Menu| {
            let _ = app.update(Message::Menu(m));
        };
        menu(&mut app, Menu::Toggle(MenuId::Detail(Detail::Type)));
        let _ = app.update(Message::Detail(Pick::New));
        menu(&mut app, Menu::Query("Spike".into()));
        let _ = app.view();
        menu(&mut app, Menu::Key(Press::Enter));
        let t = board(&app).settings.types.iter().find(|e| e.name == "Spike").unwrap().id.clone();
        assert_eq!(app.card(&id).unwrap().card_type, Some(t.clone()));
        assert!(app.menu.is_none());
        menu(&mut app, Menu::Toggle(MenuId::Detail(Detail::Type)));
        let _ = app.update(Message::Detail(Pick::New));
        menu(&mut app, Menu::Query("spike".into()));
        let n = board(&app).settings.types.len();
        menu(&mut app, Menu::Key(Press::Enter));
        assert_eq!(board(&app).settings.types.len(), n, "an existing name is picked");

        menu(&mut app, Menu::Toggle(MenuId::Detail(Detail::Due)));
        menu(&mut app, Menu::Query("2027-13-40".into()));
        menu(&mut app, Menu::Key(Press::Enter));
        assert!(app.menu.as_ref().is_some_and(|o| o.bad));
        menu(&mut app, Menu::Query("2027-01-31".into()));
        menu(&mut app, Menu::Key(Press::Enter));
        assert_eq!(app.card(&id).unwrap().due, Some(jiff::civil::date(2027, 1, 31)));

        for name in ["one", "two"] {
            app.run_op(Op::AddEntry { kind: kanban_core::model::EntryKind::Tag, entry: new_entry(&[], name), index: 0, restore_on: Vec::new() }).unwrap();
        }
        menu(&mut app, Menu::Toggle(MenuId::Detail(Detail::Tags)));
        let tags: Vec<String> = board(&app).settings.tags.iter().map(|t| t.id.clone()).collect();
        for t in &tags[..2] {
            menu(&mut app, Menu::Pick(Box::new(Message::Detail(Pick::Tag(t.clone())))));
        }
        assert_eq!(app.card(&id).unwrap().tags, tags[..2]);
        assert!(app.menu.is_some(), "tags stay open for several");
        let _ = app.update(Message::Key(Key::Escape));
        assert!(app.menu.is_none() && matches!(app.modal, Modal::CardEditor(_)), "one layer at a time");
    }

    #[test]
    fn links_go_on_and_off_and_addresses_can_be_typed() {
        let (_d, mut app, id) = opened();
        app.run_op(Op::WriteDoc { title: "Guide".into(), text: Some("x".into()) }).unwrap();
        assert!(app.detail_strips(Detail::Links).iter().any(|s| s.label == "Guide"));
        use crate::app::menus::{MenuId, Msg as Menu};
        use crate::widgets::popup::Press;
        let _ = app.update(Message::Menu(Menu::Toggle(MenuId::Detail(Detail::Links))));
        for typed in ["guide", "docs.rs/iced"] {
            let _ = app.update(Message::Menu(Menu::Query(typed.into())));
            let _ = app.update(Message::Menu(Menu::Key(Press::Enter)));
            assert!(app.menu.as_ref().is_some_and(|o| o.query.is_empty()), "open for the next one");
        }
        assert_eq!(app.card(&id).unwrap().links, ["Guide", "https://docs.rs/iced"]);
        let _ = app.view();
        let web = app.detail_strips(Detail::Links).into_iter().find(|s| s.label == "docs.rs/iced").unwrap();
        assert!(web.on);
        let _ = app.update(web.press.unwrap());
        assert_eq!(app.card(&id).unwrap().links, ["Guide"]);
    }

    #[test]
    fn a_click_elsewhere_in_the_window_ends_the_typing() {
        let (_d, mut app, id) = opened();
        send(&mut app, Msg::Start(Piece::Title));
        insert(&mut app, "b");
        let mut ui = iced_test::Simulator::with_size(iced::Settings::default(), app.size, app.view());
        ui.click("Write a comment").unwrap();
        let all: Vec<_> = ui.into_messages().collect();
        for m in all {
            let _ = app.update(m);
        }
        assert_eq!(app.card(&id).unwrap().title, "b");
        assert_eq!(sheet(&app).typing.as_ref().map(|t| t.piece), Some(Piece::Comment), "and the click still counts");
    }

    #[test]
    fn linked_doc_icon_opens_page() {
        let (_d, mut app) = test_app();
        app.run_op(Op::WriteDoc { title: "Guide".into(), text: Some("x".into()) }).unwrap();
        assert_eq!(app.tab, crate::app::BoardTab::Board);
        let _ = app.update(Message::Docs(crate::app::docs::Msg::Open("Guide".into())));
        assert_eq!(app.tab, crate::app::BoardTab::Docs);
        assert_eq!(app.docs.open.as_ref().map(|e| e.title.as_str()), Some("Guide"));
    }

    #[test]
    fn the_linked_page_opens_from_the_card_window() {
        let (_d, mut app, _) = opened();
        app.run_op(Op::WriteDoc { title: "Guide".into(), text: Some("x".into()) }).unwrap();
        let _ = app.update(Message::Detail(Pick::Link("Guide".into())));
        let press = {
            let mut ui = iced_test::Simulator::with_size(iced::Settings { default_font: iced::Font::with_name("Segoe UI"), ..Default::default() }, app.size, app.view());
            let at = ui.find("Linked page").unwrap().bounds().center();
            ui.point_at(at);
            let _ = ui.simulate(iced_test::simulator::click());
            ui.into_messages().collect::<Vec<_>>()
        };
        for m in press {
            let _ = app.update(m);
        }
        assert!(matches!(app.modal, Modal::None) && app.tab == crate::app::BoardTab::Docs);
        assert_eq!(app.docs.open.as_ref().map(|e| e.title.as_str()), Some("Guide"));
    }

    #[test]
    fn a_missing_linked_page_can_still_be_changed() {
        let (_d, mut app, _) = opened();
        let _ = app.update(Message::Detail(Pick::Link("Gone".into())));
        assert!(app.detail_strips(Detail::Links).iter().any(|s| s.label == "Gone" && s.on));
        let _ = app.view();
    }

    #[test]
    fn archive_from_the_window_closes_it_with_undo() {
        let (_d, mut app, _) = opened();
        send(&mut app, Msg::Archive);
        assert!(board(&app).columns[0].cards.is_empty());
        assert!(matches!(app.modal, Modal::None));
        let _ = app.update(Message::Key(Key::Undo));
        assert_eq!(board(&app).columns[0].cards.len(), 1);
    }

    #[test]
    fn enter_and_click_open_the_window() {
        let (_d, mut app) = test_app();
        let id = add_card(&mut app, 0, "a");
        app.selected = Some(id.clone());
        let _ = app.update(Message::Key(Key::Edit));
        assert_eq!(sheet(&app).card.id, id);
        let _ = app.update(Message::CloseModal);
        let item = crate::app::drag::Item::Card { id: id.clone(), from_col: 0, from_idx: 0 };
        let _ = app.update(Message::Drag(crate::app::drag::Event::Press(item)));
        let _ = app.update(Message::Drag(crate::app::drag::Event::Release));
        assert_eq!(sheet(&app).card.id, id);
        let _ = app.view();
    }

    #[test]
    fn comments_split_into_prose_and_code() {
        let c = "Try *this*:\n```powershell\nGet-Date\n```\nthen `run` it";
        assert_eq!(parts(c), vec![Part::Prose("Try *this*:".into()), Part::Code { lang: "powershell".into(), file: None, text: "Get-Date".into() }, Part::Prose("then `run` it".into())]);
        assert_eq!(parts("a\n\n- b\n| c |"), vec![Part::Prose("a\n\n- b\n| c |".into())], "prose is shown exactly as written");
        assert_eq!(parts("```\nnever closed"), vec![Part::Prose("```\nnever closed".into())]);
    }

    #[test]
    fn enter_posts_except_inside_an_open_fence() {
        let (_d, mut app, id) = opened();
        send(&mut app, Msg::Start(Piece::Comment));
        insert(&mut app, "```");
        send(&mut app, Msg::Enter);
        assert!(app.card(&id).unwrap().comments.is_empty(), "the fence is still open");
        insert(&mut app, "ls");
        send(&mut app, Msg::Enter);
        insert(&mut app, "```");
        send(&mut app, Msg::Enter);
        assert_eq!(app.card(&id).unwrap().comments[0].text, "```\nls\n```");
        assert!(sheet(&app).typing.is_none() && app.drafts.is_empty());
        assert!(app.toasts.items.last().unwrap().undo.is_some());
        assert!(!sheet(&app).history.is_empty());
    }

    #[test]
    fn pasted_code_with_fences_stays_one_snippet() {
        let (_d, mut app, id) = opened();
        send(&mut app, Msg::Start(Piece::Comment));
        insert(&mut app, "see ");
        paste(&mut app, "# Readme\r\n```\r\nls\r\n```\r\n");
        send(&mut app, Msg::Post);
        let posted = parts(&app.card(&id).unwrap().comments[0].text);
        assert_eq!(posted.len(), 2);
        assert_eq!(posted[0], Part::Prose("see".into()));
        assert!(matches!(&posted[1], Part::Code { text, .. } if text == "# Readme\n```\nls\n```"));
    }

    #[test]
    fn code_button_wraps_the_selection() {
        let (_d, mut app, _) = opened();
        send(&mut app, Msg::Start(Piece::Comment));
        insert(&mut app, "git status");
        send(&mut app, Msg::Type(Action::SelectAll));
        send(&mut app, Msg::Fence);
        assert_eq!(parts(&typed(&app)), vec![Part::Code { lang: "git".into(), file: None, text: "git status".into() }]);
    }

    #[test]
    fn code_button_opens_an_empty_fence_to_type_in() {
        let (_d, mut app, id) = opened();
        send(&mut app, Msg::Start(Piece::Comment));
        insert(&mut app, "see");
        send(&mut app, Msg::Fence);
        insert(&mut app, "ls");
        send(&mut app, Msg::Post);
        assert_eq!(app.card(&id).unwrap().comments[0].text, "see\n```\nls\n```");
    }

    #[test]
    fn card_text_links_to_pages_commits_and_branches() {
        let (_d, mut app) = crate::app::tests::test_app();
        let of = |app: &App, s: &str| leads(app, s).into_iter().map(|(r, g)| (s[r].to_string(), g)).collect::<Vec<_>>();
        let s = "See [[Work log]] and https://a.b/c, fixed in 1a2b3c4. Not 1234567 or décor.";
        assert_eq!(of(&app, s), [("[[Work log]]".into(), Goal::Page("Work log".into())), ("https://a.b/c".into(), Goal::Web("https://a.b/c".into()))], "no project, no commits");
        let id = app.current.clone().unwrap();
        app.prefs.projects.insert(id, std::env::temp_dir());
        assert_eq!(of(&app, s)[2], ("1a2b3c4".into(), Goal::Commit("1a2b3c4".into())));
        assert_eq!(of(&app, s).len(), 3);
        assert!(of(&app, "[[ ]] [[a").is_empty());
    }

    #[test]
    fn inline_code_in_prose() {
        let parts = |s| inline_code(s).into_iter().map(|(t, code)| (t.to_string(), code)).collect::<Vec<_>>();
        assert_eq!(parts("run `ls` now"), vec![("run ".to_string(), false), ("ls".into(), true), (" now".into(), false)]);
        assert_eq!(parts("a ` b\n` c"), vec![("a ` b\n` c".to_string(), false)], "never across lines");
        assert_eq!(parts("``"), vec![("``".to_string(), false)]);
    }

    /// Finding: `</>` then paste is the obvious way to add code, also code that contains fences.
    #[test]
    fn pasting_fenced_code_into_an_open_fence_stays_one_snippet() {
        let (_d, mut app, id) = opened();
        send(&mut app, Msg::Start(Piece::Comment));
        insert(&mut app, "see");
        send(&mut app, Msg::Fence);
        paste(&mut app, "# Readme\n```\nls\n```\nend");
        insert(&mut app, "!");
        send(&mut app, Msg::Post);
        let code = Part::Code { lang: String::new(), file: None, text: "# Readme\n```\nls\n```\nend!".into() };
        assert_eq!(parts(&app.card(&id).unwrap().comments[0].text), vec![Part::Prose("see".into()), code]);
    }

    /// Finding: iced breaks lines at characters we don't, so the caret could land inside a letter.
    #[test]
    fn odd_line_breaks_never_crash() {
        for piece in [Piece::Comment, Piece::Description, Piece::Title] {
            for brk in ["\r", "\r\r\n", "\u{2029}", "\u{85}"] {
                let (_d, mut app, _) = opened();
                send(&mut app, Msg::Start(piece));
                paste(&mut app, &format!("10%{brk}20%\nééé"));
                for m in [Motion::DocumentStart, Motion::Down, Motion::End] {
                    send(&mut app, Msg::Type(Action::Move(m)));
                }
                if piece == Piece::Comment {
                    send(&mut app, Msg::Fence);
                }
                assert!(!typed(&app).contains('\r'), "{brk:?}");
                send(&mut app, Msg::Enter);
            }
        }
    }

    /// Finding: a stray click or a failed post must not throw away a written comment.
    #[test]
    fn an_unposted_comment_waits_on_its_card() {
        let (_d, mut app, id) = opened();
        send(&mut app, Msg::Start(Piece::Comment));
        insert(&mut app, "long text");
        let _ = app.update(Message::CloseModal);
        assert!(matches!(app.modal, Modal::None));
        assert!(app.card(&id).unwrap().comments.is_empty(), "closing doesn't post it");
        app.open_card(id.clone());
        send(&mut app, Msg::Start(Piece::Comment));
        assert_eq!(typed(&app), "long text");
        let claude = kanban_core::store::Store::open(app.store.data_dir().to_path_buf(), Author::Claude).unwrap();
        claude.execute(&app.current.clone().unwrap(), Op::ArchiveCard { card_id: id }).unwrap();
        send(&mut app, Msg::Post);
        assert_eq!(typed(&app), "long text");
    }
}
