//! The page editor: one iced text editor per text block, with inline styles drawn by `SpanHl`.
use super::spans::{self, SpanHl, format, line_spans};
use super::toolbar::look;
use crate::app::menus::Target;
use crate::app::{App, Message};
use crate::code::{self, CodeHl, Lang, lang_for};
use crate::media;
use crate::widgets::carets::{Link, Mark, carets};
use crate::theme::{MONO, SEMIBOLD, SOFT, alpha, code_box, mix, tok, ts};
use iced::widget::{Space, column, container, mouse_area, responsive, row, stack, text, text_editor, text_input};
use iced::{Border, Color, Element, Fill, Font, Padding, Theme};
use kanban_core::parts::{self, Cell};
use kanban_core::markdown::{self, Block, CalloutKind, Kind, Page, Span, Style};
use iced::widget::text_editor::{Action, Cursor, Edit, Motion, Position};
use std::collections::HashSet;
use std::ops::Range;
use std::time::Instant;

pub struct Editor {
    pub title: String,
    pub page: Page,
    /// One per block, same order; only text-like blocks are shown with theirs.
    pub contents: Vec<text_editor::Content>,
    /// One per block: long code that was opened, or is being typed in.
    pub expanded: Vec<bool>,
    /// One per block, for as long as it's there: by it the keyboard stays in a block that moves.
    keys: Vec<u64>,
    next_key: u64,
    pub focus: Option<usize>,
    /// When unsaved typing started; autosave runs once it's old enough.
    pub dirty_at: Option<Instant>,
    /// The page as it now is on disk, when that changed under unsaved typing.
    pub conflict: Option<String>,
    /// The page text last read from or written to disk; a different file on disk is an outside change.
    pub saved_text: String,
    /// The page's id for life, on a shared board.
    pub id: Option<String>,
    /// The typing that can't be saved as it is, by its `dirty_at`. `true`: leaving the page drops it.
    pub refused: Option<(Instant, bool)>,
    /// Ctrl+K: (block, selected bytes, url typed so far).
    pub link: Option<(usize, Range<usize>, String)>,
    /// The block whose `/` menu is open.
    pub slash: Option<usize>,
    /// The kept-as-written block whose Markdown is being edited, by its key.
    raw: Option<u64>,
    /// The table cell that's typed in: its block's key, the block's text with it, the cell, and what's typed.
    cell: Option<(u64, String, Cell, String)>,
    /// What others just wrote.
    pub washes: Vec<Wash>,
    /// The board's project folder on this computer.
    pub project: Option<std::path::PathBuf>,
}

pub struct Wash {
    /// The block's.
    pub key: u64,
    pub range: Range<usize>,
    pub since: Instant,
    /// `None` until it's known.
    pub who: Option<String>,
}

pub fn block_id(i: usize) -> String {
    format!("doc-block-{i}")
}

/// Blocks with an editor of their own (not dividers, media or kept-as-written Markdown).
pub fn editable(k: &Kind) -> bool {
    !matches!(k, Kind::Markdown | Kind::Divider | Kind::Embed | Kind::YouTube)
}

fn text_like(k: &Kind) -> bool {
    matches!(k, Kind::Text | Kind::Heading | Kind::Subheading | Kind::Bullet | Kind::Callout { .. })
}

/// A Markdown prefix typed at the start of a text block: the kind it asks for and its length.
pub fn shortcut(text: &str) -> Option<(Kind, usize)> {
    let note = Kind::Callout { kind: CalloutKind::Note, title: String::new() };
    [("## ", Kind::Subheading), ("# ", Kind::Heading), ("- ", Kind::Bullet), ("> ", note), ("```", Kind::Code { lang: String::new(), file: None })]
        .into_iter()
        .find(|(p, _)| text.starts_with(p))
        .map(|(p, k)| (k, p.len()))
}

fn split_spans(spans: &[Span], at: usize) -> (Vec<Span>, Vec<Span>) {
    let mut left = Vec::new();
    let mut right = Vec::new();
    for s in spans {
        if s.range.start < at {
            left.push(Span { range: s.range.start..s.range.end.min(at), style: s.style.clone() });
        }
        if s.range.end > at {
            right.push(Span { range: s.range.start.max(at) - at..s.range.end - at, style: s.style.clone() });
        }
    }
    (left, right)
}

/// The part of `new` that `old` didn't have.
pub fn changed(old: &str, new: &str) -> Range<usize> {
    let from: usize = old.chars().zip(new.chars()).take_while(|(a, b)| a == b).map(|c| c.0.len_utf8()).sum();
    let tail: usize = old[from..].chars().rev().zip(new[from..].chars().rev()).take_while(|(a, b)| a == b).map(|c| c.0.len_utf8()).sum();
    from..new.len() - tail
}

/// What words written as code may name.
pub fn code_goal(words: &str, s: &Style) -> Option<Goal> {
    (matches!(s, Style::Code) && crate::linked::names(words)).then(|| Goal::Code(words.into()))
}

/// The focused block and its text.
pub type Spot = Option<(usize, String)>;

pub const LINK_ID: &str = "doc-link";
pub const CELL_ID: &str = "doc-cell";

/// Whether the cell is one of a table's heads: the line under it is the one of dashes.
fn is_head(md: &str, c: Cell) -> bool {
    parts::parts(md).iter().any(|p| matches!(p, parts::Part::Table { line, .. } if *line == c.line))
}

#[derive(Debug, Clone)]
pub enum Msg {
    Edit(usize, text_editor::Action),
    /// Puts a link with these words where the caret is, in place of the `[[` before it.
    Mention(usize, Style, String),
    CalloutTitle(usize, String),
    /// Ctrl+B / Ctrl+I / Ctrl+E (and the bar) on the block's selection.
    Style(usize, Style),
    LinkAsk(usize),
    LinkInput(String),
    LinkCommit,
    Enter(usize),
    Backspace(usize),
    /// Up (`true`) or Down from the block's first or last line moves into the next editable block.
    Arrow(usize, bool),
    SetKind(usize, Kind),
    /// A click below the page's last block: typing goes on there.
    End,
    SetLang(usize, Lang),
    /// Show all of a long snippet, or fold it again.
    Expand(usize, bool),
    /// Copies a snippet (`docs_msg` writes the clipboard).
    Copy(usize),
    /// Takes a picture, clip or card out of the page (its file stays).
    Remove(usize),
    /// Typing in an empty YouTube card.
    YouTube(usize, String),
    /// Edits a block that's kept as written as Markdown, or draws it again.
    Raw(usize),
    /// Ticks the task on a line of a block that's kept as written, or unticks it.
    Tick(usize, usize),
    /// Types in a cell of a table; `None`: done.
    Cell(usize, Option<Cell>),
    CellInput(String),
    /// Goes on to the next cell.
    CellNext,
    /// Adds an empty row under the cell's, or takes its row away (`false`).
    Row(bool),
    /// Puts Markdown in place of the block, and edits it there.
    Write(usize, &'static str),
}

/// What a link in a page leads to.
#[derive(Debug, Clone, PartialEq)]
pub enum Goal {
    Card(String),
    Page(String),
    Web(String),
    /// A file or folder of this computer: the link as it's written.
    File(String),
    Branch(String),
    Commit(String),
    /// Words written as code that may name a file, branch or commit of the project.
    Code(String),
}

/// What words in this style lead to.
pub fn goal(s: &Style) -> Option<Goal> {
    match s {
        Style::Page(p) => Some(Goal::Page(p.clone())),
        Style::Link(u) => Some(match u.strip_prefix(markdown::CARD) {
            Some(id) => Goal::Card(id.into()),
            None if let Some(b) = crate::linked::branch(u) => Goal::Branch(b.into()),
            None if let Some(c) = crate::linked::commit(u) => Goal::Commit(c.into()),
            None if crate::linked::is_path(u) => Goal::File(u.clone()),
            None => Goal::Web(u.clone()),
        }),
        _ => None,
    }
}

fn emsg(m: Msg) -> Message {
    Message::Docs(super::Msg::Editor(m))
}

impl Editor {
    pub fn load(title: &str, text: &str) -> Editor {
        let mut page = markdown::parse(text);
        if !page.blocks.iter().any(|b| editable(&b.kind)) {
            // Somewhere to type. Nothing of it is written until someone does.
            page.blocks.push(Block { source: Some(String::new()), ..Block::new(Kind::Text, "") });
        }
        let contents = page.blocks.iter().map(|b| text_editor::Content::with_text(&b.text)).collect();
        let (expanded, next_key) = (vec![false; page.blocks.len()], page.blocks.len() as u64);
        Editor {
            title: title.into(), page, contents, expanded, keys: (0..next_key).collect(), next_key, focus: None, dirty_at: None, conflict: None,
            link: None, slash: None, raw: None, cell: None, saved_text: text.into(), id: None, refused: None, washes: Vec::new(), project: None,
        }
    }

