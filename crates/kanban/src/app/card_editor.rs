//! The card editor dialog.
use super::Message;
use super::docs::spans::{byte_range, offset_of, position_of};
use crate::code;
use crate::theme::{self, MONO, tok, SEMIBOLD, SOFT, resolve, ts};
use super::App;
use super::menus::{self, MenuId};
use crate::widgets::controls::{action, round_in, tick_row, well};
use crate::widgets::scroll::scroll;
use iced::widget::{Space, button, column, container, rich_text, row, scrollable, span, text, text_editor, text_input};
use iced::{Alignment, Element, Fill, Padding};
use jiff::civil::Date;
use iced::widget::text_editor::{Action, Cursor, Edit};
use kanban_core::markdown::{self, Kind};
use kanban_core::model::{Board, Card, Entry, EntryKind, PALETTE};
use kanban_core::ops::{CardPatch, Op};
use std::collections::HashSet;

pub struct State {
    pub card_id: String,
    pub original: Card,
    pub draft: Card,
    pub description: text_editor::Content,
    pub due_text: String,
    pub new_comment: text_editor::Content,
    /// Long snippets in comments that were opened: (comment id, which part).
    pub open_code: HashSet<(String, usize)>,
    pub new_check: String,
    /// "+ New…" field open for a kind of entry, with its text.
    pub inline_new: Option<(EntryKind, String)>,
    /// Newest first: (text, when).
    pub history: Vec<(String, String)>,
    /// The board's doc pages, for "Linked doc".
    pub pages: Vec<String>,
}

const NO_PAGE: &str = "No page";
pub const COMMENT_ID: &str = "new-comment";

#[derive(Debug, Clone)]
pub enum Msg {
    Title(String),
    Description(text_editor::Action),
    SetType(Option<String>),
    SetPriority(Option<String>),
    ToggleTag(String),
    SetColor(Option<String>),
    SetLinkedDoc(Option<String>),
    Due(String),
    CheckToggle(usize),
    CheckText(usize, String),
    CheckAdd,
    CheckRemove(usize),
    NewCheck(String),
    NewComment(text_editor::Action),
    /// Enter: posts, or adds a line while a code fence is open.
    CommentEnter,
    /// The `</>` button: the selection (or an empty line to type on) becomes code.
    CommentFence,
    CopyCode(String),
    ShowCode(String, usize),
    PostComment,
    StartNewEntry(EntryKind),
    NewEntryName(String),
    CommitNewEntry,
    Save,
    Cancel,
    Archive,
    Delete,
}

impl State {
    pub fn new(card: &Card, history: Vec<(String, String)>) -> State {
        State {
            card_id: card.id.clone(),
            original: card.clone(),
            draft: card.clone(),
            description: text_editor::Content::with_text(&card.description),
            due_text: card.due.map(|d| d.to_string()).unwrap_or_default(),
            new_comment: text_editor::Content::new(),
            open_code: HashSet::new(),
            new_check: String::new(),
            inline_new: None,
            history,
            pages: Vec::new(),
        }
    }

    /// The typed due date: `Ok(None)` when empty, `Err` when it isn't `YYYY-MM-DD`.
    pub fn due(&self) -> Result<Option<Date>, ()> {
        let t = self.due_text.trim();
        if t.is_empty() {
            return Ok(None);
        }
        t.parse::<Date>().map(Some).map_err(|_| ())
    }

    pub fn can_save(&self) -> bool {
        self.due().is_ok() && !self.draft.title.trim().is_empty()
    }

    /// The draft with the text fields folded in.
    pub fn finished(&self) -> Card {
        let mut c = self.draft.clone();
        c.title = c.title.trim().to_string();
        c.description = self.description.text().trim_end().to_string();
        c.due = self.due().ok().flatten();
        c
    }

    /// The comment being written, the caret in it, and the selected bytes.
    pub fn comment(&self) -> (String, usize, Option<std::ops::Range<usize>>) {
        let text = self.new_comment.text().replace("\r\n", "\n");
        let cursor = self.new_comment.cursor();
        let (at, sel) = (offset_of(&text, cursor.position), byte_range(&text, cursor));
        (text, at, sel)
    }