    /// Shows `text`, which others changed. Blocks that are the same in it stay as they are, with their caret, selection
    /// and typing. `true`: blocks have other places now.
    pub fn take(&mut self, text: &str) -> bool {
        let old = markdown::pieces(&self.page);
        let ends_line = |s: &str| s.is_empty() || s.ends_with('\n');
        // What's the same at the start and at the end isn't even read.
        let (mut from, mut head) = (0, 0);
        while let Some((b, gap)) = old.get(head)
            && let Some(rest) = text[from..].strip_prefix(b.as_str()).and_then(|r| r.strip_prefix(gap.as_str()))
            && (rest.is_empty() || ends_line(gap))
        {
            (from, head) = (text.len() - rest.len(), head + 1);
        }
        let (mut to, mut tail) = (text.len(), old.len());
        while tail > head
            && let Some(rest) = text[from..to].strip_suffix(old[tail - 1].1.as_str()).and_then(|r| r.strip_suffix(old[tail - 1].0.as_str()))
            && ends_line(rest)
        {
            (to, tail) = (from + rest.len(), tail - 1);
        }

        // Each block now: the old one it was, and whether that's still the same.
        type Now = (Block, Option<(usize, bool)>);
        let kept = |i: usize| (Block { gap: old[i].1.clone(), ..self.page.blocks[i].clone() }, Some((i, true)));
        let (mut at, mut line) = (head, None);
        let mut middle: Vec<Now> = markdown::parse(&text[from..to]).blocks.into_iter().map(|b| {
            match (at..tail).find(|i| Some(&old[*i].0) == b.source.as_ref()) {
                Some(i) => {
                    at = i + 1;
                    (Block { gap: b.gap, ..self.page.blocks[i].clone() }, Some((i, true)))
                }
                None => (b, None),
            }
        }).collect();
        if let Some(f) = self.focus.filter(|f| (head..tail).contains(f) && !middle.iter().any(|m| m.1.is_some_and(|o| o.0 == *f))) {
            if old[f].0.trim().is_empty() {
                // An empty line to type on isn't in any file.
                let above = middle.iter().rposition(|m| m.1.is_some_and(|o| o.0 < f)).map(|i| i + 1);
                let place = above.unwrap_or(if f == head { 0 } else { middle.len() });
                middle.insert(place, kept(f));
                line = Some(head + place);
            } else if let Some(j) = (0..middle.len()).filter(|j| middle[*j].1.is_none() && editable(&middle[*j].0.kind)).min_by_key(|j| j.abs_diff(f - head)) {
                middle[j].1 = Some((f, false));
            }
        }
        let mut now: Vec<Now> = (0..head).map(kept).chain(middle).chain((tail..old.len()).map(kept)).collect();
        // What's typed there must not join its neighbours.
        for i in line.into_iter().flat_map(|l| [l.checked_sub(1), Some(l)]).flatten() {
            if now[i].0.gap.matches('\n').count() < 2 {
                now[i].0.gap.clear();
            }
        }

        let taken: HashSet<usize> = now.iter().filter_map(|n| Some(n.1?.0)).collect();
        let moved = now.len() != old.len() || now.iter().enumerate().any(|(i, n)| n.1.is_some_and(|o| o.0 != i));
        let place = |i: usize, same: bool| now.iter().position(|n| n.1 == Some((i, true)) || !same && n.1 == Some((i, false)));
        let (focus, link, slash) = (
            self.focus.and_then(|f| place(f, false)),
            self.link.take().and_then(|(i, r, u)| Some((place(i, true)?, r, u))),
            self.slash.and_then(|i| place(i, true)),
        );
        let mut contents: Vec<_> = std::mem::take(&mut self.contents).into_iter().map(Some).collect();
        let (expanded, keys) = (std::mem::take(&mut self.expanded), std::mem::take(&mut self.keys));
        let before = std::mem::take(&mut self.page.blocks);
        let since = Instant::now();
        self.washes.retain(|w| w.since.elapsed() < crate::widgets::carets::SHINE);
        self.page.crlf = text.contains("\r\n");
        for (i, (block, was)) in now.into_iter().enumerate() {
            // What's new in it. A block in the place of another one is taken for the same.
            let new = match was {
                Some((_, true)) => None,
                Some((i, _)) => Some(changed(&before[i].text, &block.text)),
                None if before.len() > i && !taken.contains(&i) => Some(changed(&before[i].text, &block.text)),
                None => Some(0..block.text.len()),
            };
            let content = was.and_then(|(i, _)| contents[i].take());
            self.contents.push(match (was, content) {
                (Some((_, true)), Some(c)) => c,
                (_, c) => {
                    let mut new = text_editor::Content::with_text(&block.text);
                    if let Some(c) = c {
                        let mut caret = spans::offset_of(&c.text(), c.cursor().position).min(block.text.len());
                        while !block.text.is_char_boundary(caret) {
                            caret -= 1;
                        }
                        new.move_to(Cursor { position: spans::position_of(&block.text, caret), selection: None });
                    }
                    new
                }
            });
            self.expanded.push(was.is_some_and(|(i, _)| expanded[i]));
            self.keys.push(was.map_or_else(
                || {
                    self.next_key += 1;
                    self.next_key - 1
                },
                |(i, _)| keys[i],
            ));
            if let (Some(range), Some(key)) = (new.filter(|r| !r.is_empty()), self.keys.last()) {
                self.washes.push(Wash { key: *key, range, since, who: None });
            }
            self.page.blocks.push(block);
        }
        (self.focus, self.link, self.slash) = (focus, link, slash);
        if !self.page.blocks.iter().any(|b| editable(&b.kind)) {
            let dirty = self.dirty_at;
            self.insert_block(self.page.blocks.len(), Block::new(Kind::Text, ""));
            self.dirty_at = dirty;
        }
        moved
    }

    pub fn block_of(&self, key: u64) -> Option<usize> {
        self.keys.iter().position(|k| *k == key)
    }

    /// Where the typing is, to tell later whether it went on.
    pub fn spot(&self) -> Spot {
        self.focus.and_then(|f| Some((f, self.page.blocks.get(f)?.text.clone())))
    }

    /// What the link under the caret of block `i` leads to. Beside a link isn't on it.
    pub fn link_here(&self, i: usize) -> Option<Goal> {
        let b = self.page.blocks.get(i).filter(|b| text_like(&b.kind))?;
        let at = spans::offset_of(&b.text, self.contents.get(i)?.cursor().position);
        spans::with_addresses(&b.text, &b.spans).into_iter().filter(|s| s.range.start < at && at < s.range.end).find_map(|s| goal(&s.style).or_else(|| code_goal(&b.text[s.range], &s.style)))
    }

    /// Whether `[[` was just typed in block `i`.
    pub fn asks_mention(&self, i: usize) -> bool {
        let here = self.page.blocks.get(i).filter(|b| text_like(&b.kind)).zip(self.contents.get(i));
        here.is_some_and(|(b, c)| b.text[..spans::offset_of(&b.text, c.cursor().position)].ends_with("[["))
    }

    /// Gives links to cards the card's words of now (`None`: the card is gone, so they stay). The file
    /// keeps its own words until the block is changed, and the block being typed in is left alone.
    pub fn name_cards(&mut self, words: impl Fn(&str) -> Option<String>) {
        for (i, b) in self.page.blocks.iter_mut().enumerate().filter(|(i, b)| self.focus != Some(*i) && !b.spans.is_empty()) {
            let mut changed = false;
            for n in 0..b.spans.len() {
                let Style::Link(url) = &b.spans[n].style else { continue };
                let Some(now) = url.strip_prefix(markdown::CARD).and_then(&words) else { continue };
                let range = b.spans[n].range.clone();
                if b.text[range.clone()] != now && !now.is_empty() {
                    spans::replace(&mut b.text, &mut b.spans, range, &now);
                    changed = true;
                }
            }
            if changed {
                self.contents[i] = text_editor::Content::with_text(&b.text);
            }
        }
    }

    /// Whether block `i` shows its Markdown, to edit it.
    pub fn raw(&self, i: usize) -> bool {
        self.raw.is_some_and(|k| self.keys.get(i) == Some(&k))
    }

    /// Draws the block whose Markdown was edited, unless that's block `but`.
    pub fn close_raw(&mut self, but: Option<usize>) -> bool {
        // What's typed in a cell is on the page already.
        if self.cell.take().is_some() {
            return true;
        }
        if self.raw.is_none() || but.is_some_and(|i| self.raw(i)) {
            return false;
        }
        let Some(i) = self.raw.take().and_then(|k| self.block_of(k)) else { return false };
        if self.page.blocks[i].text.trim().is_empty() {
            self.set_kind(i, Kind::Text);
            self.set_text(i, String::new(), Vec::new(), 0);
        }
        true
    }

    /// The language block `i` shows, if it's a code block (`Some(None)`: one we don't know).
    pub fn language(&self, i: usize) -> Option<Option<Lang>> {
        let b = self.page.blocks.get(i)?;
        let Kind::Code { lang, .. } = &b.kind else { return None };
        Some((lang.is_empty() || Lang::from_tag(lang).is_some()).then(|| lang_for(lang, &b.text)))
    }

    /// Long code showing only its first lines.
    pub fn collapsed(&self, i: usize) -> bool {
        let b = &self.page.blocks[i];
        matches!(b.kind, Kind::Code { .. }) && !self.expanded[i] && code::line_count(&b.text) > code::FOLD
    }

    /// An edit to block `i`: it's saved from its model, and never folds up under the caret.
    fn touch(&mut self, i: usize) {
        self.expanded[i] = true;
        if i > 0 && self.page.blocks[i].source.take().is_some_and(|s| s.is_empty()) {
            // Typing starts in the line that `load` added: it needs an empty line before it.
            self.page.blocks[i].gap = std::mem::take(&mut self.page.blocks[i - 1].gap);
        }
        self.page.blocks[i].source = None;
        self.dirty_at = Some(Instant::now());
    }

    fn set_text(&mut self, i: usize, text: String, spans: Vec<Span>, caret: usize) {
        let mut content = text_editor::Content::with_text(&text);
        content.move_to(Cursor { position: spans::position_of(&text, caret), selection: None });
        self.contents[i] = content;
        let b = &mut self.page.blocks[i];
        b.text = text;
        b.spans = spans;
        self.touch(i);
    }

    fn insert_block(&mut self, at: usize, block: Block) {
        self.contents.insert(at, text_editor::Content::with_text(&block.text));
        self.page.blocks.insert(at, block);
        self.expanded.insert(at, false);
        self.keys.insert(at, self.next_key);
        self.next_key += 1;
        self.dirty_at = Some(Instant::now());
        self.slash = None;
        self.link = None;
    }

    fn remove_block(&mut self, i: usize) -> Block {
        self.contents.remove(i);
        self.expanded.remove(i);
        self.keys.remove(i);
        self.dirty_at = Some(Instant::now());
        self.slash = None;
        self.link = None;
        self.page.blocks.remove(i)
    }