    /// Typing in the new comment; several pasted lines become a snippet.
    pub fn comment_action(&mut self, mut a: Action) {
        if let Action::Edit(Edit::Paste(s)) = &a {
            let pasted = code::newlines(s);
            let lines = pasted.trim_end_matches('\n');
            if lines.contains('\n') {
                let (text, at, sel) = self.comment();
                let sel = sel.unwrap_or(at..at);
                if !markdown::fence_open(&text[..sel.start]) {
                    return self.put_code(lines);
                }
                let (text, end) = markdown::paste_into_fence(&text, sel, lines);
                self.new_comment = text_editor::Content::with_text(&text);
                self.new_comment.move_to(Cursor { position: position_of(&text, end), selection: None });
                return;
            }
            a = Action::Edit(Edit::Paste(pasted.into()));
        }
        self.new_comment.perform(a);
    }

    pub fn comment_fence(&mut self) {
        let (text, at, sel) = self.comment();
        let sel = sel.unwrap_or(at..at);
        if !markdown::fence_open(&text[..sel.start]) {
            self.put_code(&text[sel]);
        }
    }

    /// Replaces the selection with `code` in a fence on lines of its own. Without code, the caret
    /// goes inside; otherwise on the line after.
    fn put_code(&mut self, code: &str) {
        let (text, at, sel) = self.comment();
        let sel = sel.unwrap_or(at..at);
        let lead = if sel.start == 0 || text[..sel.start].ends_with('\n') { "" } else { "\n" };
        let trail = if text[sel.end..].starts_with('\n') { "" } else { "\n" };
        let code = code.trim_matches('\n');
        let fenced = if code.is_empty() {
            "```\n\n```".to_string()
        } else {
            markdown::render(&Kind::Code { lang: code::detect(code).tag().into(), file: None }, code, &[])
        };
        self.new_comment.perform(Action::Edit(Edit::Paste(format!("{lead}{fenced}{trail}").into())));
        if code.is_empty() {
            let (text, ..) = self.comment();
            let inside = sel.start + lead.len() + "```\n".len();
            self.new_comment.move_to(Cursor { position: position_of(&text, inside), selection: None });
        }
    }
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

fn comment_view<'a>(s: &State, id: &str, comment: &str) -> Element<'a, Message> {
    let mut col = column![].spacing(6);
    for (n, p) in parts(comment).into_iter().enumerate() {
        col = col.push(match p {
            Part::Prose(t) => {
                let spans: Vec<text::Span<'a, ()>> = inline_code(&t)
                    .into_iter()
                    .map(|(t, code)| if code { span(t.to_string()).font(MONO).color(resolve("orange")) } else { span(t.to_string()) })
                    .collect();
                Element::from(rich_text(spans).size(ts(13.0)))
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

fn comment_style(_: &iced::Theme, _: text_editor::Status) -> text_editor::Style {
    let t = tok();
    text_editor::Style { background: iced::Color::TRANSPARENT.into(), border: Default::default(), placeholder: t.muted, value: t.text, selection: theme::alpha(t.accent, 0.4) }
}

/// Enter posts; Shift+Enter adds a line.
fn comment_key(k: text_editor::KeyPress) -> Option<text_editor::Binding<Message>> {
    use iced::keyboard::{Key, key::Named};
    if !matches!(k.status, text_editor::Status::Focused { .. }) {
        return None;
    }
    if k.key == Key::Named(Named::Enter) {
        return Some(if k.modifiers.shift() { text_editor::Binding::Enter } else { text_editor::Binding::Custom(card_msg(Msg::CommentEnter)) });
    }
    text_editor::Binding::from_key_press(k)
}

/// One `UpdateCard` holding only the fields that differ, so undo refuses only on real conflicts.
pub fn save_ops(original: &Card, draft: &Card) -> Option<Op> {
    fn diff<T: PartialEq + Clone>(a: &T, b: &T) -> Option<T> {
        (a != b).then(|| b.clone())
    }
    let patch = CardPatch {
        title: diff(&original.title, &draft.title),
        description: diff(&original.description, &draft.description),
        card_type: diff(&original.card_type, &draft.card_type),
        priority: diff(&original.priority, &draft.priority),
        color: diff(&original.color, &draft.color),
        linked_doc: diff(&original.linked_doc, &draft.linked_doc),
        tags: diff(&original.tags, &draft.tags),
        due: diff(&original.due, &draft.due),
        checklist: diff(&original.checklist, &draft.checklist),
    };
    (patch != CardPatch::default()).then(|| Op::UpdateCard { card_id: original.id.clone(), patch })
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

fn linked_doc<'a>(app: &'a App, s: &'a State) -> Element<'a, Message> {
    menus::dropdown(app, MenuId::LinkedDoc, s.draft.linked_doc.clone().unwrap_or_else(|| NO_PAGE.into()), "file-text", tok().accent, 280)
}

fn label(t: &str) -> Element<'_, Message> {
    text(t).size(ts(11.0)).font(SEMIBOLD).color(tok().muted).into()
}

/// A selectable chip (type, priority, tag).
fn chip<'a>(name: &'a str, color: &str, on: bool, msg: Msg) -> Element<'a, Message> {
    button(text(name).size(ts(12.0))).padding([7, 12]).style(theme::choice(resolve(color), on)).on_press(card_msg(msg)).into()
}

fn entry_row<'a>(s: &'a State, kind: EntryKind, list: &'a [Entry], selected: &dyn Fn(&str) -> bool, pick: &dyn Fn(&Entry) -> Msg, none: Option<Msg>) -> Element<'a, Message> {
    let mut r = row![].spacing(6).align_y(Alignment::Center);
    if let Some(none) = none {
        r = r.push(chip("None", "slate", list.iter().all(|e| !selected(&e.id)), none));
    }
    for e in list {
        r = r.push(chip(&e.name, &e.color, selected(&e.id), pick(e)));
    }
    r = r.push(match &s.inline_new {
        Some((k, value)) if *k == kind => well(text_input("Name, then Enter", value)
            .on_input(|v| card_msg(Msg::NewEntryName(v)))
            .on_submit(card_msg(Msg::CommitNewEntry))
            .size(ts(12.0))
            .padding([3, 8])
            .width(140)
            .style(theme::text_input_style), false),
        _ => Element::from(button(text("+ New…").size(ts(12.0))).padding([3, 10]).style(theme::button_ghost).on_press(card_msg(Msg::StartNewEntry(kind)))),
    });
    r.wrap().into()
}

pub fn view<'a>(app: &'a App, s: &'a State, b: &'a Board, card: Option<&'a Card>) -> Element<'a, Message> {
    let st = &b.settings;
    let d = &s.draft;

    let title = well(text_input("Card title", &d.title).on_input(|v| card_msg(Msg::Title(v))).size(ts(18.0)).padding([8, 14]).style(theme::text_input_style), false);
    let close = round_in("x", SOFT, 30.0, Some(card_msg(Msg::Cancel)));

    let ty = entry_row(s, EntryKind::Type, &st.types, &|id| d.card_type.as_deref() == Some(id), &|e| Msg::SetType(Some(e.id.clone())), Some(Msg::SetType(None)));
    let pri = entry_row(s, EntryKind::Priority, &st.priorities, &|id| d.priority.as_deref() == Some(id), &|e| Msg::SetPriority(Some(e.id.clone())), Some(Msg::SetPriority(None)));
    let tags = entry_row(s, EntryKind::Tag, &st.tags, &|id| d.tags.iter().any(|t| t == id), &|e| Msg::ToggleTag(e.id.clone()), None);

    let mut due = row![well(text_input("YYYY-MM-DD", &s.due_text).on_input(|v| card_msg(Msg::Due(v))).size(ts(13.0)).padding([8, 12]).width(130).style(theme::text_input_style), false)]
        .spacing(10)
        .align_y(Alignment::Center);
    if s.due().is_err() {
        due = due.push(text("Use YYYY-MM-DD").size(ts(12.0)).color(resolve("red")));
    }

    let mut colors = row![chip("None", "slate", d.color.is_none(), Msg::SetColor(None))].spacing(6).align_y(Alignment::Center);
    for name in PALETTE {
        let on = d.color.as_deref() == Some(name);
        colors = colors.push(
            button(Space::new().width(14).height(14))
                .padding(0)
                .style(theme::swatch(resolve(name), on))
                .on_press(card_msg(Msg::SetColor(Some(name.to_string())))),
        );
    }
    if let Some(c) = d.color.as_deref().filter(|c| c.starts_with('#')) {
        colors = colors.push(container(Space::new().width(14).height(14)).style(theme::fill(resolve(c), 7.0)));
    }
    let more = button(text("More…").size(ts(12.0))).padding([3, 10]).style(theme::button_ghost).on_press(Message::OpenPicker(super::PickTarget::Card(s.card_id.clone())));
    colors = colors.push(more);

    let fields = column![
        label("TYPE"), ty,
        label("PRIORITY"), pri,
        label("TAGS"), tags,
        row![column![label("DUE"), due].spacing(6), column![label("COLOR"), colors.wrap()].spacing(6).width(Fill)].spacing(24),
        column![label("LINKED DOC"), linked_doc(app, s)].spacing(6),
    ]
    .spacing(8);

    let desc = text_editor(&s.description)
        .on_action(|a| card_msg(Msg::Description(a)))
        .placeholder("Notes, links, steps…")
        .height(120)
        .padding(10)
        .size(ts(13.0));

    let mut checks = column![].spacing(4);
    for (i, item) in d.checklist.iter().enumerate() {
        let line = row![
            well(text_input("", &item.text).on_input(move |v| card_msg(Msg::CheckText(i, v))).size(ts(13.0)).padding([6, 10]).style(theme::text_input_style), false),
            round_in("x", tok().muted, 24.0, Some(card_msg(Msg::CheckRemove(i)))),
        ]
        .spacing(8)
        .align_y(Alignment::Center);
        checks = checks.push(tick_row(item.done, line, card_msg(Msg::CheckToggle(i))));
    }
    checks = checks.push(
        well(text_input("Add an item, then Enter", &s.new_check)
            .on_input(|v| card_msg(Msg::NewCheck(v)))
            .on_submit(card_msg(Msg::CheckAdd))
            .size(ts(13.0))
            .padding([8, 12])
            .style(theme::text_input_style), false),
    );

    let mut comments = column![].spacing(8);
    for c in card.map(|c| c.comments.as_slice()).unwrap_or_default() {
        let who = match c.author {
            kanban_core::model::Author::User => "You",
            kanban_core::model::Author::Claude => "Claude",
        };
        comments = comments.push(column![text(format!("{who} · {}", ago(c.at))).size(ts(11.0)).color(tok().muted), comment_view(s, &c.id, &c.text)].spacing(2));
    }
    let has_text = !s.new_comment.text().trim().is_empty();
    let composer = row![
        well(text_editor(&s.new_comment)
            .id(COMMENT_ID)
            .placeholder("Write a comment… (Shift+Enter for a new line)")
            .on_action(|a| card_msg(Msg::NewComment(a)))
            .key_binding(comment_key)
            .size(ts(13.0))
            .padding([9, 12])
            .max_height(160)
            .style(comment_style), false),
        button(text("</>").font(MONO).size(ts(12.0))).style(theme::button_ghost).padding([6, 8]).on_press(card_msg(Msg::CommentFence)),
        action("send", "Post").main().done("Posted").on_press_maybe(has_text.then(|| card_msg(Msg::PostComment))),
    ]
    .spacing(8)
    .align_y(Alignment::End);

    let mut history = column![].spacing(3);
    for (t, when) in &s.history {
        history = history.push(row![text(t).size(ts(12.0)).color(SOFT).width(Fill), text(when).size(ts(11.0)).color(tok().muted)].spacing(8));
    }
    if s.history.is_empty() {
        history = history.push(text("No changes yet").size(ts(12.0)).color(tok().muted));
    }

    let actions = row![
        action("archive", "Archive").done("Archived").on_press(card_msg(Msg::Archive)),
        action("trash-2", "Delete").danger().done("Deleted").on_press(card_msg(Msg::Delete)),
        Space::new().width(Fill),
        action("x", "Cancel").done("Cancel").on_press(card_msg(Msg::Cancel)),
        action("check", "Save").main().done("Saved").on_press_maybe(s.can_save().then(|| card_msg(Msg::Save))),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    let body = column![
        row![title, close].spacing(8).align_y(Alignment::Center),
        fields,
        column![label("DESCRIPTION"), desc].spacing(6),
        column![label("CHECKLIST"), checks].spacing(6),
        column![label("COMMENTS"), comments, composer].spacing(8),
        column![label("HISTORY"), history].spacing(6),
    ]
    .spacing(18)
    .padding(Padding::new(22.0).right(30));

    column![scroll(scrollable(body).auto_scroll(true).height(Fill)), container(actions).padding([12, 22])].into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::tests::{add_card, board, test_app};
    use crate::app::{Message, Modal};
    use kanban_core::model::{ChecklistItem, EntryKind};

    fn sample_card() -> Card {
        let mut c = Card::new("T", jiff::Timestamp::now());
        c.checklist = vec![ChecklistItem { text: "x".into(), done: false }];
        c.due = Some(jiff::civil::date(2026, 12, 20));
        c
    }

    fn editor(app: &crate::app::App) -> &State {
        match &app.modal {
            Modal::CardEditor(s) => s,
            _ => panic!("card editor not open"),
        }
    }

    #[test]
    fn save_ops_only_changed_fields() {
        let a = sample_card();
        let mut b = a.clone();
        b.title = "T2".into();
        let Some(Op::UpdateCard { patch, .. }) = save_ops(&a, &b) else { panic!() };
        assert_eq!(patch.title.as_deref(), Some("T2"));
        assert!(patch.checklist.is_none() && patch.tags.is_none() && patch.due.is_none() && patch.description.is_none());
        assert!(save_ops(&a, &a.clone()).is_none());
    }

    #[test]
    fn clearing_due_is_some_none() {
        let a = sample_card();
        let mut b = a.clone();
        b.due = None;
        let Some(Op::UpdateCard { patch, .. }) = save_ops(&a, &b) else { panic!() };
        assert_eq!(patch.due, Some(None));
    }

    #[test]
    fn invalid_due_blocks_save() {
        let mut s = State::new(&sample_card(), Vec::new());
        s.due_text = "2026-13-40".into();
        assert!(!s.can_save());
        s.due_text = "".into();
        assert!(s.can_save());
        s.due_text = "2026-12-24".into();
        assert!(s.can_save());
        s.draft.title = "   ".into();
        assert!(!s.can_save());
    }

    #[test]
    fn edit_and_save_updates_card() {
        let (_d, mut app) = test_app();
        let id = add_card(&mut app, 0, "a");
        app.open_card(id.clone());
        let _ = app.update(Message::Card(Msg::Title("Renamed".into())));
        let _ = app.update(Message::Card(Msg::Due("2026-12-24".into())));
        let _ = app.update(Message::Card(Msg::NewCheck("step".into())));
        let _ = app.update(Message::Card(Msg::CheckAdd));
        let _ = app.update(Message::Card(Msg::Save));
        let c = &board(&app).columns[0].cards[0];
        assert_eq!(c.title, "Renamed");
        assert_eq!(c.due, Some(jiff::civil::date(2026, 12, 24)));
        assert_eq!(c.checklist.len(), 1);
        assert!(matches!(app.modal, Modal::None));
        let _ = app.update(Message::Key(crate::app::keys::Action::Undo));
        assert_eq!(board(&app).columns[0].cards[0].title, "a");
    }

    #[test]
    fn post_comment_is_immediate_and_undoable() {
        let (_d, mut app) = test_app();
        let id = add_card(&mut app, 0, "a");
        app.open_card(id);
        type_comment(&mut app, "hi");
        let _ = app.update(Message::Card(Msg::PostComment));
        assert_eq!(board(&app).columns[0].cards[0].comments.len(), 1);
        assert!(app.toasts.items.last().unwrap().undo.is_some());
        assert_eq!(editor(&app).new_comment.text().trim(), "");
        assert!(!editor(&app).history.is_empty());
    }

    #[test]
    fn inline_new_type_is_added_and_selected() {
        let (_d, mut app) = test_app();
        let id = add_card(&mut app, 0, "a");
        app.open_card(id);
        let _ = app.update(Message::Card(Msg::StartNewEntry(EntryKind::Type)));
        let _ = app.update(Message::Card(Msg::NewEntryName("Spike".into())));
        let _ = app.update(Message::Card(Msg::CommitNewEntry));
        let spike = board(&app).settings.types.iter().find(|e| e.name == "Spike").expect("added").id.clone();
        assert_eq!(editor(&app).draft.card_type.as_deref(), Some(spike.as_str()));
        let _ = app.update(Message::Card(Msg::Save));
        assert_eq!(board(&app).columns[0].cards[0].card_type.as_deref(), Some(spike.as_str()));
    }

    #[test]
    fn cancel_discards_draft() {
        let (_d, mut app) = test_app();
        let id = add_card(&mut app, 0, "a");
        app.open_card(id);
        let _ = app.update(Message::Card(Msg::Title("Changed".into())));
        let _ = app.update(Message::Key(crate::app::keys::Action::Escape));
        assert_eq!(board(&app).columns[0].cards[0].title, "a");
        assert!(matches!(app.modal, Modal::None));
    }

    #[test]
    fn card_editor_sets_linked_doc() {
        let (_d, mut app) = test_app();
        app.run_op(Op::WriteDoc { title: "Guide".into(), text: Some("x".into()) }).unwrap();
        let id = add_card(&mut app, 0, "a");
        app.open_card(id.clone());
        let Modal::CardEditor(s) = &app.modal else { panic!() };
        assert_eq!(s.pages, vec!["Guide".to_string()]);
        let _ = app.update(Message::Card(Msg::SetLinkedDoc(Some("Guide".into()))));
        let _ = app.update(Message::Card(Msg::Save));
        assert_eq!(app.card(&id).unwrap().linked_doc.as_deref(), Some("Guide"));
        app.open_card(id.clone());
        let _ = app.update(Message::Card(Msg::SetLinkedDoc(None)));
        let _ = app.update(Message::Card(Msg::Save));
        assert_eq!(app.card(&id).unwrap().linked_doc, None);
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
    fn archive_from_editor_closes_with_undo() {
        let (_d, mut app) = test_app();
        let id = add_card(&mut app, 0, "a");
        app.open_card(id);
        let _ = app.update(Message::Card(Msg::Archive));
        assert!(board(&app).columns[0].cards.is_empty());
        assert!(matches!(app.modal, Modal::None));
        let _ = app.update(Message::Key(crate::app::keys::Action::Undo));
        assert_eq!(board(&app).columns[0].cards.len(), 1);
    }

    #[test]
    fn enter_and_click_open_editor() {
        let (_d, mut app) = test_app();
        let id = add_card(&mut app, 0, "a");
        app.selected = Some(id.clone());
        let _ = app.update(Message::Key(crate::app::keys::Action::Edit));
        assert_eq!(editor(&app).card_id, id);
        let _ = app.update(Message::CloseModal);
        let item = crate::app::drag::Item::Card { id: id.clone(), from_col: 0, from_idx: 0 };
        let _ = app.update(Message::Drag(crate::app::drag::Event::Press(item)));
        let _ = app.update(Message::Drag(crate::app::drag::Event::Release));
        assert_eq!(editor(&app).card_id, id);
        let _ = app.view();
    }

    fn type_comment(app: &mut crate::app::App, s: &str) {
        for c in s.chars() {
            let _ = app.update(Message::Card(Msg::NewComment(Action::Edit(Edit::Insert(c)))));
        }
    }

    fn paste_comment(app: &mut crate::app::App, s: &str) {
        let _ = app.update(Message::Card(Msg::NewComment(Action::Edit(Edit::Paste(s.to_string().into())))));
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
        let (_d, mut app) = test_app();
        let id = add_card(&mut app, 0, "a");
        app.open_card(id.clone());
        type_comment(&mut app, "```"); // a test helper: one Insert per character
        let _ = app.update(Message::Card(Msg::CommentEnter));
        assert!(app.card(&id).unwrap().comments.is_empty(), "the fence is still open");
        type_comment(&mut app, "ls");
        let _ = app.update(Message::Card(Msg::CommentEnter));
        type_comment(&mut app, "```");
        let _ = app.update(Message::Card(Msg::CommentEnter));
        assert_eq!(app.card(&id).unwrap().comments[0].text, "```\nls\n```");
        assert_eq!(editor(&app).new_comment.text().trim(), "");
    }

    #[test]
    fn pasted_code_with_fences_stays_one_snippet() {
        let (_d, mut app) = test_app();
        let id = add_card(&mut app, 0, "a");
        app.open_card(id.clone());
        type_comment(&mut app, "see ");
        paste_comment(&mut app, "# Readme\r\n```\r\nls\r\n```\r\n");
        let _ = app.update(Message::Card(Msg::PostComment));
        let posted = parts(&app.card(&id).unwrap().comments[0].text);
        assert_eq!(posted.len(), 2);
        assert_eq!(posted[0], Part::Prose("see".into()));
        assert!(matches!(&posted[1], Part::Code { text, .. } if text == "# Readme\n```\nls\n```"));
    }

    #[test]
    fn code_button_wraps_the_selection() {
        let (_d, mut app) = test_app();
        let id = add_card(&mut app, 0, "a");
        app.open_card(id);
        type_comment(&mut app, "git status");
        let _ = app.update(Message::Card(Msg::NewComment(Action::SelectAll)));
        let _ = app.update(Message::Card(Msg::CommentFence));
        assert_eq!(parts(&editor(&app).new_comment.text()), vec![Part::Code { lang: "git".into(), file: None, text: "git status".into() }]);
    }

    #[test]
    fn code_button_opens_an_empty_fence_to_type_in() {
        let (_d, mut app) = test_app();
        let id = add_card(&mut app, 0, "a");
        app.open_card(id.clone());
        type_comment(&mut app, "see");
        let _ = app.update(Message::Card(Msg::CommentFence));
        type_comment(&mut app, "ls");
        let _ = app.update(Message::Card(Msg::PostComment));
        assert_eq!(app.card(&id).unwrap().comments[0].text, "see\n```\nls\n```");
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
        let (_d, mut app) = test_app();
        let id = add_card(&mut app, 0, "a");
        app.open_card(id.clone());
        type_comment(&mut app, "see");
        let _ = app.update(Message::Card(Msg::CommentFence));
        paste_comment(&mut app, "# Readme\n```\nls\n```\nend");
        type_comment(&mut app, "!");
        let _ = app.update(Message::Card(Msg::PostComment));
        let code = Part::Code { lang: String::new(), file: None, text: "# Readme\n```\nls\n```\nend!".into() };
        assert_eq!(parts(&app.card(&id).unwrap().comments[0].text), vec![Part::Prose("see".into()), code]);
    }

    /// Finding: iced breaks lines at characters we don't, so the caret could land inside a letter.
    #[test]
    fn odd_line_breaks_in_a_comment_never_crash() {
        for brk in ["\r", "\r\r\n", "\u{2029}", "\u{85}"] {
            let (_d, mut app) = test_app();
            let id = add_card(&mut app, 0, "a");
            app.open_card(id);
            paste_comment(&mut app, &format!("10%{brk}20%\nééé"));
            for m in [iced::widget::text_editor::Motion::DocumentStart, iced::widget::text_editor::Motion::Down, iced::widget::text_editor::Motion::End] {
                let _ = app.update(Message::Card(Msg::NewComment(Action::Move(m))));
            }
            let _ = app.update(Message::Card(Msg::CommentFence));
            let _ = app.update(Message::Card(Msg::CommentEnter));
            assert!(!editor(&app).new_comment.text().contains('\r'), "{brk:?}");
        }
    }

    /// Finding: a stray click or a failed post must not throw away a written comment.
    #[test]
    fn unposted_comment_survives_a_stray_click_and_a_failed_post() {
        let (_d, mut app) = test_app();
        let id = add_card(&mut app, 0, "a");
        app.open_card(id.clone());
        type_comment(&mut app, "long text");
        let _ = app.update(Message::CloseModal);
        assert_eq!(editor(&app).new_comment.text().trim(), "long text");
        let claude = kanban_core::store::Store::open(app.store.data_dir().to_path_buf(), kanban_core::model::Author::Claude).unwrap();
        claude.execute(&app.current.clone().unwrap(), Op::ArchiveCard { card_id: id }).unwrap();
        let _ = app.update(Message::Card(Msg::PostComment));
        assert_eq!(editor(&app).new_comment.text().trim(), "long text");
    }
}