    /// A choice of the `/` menu was made: the `/` has done its work.
    pub fn clear_slash(&mut self) {
        if let Some(i) = self.slash.take()
            && self.page.blocks.get(i).is_some_and(|b| b.text == "/")
        {
            self.set_text(i, String::new(), Vec::new(), 0);
        }
    }

    /// Takes block `i` out; the block above gets its separator, or a new one when that has no blank
    /// line (as next to a picture) and would join the neighbours.
    fn cut_block(&mut self, i: usize) {
        let gone = self.remove_block(i);
        if i > 0 {
            let joins = i < self.page.blocks.len() && gone.gap.matches('\n').count() < 2;
            self.page.blocks[i - 1].gap = if joins { String::new() } else { gone.gap };
        }
    }

    /// Moves the caret into block `j` (at its end, or start) and asks for focus there.
    fn enter_block(&mut self, j: usize, at_end: bool) -> Option<usize> {
        self.close_raw(Some(j));
        self.contents[j].perform(Action::Move(if at_end { Motion::DocumentEnd } else { Motion::DocumentStart }));
        self.expanded[j] = true;
        self.focus = Some(j);
        Some(j)
    }

    fn set_kind(&mut self, i: usize, kind: Kind) {
        let b = &mut self.page.blocks[i];
        b.kind = match (&b.kind, kind) {
            // Switching between callout kinds keeps the title.
            (Kind::Callout { title, .. }, Kind::Callout { kind, .. }) => Kind::Callout { kind, title: title.clone() },
            // Picking Code again keeps the language and file name.
            (Kind::Code { lang, file }, Kind::Code { .. }) => Kind::Code { lang: lang.clone(), file: file.clone() },
            (_, k) => k,
        };
        if matches!(b.kind, Kind::Code { .. } | Kind::Divider | Kind::Embed | Kind::YouTube) {
            b.spans.clear();
        }
        self.touch(i);
    }

    /// Adds a snippet: in place of the focused block when that's an empty text block, otherwise after
    /// it (or at the end). Returns the block to focus.
    pub fn insert_code(&mut self, text: String, lang: String, file: Option<String>) -> Option<usize> {
        let kind = Kind::Code { lang, file };
        let caret = text.len();
        let at = match self.focus.filter(|f| self.page.blocks.get(*f).is_some_and(|b| b.kind == Kind::Text && b.text.is_empty())) {
            Some(f) => {
                self.set_kind(f, kind);
                f
            }
            None => self.insert_after_focus(Block::new(kind, "")),
        };
        self.set_text(at, text, Vec::new(), caret);
        self.slash = None;
        self.focus = Some(at);
        Some(at)
    }

    /// Adds a picture, clip or card: in place of the focused block when that's an empty text block,
    /// otherwise after it (or at the end). Typing goes on below it.
    pub fn insert_media(&mut self, kind: Kind, text: String) -> Option<usize> {
        let at = match self.focus.filter(|f| self.page.blocks.get(*f).is_some_and(|b| b.kind == Kind::Text && b.text.is_empty())) {
            Some(f) => {
                self.set_kind(f, kind);
                self.page.blocks[f].text = text;
                f
            }
            None => self.insert_after_focus(Block::new(kind, text)),
        };
        self.slash = None;
        self.line_below(at)
    }

    /// Adds a file whose copy just finished: where the typing is if it's still at `from` or on an empty
    /// line, otherwise below it, leaving the caret alone.
    pub fn insert_import(&mut self, name: String, from: &Spot) -> Option<usize> {
        let spot = self.spot();
        let empty = self.focus.is_some_and(|f| self.page.blocks.get(f).is_some_and(|b| b.kind == Kind::Text && b.text.is_empty()));
        if self.link.is_none() && (spot == *from || empty) {
            return self.insert_media(Kind::Embed, name);
        }
        let link = self.link.take();
        self.insert_after_focus(Block::new(Kind::Embed, name));
        self.link = link;
        None
    }

    /// Puts the picture `name` in place of the line that is just `url`, and says which block to focus.
    /// `None`: that line is gone.
    pub fn show_picture(&mut self, url: &str, name: String) -> Option<Option<usize>> {
        let at = self.page.blocks.iter().position(|b| b.kind == Kind::Text && b.text.trim() == url)?;
        self.set_kind(at, Kind::Embed);
        self.page.blocks[at].text = name;
        let typing = self.focus == Some(at) || !self.page.blocks.iter().any(|b| editable(&b.kind));
        Some(if typing { self.line_below(at) } else { None })
    }

    /// Moves to the empty text block below `at`, adding it if there's none.
    fn line_below(&mut self, at: usize) -> Option<usize> {
        if !self.page.blocks.get(at + 1).is_some_and(|b| b.kind == Kind::Text && b.text.is_empty()) {
            let mut line = Block::new(Kind::Text, "");
            line.gap = std::mem::take(&mut self.page.blocks[at].gap);
            self.insert_block(at + 1, line);
        }
        self.enter_block(at + 1, false)
    }

    /// A multi-line paste into ordinary text: a snippet, in place of any selection.
    fn paste(&mut self, i: usize, text: &str) -> Option<usize> {
        if self.contents[i].cursor().selection.is_some() {
            self.update(Msg::Edit(i, Action::Edit(Edit::Delete)));
        }
        self.focus = Some(i);
        self.insert_code(text.into(), code::detect(text).tag().into(), None)
    }

    /// The cell that's typed in and its block, unless someone else changed the table.
    fn cell_here(&mut self) -> Option<(usize, Cell)> {
        let (key, md, c, _) = self.cell.as_ref()?;
        let here = self.block_of(*key).filter(|i| self.page.blocks[*i].text == *md).map(|i| (i, *c));
        if here.is_none() {
            self.cell = None;
        }
        here
    }

    fn write_table(&mut self, i: usize, md: String, c: Cell, typed: String) {
        self.cell = Some((self.keys[i], md.clone(), c, typed));
        self.set_text(i, md, Vec::new(), 0);
    }

    /// The cell of block `i` that's typed in, and what's typed.
    pub fn cell(&self, i: usize) -> Option<(Cell, &str)> {
        let (_, md, c, typed) = self.cell.as_ref().filter(|c| self.keys.get(i) == Some(&c.0))?;
        (self.page.blocks[i].text == *md).then_some((*c, typed.as_str()))
    }

    /// The headings: their block, level and words.
    pub fn outline(&self) -> Vec<(usize, u8, String)> {
        let blocks = self.page.blocks.iter().enumerate();
        blocks.flat_map(|(i, b)| match b.kind {
            Kind::Heading => vec![(i, 1, b.text.clone())],
            Kind::Subheading => vec![(i, 2, b.text.clone())],
            Kind::Markdown if b.text.starts_with('#') => parts::parts(&b.text).into_iter().filter_map(|p| if let parts::Part::Heading(l, w) = p { Some((i, l, w.text)) } else { None }).collect(),
            _ => Vec::new(),
        }).filter(|h| !h.2.trim().is_empty()).collect()
    }

    /// The block that holds this line of the page as it's written.
    pub fn block_at(&self, line: usize) -> Option<usize> {
        let mut end = 0;
        markdown::pieces(&self.page).iter().position(|(b, gap)| {
            end += b.matches('\n').count() + gap.matches('\n').count();
            line < end
        }).or(self.page.blocks.len().checked_sub(1))
    }

    /// The block typing goes on in, for what's put there from elsewhere: a new line when that's code or the like.
    pub fn line_to_type_on(&mut self) -> usize {
        self.close_raw(None);
        match self.focus.filter(|f| self.page.blocks.get(*f).is_some_and(|b| text_like(&b.kind))) {
            Some(f) => f,
            None => self.insert_after_focus(Block::new(Kind::Text, "")),
        }
    }

    fn insert_after_focus(&mut self, mut block: Block) -> usize {
        let at = self.focus.map_or(self.page.blocks.len(), |f| (f + 1).min(self.page.blocks.len()));
        if at > 0 {
            // The separator after the block above now follows the new one.
            block.gap = std::mem::take(&mut self.page.blocks[at - 1].gap);
        }
        self.insert_block(at, block);
        at
    }

    /// Returns the block that should get keyboard focus, if that changes.
    pub fn update(&mut self, m: Msg) -> Option<usize> {
        match m {
            Msg::Edit(i, mut action) => {
                if let Action::Edit(Edit::Paste(s)) = &action {
                    let mut text = code::newlines(s);
                    if matches!(self.page.blocks.get(i)?.kind, Kind::Text | Kind::Heading | Kind::Subheading | Kind::Bullet) {
                        text.truncate(text.trim_end_matches('\n').len());
                        if text.contains('\n') {
                            return self.paste(i, &text);
                        }
                    }
                    action = Action::Edit(Edit::Paste(text.into()));
                }
                if let Action::Edit(Edit::Paste(s)) = &action
                    && self.page.blocks.get(i).is_some_and(|b| b.kind == Kind::Text && b.text.is_empty())
                    && markdown::youtube_id(s.trim()).is_some()
                {
                    self.focus = Some(i);
                    return self.insert_media(Kind::YouTube, s.trim().into());
                }
                self.close_raw(Some(i));
                let content = self.contents.get_mut(i)?;
                self.focus = Some(i);
                let is_edit = action.is_edit();
                content.perform(action);
                if !is_edit {
                    return None;
                }
                // The asked-for range no longer matches the text.
                if self.link.as_ref().is_some_and(|l| l.0 == i) {
                    self.link = None;
                }
                let b = &mut self.page.blocks[i];
                let new = content.text().replace("\r\n", "\n");
                spans::adjust(&mut b.spans, &b.text, &new);
                b.text = new;
                if b.kind == Kind::Text
                    && let Some((kind, n)) = shortcut(&b.text)
                {
                    let (text, mut sp) = (b.text[n..].to_string(), b.spans.clone());
                    spans::adjust(&mut sp, &b.text, &text);
                    let caret = spans::offset_of(&b.text, content.cursor().position).saturating_sub(n);
                    self.set_kind(i, kind);
                    self.set_text(i, text, sp, caret);
                    self.slash = None;
                    self.touch(i);
                    // The block is drawn by a different widget now, which starts unfocused.
                    return Some(i);
                } else if !matches!(b.kind, Kind::Code { .. } | Kind::Markdown)
                    && let Some(end) = spans::convert_markers(&mut b.text, &mut b.spans)
                {
                    *content = text_editor::Content::with_text(&b.text);
                    content.move_to(Cursor { position: spans::position_of(&b.text, end), selection: None });
                }
                let b = &self.page.blocks[i];
                self.slash = (b.kind == Kind::Text && b.text == "/").then_some(i);
                self.touch(i);
            }
            Msg::Mention(i, style, words) => {
                let (b, c) = (self.page.blocks.get(i).filter(|b| text_like(&b.kind))?, self.contents.get(i)?);
                let at = spans::offset_of(&b.text, c.cursor().position);
                let from = if b.text[..at].ends_with("[[") { at - 2 } else { at };
                let (mut text, mut sp) = (b.text.clone(), b.spans.clone());
                spans::replace(&mut text, &mut sp, from..at, &words);
                // A space after it, to type on outside the link.
                let end = from + words.len();
                if !text[end..].starts_with(char::is_whitespace) {
                    spans::replace(&mut text, &mut sp, end..end, " ");
                }
                sp.push(Span { range: from..end, style });
                self.set_text(i, text, sp, end + 1);
                return Some(i);
            }
            Msg::Enter(i) => {
                let b = self.page.blocks.get(i)?;
                if matches!(b.kind, Kind::Code { .. } | Kind::Markdown) {
                    return self.update(Msg::Edit(i, Action::Edit(Edit::Enter)));
                }
                if b.kind == Kind::Bullet && b.text.is_empty() {
                    self.set_kind(i, Kind::Text);
                    return Some(i);
                }
                if self.contents[i].cursor().selection.is_some() {
                    self.update(Msg::Edit(i, Action::Edit(Edit::Delete)));
                }
                let b = &mut self.page.blocks[i];
                let at = spans::offset_of(&b.text, self.contents[i].cursor().position);
                if b.kind == Kind::Text && at == b.text.len() && markdown::youtube_id(&b.text).is_some() {
                    self.set_kind(i, Kind::YouTube);
                    return self.line_below(i);
                }
                let (left, right) = split_spans(&b.spans, at);
                let mut next = Block::new(if b.kind == Kind::Bullet { Kind::Bullet } else { Kind::Text }, &b.text[at..]);
                next.spans = right;
                // The separator after this block now follows the new one.
                next.gap = std::mem::take(&mut b.gap);
                let head = b.text[..at].to_string();
                self.set_text(i, head, left, at);
                self.insert_block(i + 1, next);
                return self.enter_block(i + 1, false);
            }
            Msg::Backspace(i) => {
                let c = self.contents.get(i)?.cursor();
                let at_start = c.selection.is_none() && c.position == Position { line: 0, column: 0 };
                let b = &self.page.blocks[i];
                let empty = b.text.is_empty();
                if !at_start || (matches!(b.kind, Kind::Code { .. } | Kind::Markdown) && !empty) {
                    return self.update(Msg::Edit(i, Action::Edit(Edit::Backspace)));
                }
                if b.kind != Kind::Text {
                    self.set_kind(i, Kind::Text);
                    return Some(i);
                }
                if i == 0 {
                    return None;
                }
                if empty {
                    // With nothing above to type in, the line stays.
                    let target = (0..i).rev().find(|j| editable(&self.page.blocks[*j].kind))?;
                    self.cut_block(i);
                    return self.enter_block(target, true);
                }
                if !text_like(&self.page.blocks[i - 1].kind) {
                    return None;
                }
                let gone = self.remove_block(i);
                let prev = &mut self.page.blocks[i - 1];
                let join = prev.text.len();
                let mut sp = prev.spans.clone();
                sp.extend(gone.spans.iter().map(|s| Span { range: s.range.start + join..s.range.end + join, style: s.style.clone() }));
                prev.gap = gone.gap;
                let text = format!("{}{}", prev.text, gone.text);
                self.set_text(i - 1, text, sp, join);
                self.focus = Some(i - 1);
                return Some(i - 1);
            }
            Msg::Arrow(i, up) => {
                let c = self.contents.get(i)?;
                let line = c.cursor().position.line;
                let edge = if up { line == 0 } else { line + 1 >= c.line_count() };
                let n = self.page.blocks.len();
                let target = if !edge {
                    None
                } else if up {
                    (0..i).rev().find(|j| editable(&self.page.blocks[*j].kind))
                } else {
                    (i + 1..n).find(|j| editable(&self.page.blocks[*j].kind))
                };
                match target {
                    Some(j) => return self.enter_block(j, up),
                    None => self.contents[i].perform(Action::Move(if up { Motion::Up } else { Motion::Down })),
                }
            }
            Msg::SetKind(i, kind) => {
                self.page.blocks.get(i)?;
                self.clear_slash();
                let line = kind == Kind::Divider;
                self.set_kind(i, kind);
                return if line { self.line_below(i) } else { Some(i) };
            }
            Msg::End => {
                let last = self.page.blocks.len().checked_sub(1)?;
                let goes_on = matches!(self.page.blocks[last].kind, Kind::Text | Kind::Heading | Kind::Subheading | Kind::Bullet);
                return if goes_on { self.enter_block(last, true) } else { self.line_below(last) };
            }
            Msg::Style(i, style) => {
                let (Some(b), Some(c)) = (self.page.blocks.get_mut(i), self.contents.get(i)) else { return None };
                if let Some(range) = spans::byte_range(&b.text, c.cursor()) {
                    spans::toggle(&mut b.spans, range, style);
                    self.touch(i);
                }
            }
            Msg::LinkAsk(i) => {
                let (Some(b), Some(c)) = (self.page.blocks.get(i), self.contents.get(i)) else { return None };
                if let Some(range) = spans::byte_range(&b.text, c.cursor()) {
                    let url = b.spans.iter().find_map(|s| match &s.style {
                        Style::Link(u) if s.range.start < range.end && s.range.end > range.start => Some(u.clone()),
                        _ => None,
                    });
                    self.link = Some((i, range, url.unwrap_or_default()));
                }
            }
            Msg::LinkInput(v) => {
                if let Some(l) = &mut self.link {
                    l.2 = v;
                }
            }
            Msg::LinkCommit => {
                let (i, range, url) = self.link.take()?;
                // A path of this computer is kept the way a link can hold it.
                let url = crate::linked::typed(&url).map_or(url, |p| crate::linked::link_to(&p, self.project.as_deref()));
                if let Some(b) = self.page.blocks.get_mut(i).filter(|b| b.text.get(range.clone()).is_some()) {
                    spans::set_link(&mut b.spans, range, &url);
                    self.touch(i);
                }
            }
            Msg::Raw(i) => {
                let open = self.raw(i);
                self.close_raw(None);
                if !open && self.page.blocks.get(i)?.kind == Kind::Markdown {
                    self.raw = Some(self.keys[i]);
                    (self.focus, self.slash) = (Some(i), None);
                    return Some(i);
                }
            }
            Msg::Tick(i, line) => {
                let b = self.page.blocks.get(i).filter(|b| b.kind == Kind::Markdown)?;
                let text = kanban_core::parts::tick(&b.text, line)?.replace("\r\n", "\n");
                self.set_text(i, text, Vec::new(), 0);
            }
            Msg::Cell(i, cell) => {
                self.close_raw(None);
                let (key, b) = (*self.keys.get(i)?, self.page.blocks.get(i).filter(|b| b.kind == Kind::Markdown)?);
                if let Some(c) = cell {
                    self.cell = Some((key, b.text.clone(), c, parts::cell(&b.text, c)?));
                    self.focus = Some(i);
                    self.slash = None;
                }
            }
            Msg::CellInput(v) => {
                let (i, c) = self.cell_here()?;
                let md = parts::set_cell(&self.page.blocks[i].text, c, &v)?.replace("\r\n", "\n");
                self.write_table(i, md, c, v);
            }
            Msg::CellNext => {
                let (i, mut c) = self.cell_here()?;
                let md = &self.page.blocks[i].text;
                (c.line, c.col) = if c.col + 1 < c.cols { (c.line, c.col + 1) } else { (c.line + 1, 0) };
                // From the heads over the line under them.
                if c.col == 0 && is_head(md, Cell { line: c.line - 1, ..c }) {
                    c.line += 1;
                }
                let next = parts::cell(md, c).is_some().then_some(c);
                return self.update(Msg::Cell(i, next));
            }
            Msg::Row(add) => {
                let (i, mut c) = self.cell_here()?;
                let md = &self.page.blocks[i].text;
                let head = is_head(md, c);
                if add {
                    if head {
                        c.line += 1;
                    }
                    let md = parts::add_row(md, c)?.replace("\r\n", "\n");
                    (c.line, c.col) = (c.line + 1, 0);
                    self.write_table(i, md, c, String::new());
                } else if !head {
                    let md = parts::remove_row(md, c)?.replace("\r\n", "\n");
                    self.set_text(i, md, Vec::new(), 0);
                    self.cell = None;
                }
            }
            Msg::Write(i, md) => {
                self.page.blocks.get(i)?;
                self.clear_slash();
                self.set_kind(i, Kind::Markdown);
                self.set_text(i, md.into(), Vec::new(), md.len());
                return self.update(Msg::Raw(i));
            }
            Msg::CalloutTitle(i, v) => {
                if let Some(Kind::Callout { title, .. }) = self.page.blocks.get_mut(i).map(|b| &mut b.kind) {
                    *title = v;
                    self.touch(i);
                }
            }
            Msg::SetLang(i, l) => {
                if let Some(Kind::Code { lang, .. }) = self.page.blocks.get_mut(i).map(|b| &mut b.kind) {
                    *lang = l.tag().into();
                    self.touch(i);
                }
            }
            Msg::Expand(i, open) => *self.expanded.get_mut(i)? = open,
            Msg::Copy(_) => {}
            Msg::Remove(i) => {
                self.page.blocks.get(i)?;
                self.cut_block(i);
                if !self.page.blocks.iter().any(|b| editable(&b.kind)) {
                    self.insert_block(i, Block::new(Kind::Text, ""));
                }
                let next = (i..self.page.blocks.len()).find(|j| editable(&self.page.blocks[*j].kind));
                let j = next.or_else(|| (0..i).rev().find(|j| editable(&self.page.blocks[*j].kind)))?;
                return self.enter_block(j, j < i);
            }
            Msg::YouTube(i, v) => {
                self.focus = Some(i);
                self.page.blocks.get_mut(i).filter(|b| b.kind == Kind::YouTube)?.text = v.trim().into();
                if markdown::youtube_id(v.trim()).is_some() {
                    self.touch(i);
                    return self.line_below(i);
                }
            }
        }
        None
    }
}

fn plain(_: &Theme, _: text_editor::Status) -> text_editor::Style {
    let t = tok();
    text_editor::Style { background: Color::TRANSPARENT.into(), border: Border::default(), placeholder: t.muted, value: t.text, selection: alpha(t.accent, 0.4) }
}

/// The surface of everything in a page that isn't plain text.
pub fn boxed(t: &Theme) -> container::Style {
    crate::theme::fill(tok().tool, 18.0)(t)
}

fn edit<'a>(app: &'a App, e: &'a Editor, i: usize, size: f32, font: Font, marks: Vec<Mark>) -> Element<'a, Message> {
    let b = &e.page.blocks[i];
    let here = b.kind == Kind::Text && (e.focus == Some(i) || e.page.blocks.len() == 1);
    let all = spans::with_addresses(&b.text, &b.spans);
    let links = all.iter().filter_map(|s| {
        let goal = goal(&s.style).or_else(|| code_goal(&b.text[s.range.clone()], &s.style))?;
        let opens = app.opens_at_click(&goal);
        let lead = Box::new(move || {
            let (icon, words) = app.leads_to(&goal);
            (icon, if opens { words } else { format!("{words}  ·  Ctrl+click to open") })
        });
        Some(Link { range: s.range.clone(), opens, lead })
    }).collect();
    let spans = line_spans(&b.text, &all);
    let editor = text_editor(&e.contents[i])
        .id(block_id(i))
        .placeholder(if here { "Write something, or type / for more" } else { "" })
        .on_action(move |a| emsg(Msg::Edit(i, a)))
        .highlight_with::<SpanHl>(spans.clone(), format)
        .font(font)
        .size(ts(size))
        .padding([2, 4])
        .style(plain)
        .key_binding(move |k| bind(i, k, false));
    carets(editor, &b.text, spans, ts(size), font, true, marks, links)
}

/// Block keys: Enter, Backspace and Up/Down at the edges work across blocks; Ctrl+B / I / E toggle a
/// style and Ctrl+K asks for a link (not in code). Other keys do what they normally do.
fn bind(i: usize, k: text_editor::KeyPress, code: bool) -> Option<text_editor::Binding<Message>> {
    use iced::keyboard::{Key, key::Named};
    // iced calls this for every editor on the page; only the focused block may act on a key.
    if !matches!(k.status, text_editor::Status::Focused { .. }) {
        return None;
    }
    let (cmd, shift) = (k.modifiers.command(), k.modifiers.shift());
    let m = match k.key.as_ref() {
        // The text editor pastes only text; a copied picture or file is ours.
        Key::Character(c) if cmd && !shift && !code && c.eq_ignore_ascii_case("v") && let Some(kind) = media::clipboard_kind() => {
            return Some(text_editor::Binding::Custom(Message::Docs(super::Msg::PasteMedia(kind))));
        }
        // Undo steps back one save of the page (the text editor has no undo of its own).
        Key::Character(c) if cmd && (c.eq_ignore_ascii_case("z") || c.eq_ignore_ascii_case("y")) => {
            let redo = shift || c.eq_ignore_ascii_case("y");
            return Some(text_editor::Binding::Custom(Message::Docs(super::Msg::Undo(redo))));
        }
        Key::Character(c) if cmd && !code => match c.to_ascii_lowercase().as_str() {
            "b" => Some(Msg::Style(i, Style::Bold)),
            "i" => Some(Msg::Style(i, Style::Italic)),
            "e" => Some(Msg::Style(i, Style::Code)),
            "k" => Some(Msg::LinkAsk(i)),
            "f" => return Some(text_editor::Binding::Custom(Message::Docs(super::Msg::AskFind))),
            _ => None,
        },
        Key::Named(Named::Enter) if !shift && !cmd && !code => Some(Msg::Enter(i)),
        Key::Named(Named::Backspace) if !shift && !cmd => Some(Msg::Backspace(i)),
        Key::Named(Named::ArrowUp) if !shift && !cmd => Some(Msg::Arrow(i, true)),
        Key::Named(Named::ArrowDown) if !shift && !cmd => Some(Msg::Arrow(i, false)),
        _ => None,
    };
    match m {
        Some(m) => Some(text_editor::Binding::Custom(emsg(m))),
        None => text_editor::Binding::from_key_press(k),
    }
}

/// Line numbers beside an editor as wide as its longest line, so the scrolling is done around it:
/// iced draws the caret in the wrong place in an editor that scrolls sideways itself.
fn code_editor<'a>(e: &'a Editor, i: usize, lang: Lang, lines: usize, marks: Vec<Mark>) -> Element<'a, Message> {
    let wide = code::width(&e.page.blocks[i].text) + 24.0;
    let nums = code::width(&lines.to_string()) + 10.0;
    let code = responsive(move |area| {
        let code = text_editor(&e.contents[i])
            .id(block_id(i))
            .on_action(move |a| emsg(Msg::Edit(i, a)))
            .highlight_with::<CodeHl>(lang, code::format)
            .font(MONO)
            .size(ts(code::SIZE))
            .padding([0, 4])
            .width(wide.max(area.width))
            .wrapping(text::Wrapping::None)
            .style(plain)
            .key_binding(move |k| bind(i, k, true));
        code::scroll(carets(code, &e.page.blocks[i].text, Vec::new(), ts(code::SIZE), MONO, false, marks.clone(), Vec::new()))
    });
    row![container(code::numbers(lines)).width(nums), code.height(iced::Shrink)].into()
}

fn block_view<'a>(app: &'a App, e: &'a Editor, i: usize, b: &'a Block, marks: Vec<Mark>) -> Element<'a, Message> {
    let body = Font::with_name("Segoe UI");
    match &b.kind {
        Kind::Text => edit(app, e, i, 14.0, body, marks),
        Kind::Heading => container(edit(app, e, i, 21.0, SEMIBOLD, marks)).padding(Padding::ZERO.top(8)).into(),
        Kind::Subheading => container(edit(app, e, i, 17.0, SEMIBOLD, marks)).padding(Padding::ZERO.top(4)).into(),
        Kind::Bullet => row![text("•").size(ts(14.0)).color(SOFT), edit(app, e, i, 14.0, body, marks)].spacing(6).padding(Padding::ZERO.left(8)).into(),
        Kind::Callout { title, .. } => {
            let color = mix(look(&b.kind).1, tok().text, 0.25);
            let title = text_input("Title", title)
                .on_input(move |v| emsg(Msg::CalloutTitle(i, v)))
                .font(SEMIBOLD)
                .size(ts(14.0))
                .padding([2, 4])
                .style(move |_, _| text_input::Style {
                    background: Color::TRANSPARENT.into(),
                    border: Border::default(),
                    icon: color,
                    placeholder: tok().muted,
                    value: color,
                    selection: alpha(tok().accent, 0.4),
                });
            let words = container(column![title, edit(app, e, i, 14.0, body, marks)].spacing(2)).width(Fill).padding(Padding::new(12.0).top(14).left(30)).style(boxed);
            // The badge sticks out over the corner.
            let out = container(words).padding(Padding::ZERO.top(12).left(12));
            container(stack![out, super::toolbar::box_badge(app, i, &b.kind)]).padding(Padding::ZERO.top(8).bottom(4)).into()
        }
        Kind::Code { lang, file } => {
            let shown = lang_for(lang, &b.text);
            // An unknown tag (`toml`) is shown as it is and stays until another is picked.
            let known = lang.is_empty() || Lang::from_tag(lang).is_some();
            let name = if known { shown.to_string() } else { lang.clone() };
            let pick = crate::app::menus::dropdown(app, crate::app::menus::MenuId::Lang(i), name, "code", tok().accent, ts(150.0));
            let lines = code::line_count(&b.text);
            let folded = e.collapsed(i);
            let body = if folded { code::read_only(&b.text, shown, code::FOLD) } else { code_editor(e, i, shown, lines, marks) };
            let more = (lines > code::FOLD).then(|| code::fold_button(folded, lines, emsg(Msg::Expand(i, folded))));
            container(column![code::header(pick, file.clone(), lines, emsg(Msg::Copy(i))), body, more].spacing(6))
                .padding([8, 12])
                .style(code_box)
                .into()
        }
        Kind::Divider => container(container(Space::new().height(3).width(Fill)).style(crate::theme::fill(tok().line, 2.0))).padding([9, 4]).into(),
        Kind::Markdown if b.text.trim().is_empty() => Space::new().height(0).into(),
        Kind::Embed | Kind::YouTube => super::media_view::view(app, i, b),
        Kind::Markdown if e.raw(i) => {
            let editor = text_editor(&e.contents[i])
                .id(block_id(i))
                .on_action(move |a| emsg(Msg::Edit(i, a)))
                .font(MONO)
                .size(ts(code::SIZE))
                .padding([2, 4])
                .style(plain)
                .key_binding(move |k| bind(i, k, true));
            let done = crate::widgets::controls::action("check", "Done").on_press(emsg(Msg::Raw(i)));
            let top = row![text("Markdown").size(ts(11.0)).color(tok().muted).width(Fill), done].align_y(iced::Alignment::Center);
            container(column![top, carets(editor, &b.text, Vec::new(), ts(code::SIZE), MONO, true, marks, Vec::new())].spacing(6)).padding([8, 12]).style(code_box).into()
        }
        Kind::Markdown => super::written::view(app, i, &b.text, e.cell(i)),
    }
}

pub fn view<'a>(app: &'a App, e: &'a Editor) -> Element<'a, Message> {
    let mut col = column![].spacing(6).width(Fill);
    let mut keys = Vec::new();
    let mut marks = app.marks(e);
    for (i, b) in e.page.blocks.iter().enumerate() {
        let block = super::toolbar::with_tools(app, e, i, block_view(app, e, i, b, marks.remove(&i).unwrap_or_default()));
        keys.push(e.keys[i]);
        let block = container(block);
        let block = if app.docs.jump == Some(i) { block.id(super::JUMP_ID) } else { block };
        col = col.push(mouse_area(block).on_right_press(Message::Context(Target::Block(i))));
        if let Some((_, _, url)) = e.link.as_ref().filter(|l| l.0 == i) {
            let input = text_input("Paste a link and press Enter (empty removes it)", url)
                .id(LINK_ID)
                .on_input(|v| emsg(Msg::LinkInput(v)))
                .on_submit(emsg(Msg::LinkCommit))
                .size(ts(13.0))
                .padding([8, 12])
                .style(crate::theme::text_input_style);
            keys.push(u64::MAX);
            col = col.push(container(crate::widgets::controls::well(input, false)).max_width(480));
        }
    }
    // The empty rest of the page is for typing on.
    keys.push(u64::MAX - 1);
    crate::widgets::by_key::by_key(keys, col.push(mouse_area(Space::new().width(Fill).height(160)).on_press(emsg(Msg::End)).interaction(iced::mouse::Interaction::Text)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(named: iced::keyboard::key::Named, status: text_editor::Status) -> text_editor::KeyPress {
        use iced::keyboard::{Key, Modifiers, key::{Code, Physical}};
        text_editor::KeyPress { key: Key::Named(named), modified_key: Key::Named(named), physical_key: Physical::Code(Code::Enter), modifiers: Modifiers::default(), text: None, status }
    }

    #[test]
    fn ctrl_z_and_y_undo_in_every_block() {
        use iced::keyboard::{Key, Modifiers, key::{Code, Physical}};
        let key = |c: &str, m: Modifiers| text_editor::KeyPress { key: Key::Character(c.into()), modified_key: Key::Character(c.into()), physical_key: Physical::Code(Code::KeyZ), modifiers: m, text: None, status: text_editor::Status::Focused { is_hovered: false } };
        let undo = |b: Option<text_editor::Binding<Message>>| match b {
            Some(text_editor::Binding::Custom(Message::Docs(crate::app::docs::Msg::Undo(r)))) => Some(r),
            _ => None,
        };
        for code in [false, true] {
            assert_eq!(undo(bind(0, key("z", Modifiers::CTRL), code)), Some(false));
            assert_eq!(undo(bind(0, key("y", Modifiers::CTRL), code)), Some(true));
            assert_eq!(undo(bind(0, key("Z", Modifiers::CTRL | Modifiers::SHIFT), code)), Some(true));
        }
    }

    /// iced asks every editor on the page about a key press, so only the focused one may answer.
    #[test]
    fn only_the_focused_block_answers_keys() {
        use iced::keyboard::key::Named;
        let focused = text_editor::Status::Focused { is_hovered: false };
        assert!(matches!(bind(3, press(Named::Enter, focused), false), Some(text_editor::Binding::Custom(_))));
        for n in [Named::Enter, Named::Backspace, Named::ArrowUp, Named::ArrowDown] {
            assert!(bind(3, press(n, text_editor::Status::Active), false).is_none(), "{n:?}");
            assert!(bind(3, press(n, text_editor::Status::Hovered), true).is_none(), "{n:?}");
        }
    }

    #[test]
    fn editor_builds_one_content_per_block() {
        let e = Editor::load("P", "# Title\n\nSome **bold**\nline two\n\n| t |\n");
        assert_eq!(e.contents.len(), e.page.blocks.len());
        assert_eq!(e.contents.len(), 3);
        assert_eq!(e.contents[1].text(), "Some bold\nline two");
        assert!(e.focus.is_none() && e.dirty_at.is_none() && e.conflict.is_none());
    }

    #[test]
    fn typing_follows_spans_and_keys_toggle_styles() {
        use iced::widget::text_editor::{Action, Edit, Motion};
        use kanban_core::markdown::{Span, Style};
        let mut e = Editor::load("P", "say **hi**\n");
        e.update(Msg::Edit(0, Action::Move(Motion::DocumentEnd)));
        assert!(e.dirty_at.is_none(), "moving the caret isn't an edit");
        e.update(Msg::Edit(0, Action::Edit(Edit::Insert('!'))));
        let b = &e.page.blocks[0];
        assert_eq!(b.text, "say hi!");
        assert_eq!(b.spans, vec![Span { range: 4..7, style: Style::Bold }]);
        assert!(b.source.is_none() && e.dirty_at.is_some());
        e.update(Msg::Edit(0, Action::SelectAll));
        e.update(Msg::Style(0, Style::Italic));
        assert!(e.page.blocks[0].spans.contains(&Span { range: 0..7, style: Style::Italic }));
        // Typed markers turn into a style and the text loses them.
        for c in " *ok*".chars() {
            e.update(Msg::Edit(0, Action::Move(Motion::DocumentEnd)));
            e.update(Msg::Edit(0, Action::Edit(Edit::Insert(c))));
        }
        assert_eq!(e.page.blocks[0].text, "say hi! ok");
        assert_eq!(e.contents[0].text(), "say hi! ok");
        // Ctrl+K: link the selection.
        e.update(Msg::Edit(0, Action::SelectAll));
        e.update(Msg::LinkAsk(0));
        e.update(Msg::LinkInput("https://x.y".into()));
        e.update(Msg::LinkCommit);
        assert!(e.page.blocks[0].spans.iter().any(|s| s.style == Style::Link("https://x.y".into()) && s.range == (0..10)));
        assert!(e.link.is_none());
    }

    use iced::widget::text_editor::{Action, Edit, Motion};

    fn typed(e: &mut Editor, i: usize, s: &str) {
        for c in s.chars() {
            e.update(Msg::Edit(i, Action::Edit(Edit::Insert(c))));
        }
    }

    fn kinds(e: &Editor) -> Vec<Kind> {
        e.page.blocks.iter().map(|b| b.kind.clone()).collect()
    }

    #[test]
    fn enter_splits_and_continues_list() {
        let mut e = Editor::load("P", "- one two\n");
        e.update(Msg::Edit(0, Action::Move(Motion::DocumentStart)));
        for _ in 0..3 {
            e.update(Msg::Edit(0, Action::Move(Motion::Right)));
        }
        assert_eq!(e.update(Msg::Enter(0)), Some(1));
        assert_eq!(kinds(&e), vec![Kind::Bullet, Kind::Bullet]);
        assert_eq!((e.page.blocks[0].text.as_str(), e.page.blocks[1].text.as_str()), ("one", " two"));
        assert_eq!(e.contents[1].text(), " two");
        // Enter at the end makes an empty bullet; Enter on that ends the list.
        e.update(Msg::Edit(1, Action::Move(Motion::DocumentEnd)));
        e.update(Msg::Enter(1));
        assert_eq!(e.update(Msg::Enter(2)), Some(2));
        assert_eq!(kinds(&e), vec![Kind::Bullet, Kind::Bullet, Kind::Text]);
        assert_eq!(markdown::serialize(&e.page), "- one\n-  two\n\n\n");
        // A heading's Enter makes a text block; code keeps Enter as a new line.
        let mut e = Editor::load("P", "# Hi\n\n```\nx\n```\n");
        e.update(Msg::Edit(0, Action::Move(Motion::DocumentEnd)));
        e.update(Msg::Enter(0));
        assert_eq!(kinds(&e)[1], Kind::Text);
        e.update(Msg::Edit(2, Action::Move(Motion::DocumentEnd)));
        e.update(Msg::Enter(2));
        assert_eq!(e.page.blocks.len(), 3);
        assert_eq!(e.page.blocks[2].text, "x\n");
    }

    #[test]
    fn backspace_on_empty_converts_then_removes() {
        let mut e = Editor::load("P", "x\n\n## \n");
        assert_eq!(kinds(&e), vec![Kind::Text, Kind::Subheading]);
        e.update(Msg::Backspace(1));
        assert_eq!(kinds(&e), vec![Kind::Text, Kind::Text]);
        assert_eq!(e.update(Msg::Backspace(1)), Some(0));
        assert_eq!(kinds(&e), vec![Kind::Text]);
        assert_eq!(e.contents.len(), 1);
        // Not at the start: an ordinary backspace.
        e.update(Msg::Edit(0, Action::Move(Motion::DocumentEnd)));
        e.update(Msg::Backspace(0));
        assert_eq!(e.page.blocks[0].text, "");
    }

    #[test]
    fn backspace_at_start_merges_with_spans() {
        let mut e = Editor::load("P", "a **b**\n\nc *d*\n");
        e.update(Msg::Edit(1, Action::Move(Motion::DocumentStart)));
        assert_eq!(e.update(Msg::Backspace(1)), Some(0));
        assert_eq!(e.page.blocks.len(), 1);
        assert_eq!(e.page.blocks[0].text, "a bc d");
        assert_eq!(e.contents[0].text(), "a bc d");
        assert_eq!(e.contents[0].cursor().position.column, 3, "caret at the join");
        assert_eq!(markdown::serialize(&e.page), "a **b**c *d*\n");
    }

    #[test]
    fn editing_while_asking_for_a_link_drops_the_stale_range() {
        let mut e = Editor::load("P", "ab\n");
        e.update(Msg::Edit(0, Action::Move(Motion::DocumentStart)));
        e.update(Msg::Edit(0, Action::Select(Motion::Right)));
        e.update(Msg::LinkAsk(0));
        assert_eq!(e.link.as_ref().map(|l| l.1.clone()), Some(0..1));
        // Back in the block, a 2-byte letter typed in front puts the old range mid-character.
        e.update(Msg::Edit(0, Action::Move(Motion::DocumentStart)));
        e.update(Msg::Edit(0, Action::Edit(Edit::Insert('é'))));
        e.update(Msg::LinkInput("https://x.y".into()));
        e.update(Msg::LinkCommit);
        assert!(e.page.blocks[0].spans.iter().all(|s| !matches!(s.style, Style::Link(_))));
        let _ = kanban_core::markdown::serialize(&e.page); // what autosave does; must not panic
    }

    #[test]
    fn markdown_shortcut_keeps_typing_focus() {
        let mut e = Editor::load("P", "");
        e.update(Msg::Edit(0, Action::Edit(Edit::Insert('#'))));
        assert_eq!(e.update(Msg::Edit(0, Action::Edit(Edit::Insert(' ')))), Some(0), "the block's widget changes; focus it again");
        assert_eq!(e.page.blocks[0].kind, Kind::Heading);
    }

    #[test]
    fn markdown_shortcuts_change_kind() {
        let cases = [
            ("# ", Kind::Heading),
            ("## ", Kind::Subheading),
            ("- ", Kind::Bullet),
            ("> ", Kind::Callout { kind: CalloutKind::Note, title: String::new() }),
            ("```", Kind::Code { lang: String::new(), file: None }),
        ];
        for (prefix, kind) in cases {
            let mut e = Editor::load("P", "");
            assert_eq!(e.page.blocks.len(), 1, "an empty page has one text block to type in");
            typed(&mut e, 0, prefix);
            assert_eq!(e.page.blocks[0].kind, kind, "{prefix}");
            typed(&mut e, 0, "Hi");
            assert_eq!(e.page.blocks[0].text, "Hi");
        }
    }

    #[test]
    fn insert_and_slash_add_block() {
        let mut e = Editor::load("P", "x\n");
        e.update(Msg::Edit(0, Action::Move(Motion::DocumentEnd)));
        e.update(Msg::Enter(0));
        typed(&mut e, 1, "/");
        assert_eq!(e.update(Msg::SetKind(1, Kind::Divider)), Some(2), "typing goes on below a line");
        assert_eq!(kinds(&e), vec![Kind::Text, Kind::Divider, Kind::Text]);
        let mut e = Editor::load("P", "");
        typed(&mut e, 0, "/");
        assert_eq!(e.slash, Some(0));
        e.update(Msg::SetKind(0, Kind::Heading));
        assert_eq!((e.page.blocks[0].kind.clone(), e.page.blocks[0].text.as_str(), e.slash), (Kind::Heading, "", None));
        typed(&mut e, 0, "/x");
        assert_eq!(e.slash, None, "only a lone / opens the menu");
    }

    #[test]
    fn a_click_below_the_page_goes_on_typing() {
        let mut e = Editor::load("P", "a\n\nb\n");
        assert_eq!(e.update(Msg::End), Some(1));
        assert!(e.dirty_at.is_none(), "nothing was added");
        let mut e = Editor::load("P", "a\n\n```\nx\n```\n");
        assert_eq!(e.update(Msg::End), Some(2));
        typed(&mut e, 2, "y");
        assert_eq!(markdown::serialize(&e.page), "a\n\n```\nx\n```\n\ny\n");
    }

    #[test]
    fn arrows_cross_into_neighbouring_blocks() {
        let mut e = Editor::load("P", "a\n\n| t |\n\nb\nc\n");
        e.update(Msg::Edit(2, Action::Move(Motion::DocumentStart)));
        assert_eq!(e.update(Msg::Arrow(2, true)), Some(0), "skips the read-only block");
        assert_eq!(e.update(Msg::Arrow(0, false)), Some(2));
        e.update(Msg::Edit(2, Action::Move(Motion::DocumentStart)));
        assert_eq!(e.update(Msg::Arrow(2, false)), None, "line 1 of 2 moves within the block");
    }

    fn code_page(n: usize) -> String {
        let lines: String = (1..=n).map(|i| format!("line {i}\n")).collect();
        format!("```powershell\n{lines}```\n")
    }

    #[test]
    fn long_code_starts_collapsed_and_expands() {
        let mut e = Editor::load("P", &code_page(21));
        assert!(e.collapsed(0));
        assert!(!Editor::load("P", &code_page(20)).collapsed(0));
        e.update(Msg::Expand(0, true));
        assert!(!e.collapsed(0));
        e.update(Msg::Expand(0, false));
        assert!(e.collapsed(0));
        assert!(e.dirty_at.is_none(), "folding isn't an edit");
    }

    #[test]
    fn editing_never_collapses_a_snippet() {
        let mut e = Editor::load("P", &code_page(20));
        e.update(Msg::Edit(0, Action::Move(Motion::DocumentEnd)));
        e.update(Msg::Edit(0, Action::Edit(Edit::Enter)));
        assert_eq!(crate::code::line_count(&e.page.blocks[0].text), 21);
        assert!(!e.collapsed(0), "still open under the caret");
        // Arrowing down into a collapsed snippet opens it.
        let mut e = Editor::load("P", &format!("above\n\n{}", code_page(30)));
        assert_eq!(e.update(Msg::Arrow(0, false)), Some(1));
        assert!(!e.collapsed(1));
    }

    #[test]
    fn expansion_follows_its_block() {
        let mut e = Editor::load("P", &format!("above\n\n{}", code_page(30)));
        e.update(Msg::Expand(1, true));
        e.update(Msg::Edit(0, Action::Move(Motion::DocumentEnd)));
        e.update(Msg::Enter(0));
        assert_eq!(e.expanded.len(), e.page.blocks.len());
        assert!(!e.collapsed(2), "moved down one with its block");
    }

    #[test]
    fn showing_code_never_changes_the_file() {
        let (_d, app) = crate::app::tests::test_app();
        for src in ["```ps1\r\nGet-Date\r\n```\r\n", "```\ngit status\n```", "```toml\na = 1\n```\n"] {
            let mut e = Editor::load("P", src);
            let _ = view(&app, &e);
            e.update(Msg::Expand(0, true));
            e.update(Msg::Copy(0));
            assert!(e.dirty_at.is_none());
            assert_eq!(kanban_core::markdown::serialize(&e.page), src);
        }
    }

    #[test]
    fn choosing_code_again_keeps_language_and_file_name() {
        let src = "```powershell title=\"a.ps1\"\nGet-Date\n```\n";
        let mut e = Editor::load("P", src);
        e.update(Msg::SetKind(0, Kind::Code { lang: String::new(), file: None }));
        assert_eq!(kanban_core::markdown::serialize(&e.page), src);
    }

    #[test]
    fn picking_a_language_saves_its_tag() {
        let mut e = Editor::load("P", "```\ngit status\n```\n");
        e.update(Msg::SetLang(0, crate::code::Lang::Plain));
        assert_eq!(kanban_core::markdown::serialize(&e.page), "```text\ngit status\n```\n");
        assert!(e.dirty_at.is_some());
    }

    #[test]
    fn pasting_lines_makes_a_snippet() {
        let paste = |s: &str| Action::Edit(Edit::Paste(std::sync::Arc::new(s.to_string())));
        let mut e = Editor::load("P", "");
        assert_eq!(e.update(Msg::Edit(0, paste("Get-Date\r\nGet-Item x\r\n"))), Some(0));
        assert_eq!(e.page.blocks[0].kind, Kind::Code { lang: "powershell".into(), file: None });
        assert_eq!(e.page.blocks[0].text, "Get-Date\nGet-Item x");
        // Beside existing text it goes after the block, which stays as it was.
        let mut e = Editor::load("P", "- item\n");
        assert_eq!(e.update(Msg::Edit(0, paste("a\nb"))), Some(1));
        assert_eq!((e.page.blocks[0].text.as_str(), e.page.blocks[1].text.as_str()), ("item", "a\nb"));
        // Pasting over a selection replaces it.
        let mut e = Editor::load("P", "old\n");
        e.update(Msg::Edit(0, Action::SelectAll));
        e.update(Msg::Edit(0, paste("a\nb")));
        assert_eq!((e.page.blocks.len(), e.page.blocks[0].text.as_str()), (1, "a\nb"));
        // One line, or a line copied with its line break, is ordinary text.
        let mut e = Editor::load("P", "");
        e.update(Msg::Edit(0, paste("just words\r\n")));
        assert_eq!((&e.page.blocks[0].kind, e.page.blocks[0].text.as_str()), (&Kind::Text, "just words"));
        // Inside code it's just more code.
        let mut e = Editor::load("P", "```\nx\n```\n");
        e.update(Msg::Edit(0, paste("a\nb")));
        assert_eq!(e.page.blocks.len(), 1);
    }

    /// Finding: one stray carriage return turned every block read-only on reopening.
    #[test]
    fn pasted_carriage_returns_never_reach_the_page() {
        for src in ["x\n", "```\nx\n```\n", "> [!note] T\n> x\n"] {
            let mut e = Editor::load("P", src);
            e.update(Msg::Edit(0, Action::Edit(Edit::Paste("a\r\r\nb\rc".to_string().into()))));
            let md = markdown::serialize(&e.page);
            assert!(!md.contains('\r') && md.contains("a\n"), "{md:?}");
            assert!(markdown::parse(&md).blocks.iter().all(|b| b.kind != Kind::Markdown), "{md:?}");
        }
    }

    #[test]
    fn media_replaces_an_empty_line_and_typing_goes_on_below() {
        let mut e = Editor::load("P", "one\n\ntwo\n");
        e.update(Msg::Edit(0, Action::Move(Motion::DocumentEnd)));
        assert_eq!(e.insert_media(Kind::Embed, "a.png".into()), Some(2));
        // A second file dropped right after goes below the first.
        assert_eq!(e.insert_media(Kind::Embed, "b.png".into()), Some(3));
        assert_eq!(kinds(&e), [Kind::Text, Kind::Embed, Kind::Embed, Kind::Text, Kind::Text]);
        let md = markdown::serialize(&e.page);
        assert!(md.starts_with("one\n\n![[a.png]]\n\n![[b.png]]\n") && md.ends_with("two\n"), "{md:?}");
    }

    #[test]
    fn media_can_be_removed_and_leaves_a_line_to_type_on() {
        let mut e = Editor::load("P", "![[a.png]]\n\nafter\n");
        assert_eq!(e.update(Msg::Remove(0)), Some(0));
        assert_eq!(markdown::serialize(&e.page), "after\n");
        let mut e = Editor::load("P", "![[a.png]]\n");
        e.update(Msg::Remove(0));
        assert!(e.page.blocks.iter().any(|b| editable(&b.kind)));
    }

    #[test]
    fn youtube_link_becomes_a_card() {
        let link = "https://youtu.be/aqz-KE-bpKQ";
        let mut e = Editor::load("P", "");
        e.update(Msg::Edit(0, Action::Edit(Edit::Paste(link.to_string().into()))));
        assert_eq!((e.page.blocks[0].kind.clone(), e.page.blocks[0].text.as_str()), (Kind::YouTube, link));
        let mut e = Editor::load("P", "");
        typed(&mut e, 0, link);
        assert_eq!(e.update(Msg::Enter(0)), Some(1));
        assert_eq!(kinds(&e), [Kind::YouTube, Kind::Text]);
        // Inside a sentence it stays text.
        let mut e = Editor::load("P", "see \n");
        e.update(Msg::Edit(0, Action::Move(Motion::DocumentEnd)));
        e.update(Msg::Edit(0, Action::Edit(Edit::Paste(link.to_string().into()))));
        assert_eq!(kinds(&e), [Kind::Text]);
        // From the menu: typed into the card until it's a real link.
        let mut e = Editor::load("P", "");
        e.update(Msg::SetKind(0, Kind::YouTube));
        e.update(Msg::YouTube(0, "nope".into()));
        assert!(!markdown::serialize(&e.page).contains("nope"));
        e.update(Msg::YouTube(0, link.into()));
        assert!(markdown::serialize(&e.page).contains(link));
    }

    #[test]
    fn removing_a_picture_keeps_its_neighbours_apart() {
        for above in ["# Setup", "> [!note] N\n> body", "- item", "plain"] {
            let mut e = Editor::load("P", &format!("{above}\n\n![[a.png]]\nThen run it.\n"));
            let before = kinds(&e);
            e.update(Msg::Remove(1));
            let md = markdown::serialize(&e.page);
            assert_eq!(kinds(&Editor::load("P", &md)), [before[0].clone(), before[2].clone()], "{md:?}");
        }
    }

    /// The focused block's text, and what's selected in it.
    fn spot(e: &Editor) -> (String, Cursor) {
        let f = e.focus.unwrap();
        (e.page.blocks[f].text.clone(), e.contents[f].cursor())
    }

    #[test]
    fn the_keyboard_stays_in_a_block_that_moves() {
        use iced::advanced::widget::{Operation, Tree, operation::Focusable};
        use iced::advanced::{Layout, layout::Limits};
        struct Focus(Vec<(bool, String)>, Option<String>);
        impl Operation for Focus {
            fn traverse(&mut self, f: &mut dyn FnMut(&mut dyn Operation)) {
                f(self);
            }
            fn focusable(&mut self, id: Option<&iced::widget::Id>, _: iced::Rectangle, state: &mut dyn Focusable) {
                let Some(i) = (0..9).find(|i| id == Some(&iced::widget::Id::from(block_id(*i)))) else { return };
                if self.1.as_ref() == Some(&block_id(i)) {
                    state.focus();
                }
                self.0.push((state.is_focused(), block_id(i)));
            }
        }
        let dir = tempfile::tempdir().unwrap();
        let app = crate::app::App::open(dir.path().into(), dir.path().into()).0;
        let start = "one\n\ntwo\n\nthree\n";
        let mut e = Editor::load("P", start);
        let mut tree = Tree::empty();
        let mut focused = |e: &Editor, set: Option<usize>| {
            let renderer = iced::futures::executor::block_on(<iced::Renderer as iced::advanced::renderer::Headless>::new(Font::DEFAULT, 14.into(), None)).unwrap();
            let mut view = view(&app, e);
            tree.diff(view.as_widget());
            let node = view.as_widget_mut().layout(&mut tree, &renderer, &Limits::new(iced::Size::ZERO, iced::Size::new(800.0, 800.0)));
            let mut op = Focus(vec![], set.map(block_id));
            view.as_widget_mut().operate(&mut tree, Layout::new(&node), &renderer, &mut op);
            op.0.into_iter().filter(|f| f.0).map(|f| f.1).collect::<Vec<_>>()
        };
        assert_eq!(focused(&e, Some(1)), [block_id(1)]);
        e.update(Msg::Edit(1, Action::Edit(Edit::Insert('!'))));
        for (theirs, at) in [("one\n\nnew\n\n!two\n\nthree\n", 2), ("0\n\none\n\nnew\n\n!two\n\nthree\n", 3), ("0\n\n!two\n\nthree\n", 1), ("!two\n\n3\n\n4\n", 0)] {
            e.take(theirs);
            assert_eq!(focused(&e, None), [block_id(at)], "{theirs}");
        }
    }

    #[test]
    fn typing_stays_while_others_write() {
        let mut e = Editor::load("P", "one\n\ntwo and **more**\n\n- three\n- four\n");
        e.contents[1].move_to(Cursor { position: Position { line: 0, column: 3 }, selection: None });
        e.update(Msg::Edit(1, Action::Edit(Edit::Insert('!'))));
        e.update(Msg::Edit(1, Action::Select(Motion::Right)));
        let (before, key) = (spot(&e), e.keys[1]);
        assert_eq!(before.0, "two! and more");
        let mine = markdown::serialize(&e.page);
        for theirs in [
            mine.replace("one", "ONE"),
            format!("new\n\n{mine}"),
            mine.replace("one\n\n", ""),
            mine.replace("- four\n", "- 4\n\n```\ncode\n```\n"),
            mine.replace("one", "new\n\nONE").replace("four", "4\n- five"),
            mine.replace("one\n", "![[a.png]]\n\n| t |\n"),
        ] {
            e.take(&theirs);
            assert_eq!((spot(&e), e.keys[e.focus.unwrap()]), (before.clone(), key), "{theirs}");
            assert_eq!(markdown::serialize(&e.page), theirs);
            assert!(e.dirty_at.is_some());
            let all = [e.contents.len(), e.expanded.len(), e.keys.len()];
            assert_eq!(all, [e.page.blocks.len(); 3], "{theirs}");
            let keys: std::collections::HashSet<_> = e.keys.iter().collect();
            assert_eq!(keys.len(), e.keys.len());
            for (b, c) in e.page.blocks.iter().zip(&e.contents) {
                assert_eq!(b.text, c.text().trim_end_matches('\n').replace("\r\n", "\n"), "{theirs}");
            }
            assert_eq!(kinds(&e), kinds(&Editor::load("P", &theirs)));
            e.take(&mine);
            assert_eq!(spot(&e), before);
        }
    }

    #[test]
    fn an_empty_line_to_type_on_stays() {
        for (at, theirs) in [(0, "ONE\n\ntwo\n"), (1, "one\n\nTWO\n"), (1, "new\n\none\n\ntwo\n\nmore\n")] {
            let mut e = Editor::load("P", "one\n\ntwo\n");
            e.update(Msg::Edit(at, Action::Move(Motion::DocumentEnd)));
            e.update(Msg::Enter(at));
            assert_eq!(spot(&e).0, "");
            e.take(theirs);
            assert_eq!(spot(&e).0, "");
            e.update(Msg::Edit(e.focus.unwrap(), Action::Edit(Edit::Insert('x'))));
            let text = markdown::serialize(&e.page);
            let words = |t: &str| t.split_whitespace().map(String::from).collect::<Vec<_>>();
            let mut without = words(&text);
            without.retain(|w| w != "x");
            assert_eq!(without, words(theirs), "{text}");
            assert!(text.contains("\n\nx"), "{text:?}");
        }
    }

    #[test]
    fn a_block_changed_under_the_caret_keeps_it_near() {
        let mut e = Editor::load("P", "one\n\ntwo é\n\nthree\n");
        e.update(Msg::Edit(1, Action::Move(Motion::DocumentEnd)));
        e.take("one\n\n# twenty ü\n\nthree\n");
        assert_eq!((spot(&e).0.as_str(), spot(&e).1.position.column > 2), ("twenty ü", true));
        // The whole page is gone: there's still somewhere to type.
        e.take("");
        assert_eq!((kinds(&e), e.dirty_at.is_none()), (vec![Kind::Text], true));
    }

    #[test]
    fn line_below_a_first_picture_stays() {
        let mut e = Editor::load("P", "![[a.png]]\n");
        e.focus = Some(1);
        assert_eq!(e.update(Msg::Backspace(1)), None);
        assert_eq!((kinds(&e), e.focus), (vec![Kind::Embed, Kind::Text], Some(1)));
    }
}
