//! The card editor dialog.
use super::Message;
use crate::theme::{self, tok, SEMIBOLD, SOFT, resolve, ts};
use iced::widget::{Space, button, checkbox, column, container, pick_list, row, scrollable, text, text_editor, text_input};
use iced::{Alignment, Element, Fill, Padding};
use jiff::civil::Date;
use kanban_core::model::{Board, Card, Entry, EntryKind, PALETTE};
use kanban_core::ops::{CardPatch, Op};

pub struct State {
    pub card_id: String,
    pub original: Card,
    pub draft: Card,
    pub description: text_editor::Content,
    pub due_text: String,
    pub new_comment: String,
    pub new_check: String,
    /// "+ New…" field open for a kind of entry, with its text.
    pub inline_new: Option<(EntryKind, String)>,
    /// Newest first: (text, when).
    pub history: Vec<(String, String)>,
    /// The board's doc pages, for "Linked doc".
    pub pages: Vec<String>,
}

const NO_PAGE: &str = "No page";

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
    NewComment(String),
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
            new_comment: String::new(),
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

fn linked_doc(s: &State) -> Element<'_, Message> {
    let options: Vec<String> = std::iter::once(NO_PAGE.to_string()).chain(s.pages.iter().cloned()).collect();
    let selected = Some(s.draft.linked_doc.clone().unwrap_or_else(|| NO_PAGE.into()));
    pick_list(options, selected, |p: String| card_msg(Msg::SetLinkedDoc((p != NO_PAGE).then_some(p))))
        .text_size(ts(13.0))
        .padding([5, 8])
        .width(260)
        .into()
}

fn label(t: &str) -> Element<'_, Message> {
    text(t).size(ts(11.0)).font(SEMIBOLD).color(tok().muted).into()
}

/// A selectable chip (type, priority, tag).
fn chip<'a>(name: &'a str, color: &str, on: bool, msg: Msg) -> Element<'a, Message> {
    button(text(name).size(ts(12.0))).padding([3, 10]).style(theme::chip(resolve(color), on)).on_press(card_msg(msg)).into()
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
        Some((k, value)) if *k == kind => text_input("Name, then Enter", value)
            .on_input(|v| card_msg(Msg::NewEntryName(v)))
            .on_submit(card_msg(Msg::CommitNewEntry))
            .size(ts(12.0))
            .padding([3, 8])
            .width(140)
            .style(theme::text_input_style)
            .into(),
        _ => Element::from(button(text("+ New…").size(ts(12.0))).padding([3, 10]).style(theme::button_ghost).on_press(card_msg(Msg::StartNewEntry(kind)))),
    });
    r.wrap().into()
}

pub fn view<'a>(s: &'a State, b: &'a Board, card: Option<&'a Card>) -> Element<'a, Message> {
    let st = &b.settings;
    let d = &s.draft;

    let title = text_input("Card title", &d.title).on_input(|v| card_msg(Msg::Title(v))).size(ts(18.0)).padding([6, 10]).style(theme::text_input_style);
    let close = button(crate::icons::ui("x", 16.0, SOFT)).style(theme::button_ghost).padding(6).on_press(card_msg(Msg::Cancel));

    let ty = entry_row(s, EntryKind::Type, &st.types, &|id| d.card_type.as_deref() == Some(id), &|e| Msg::SetType(Some(e.id.clone())), Some(Msg::SetType(None)));
    let pri = entry_row(s, EntryKind::Priority, &st.priorities, &|id| d.priority.as_deref() == Some(id), &|e| Msg::SetPriority(Some(e.id.clone())), Some(Msg::SetPriority(None)));
    let tags = entry_row(s, EntryKind::Tag, &st.tags, &|id| d.tags.iter().any(|t| t == id), &|e| Msg::ToggleTag(e.id.clone()), None);

    let mut due = row![text_input("YYYY-MM-DD", &s.due_text).on_input(|v| card_msg(Msg::Due(v))).size(ts(13.0)).padding([4, 8]).width(130).style(theme::text_input_style)]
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
    let more = button(text("More…").size(ts(12.0))).padding([3, 10]).style(theme::button_ghost).on_press(Message::OpenColorPicker(super::ColorTarget::Card(s.card_id.clone())));
    colors = colors.push(more);

    let fields = column![
        label("TYPE"), ty,
        label("PRIORITY"), pri,
        label("TAGS"), tags,
        row![column![label("DUE"), due].spacing(6), column![label("COLOR"), colors.wrap()].spacing(6).width(Fill)].spacing(24),
        column![label("LINKED DOC"), linked_doc(s)].spacing(6),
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
        checks = checks.push(
            row![
                checkbox(item.done).on_toggle(move |_| card_msg(Msg::CheckToggle(i))),
                text_input("", &item.text).on_input(move |v| card_msg(Msg::CheckText(i, v))).size(ts(13.0)).padding([3, 6]).style(theme::text_input_style),
                button(crate::icons::ui("x", 12.0, tok().muted)).style(theme::button_ghost).padding(3).on_press(card_msg(Msg::CheckRemove(i))),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        );
    }
    checks = checks.push(
        text_input("Add an item, then Enter", &s.new_check)
            .on_input(|v| card_msg(Msg::NewCheck(v)))
            .on_submit(card_msg(Msg::CheckAdd))
            .size(ts(13.0))
            .padding([4, 8])
            .style(theme::text_input_style),
    );

    let mut comments = column![].spacing(8);
    for c in card.map(|c| c.comments.as_slice()).unwrap_or_default() {
        let who = match c.author {
            kanban_core::model::Author::User => "You",
            kanban_core::model::Author::Claude => "Claude",
        };
        comments = comments.push(column![text(format!("{who} · {}", ago(c.at))).size(ts(11.0)).color(tok().muted), text(&c.text).size(ts(13.0))].spacing(2));
    }
    comments = comments.push(
        row![
            text_input("Write a comment…", &s.new_comment).on_input(|v| card_msg(Msg::NewComment(v))).on_submit(card_msg(Msg::PostComment)).size(ts(13.0)).padding([5, 8]).style(theme::text_input_style),
            button(text("Post").size(ts(13.0))).style(theme::button_primary).padding([5, 12]).on_press_maybe((!s.new_comment.trim().is_empty()).then(|| card_msg(Msg::PostComment))),
        ]
        .spacing(8),
    );

    let mut history = column![].spacing(3);
    for (t, when) in &s.history {
        history = history.push(row![text(t).size(ts(12.0)).color(SOFT).width(Fill), text(when).size(ts(11.0)).color(tok().muted)].spacing(8));
    }
    if s.history.is_empty() {
        history = history.push(text("No changes yet").size(ts(12.0)).color(tok().muted));
    }

    let actions = row![
        button(text("Archive").size(ts(13.0))).style(theme::button_ghost).on_press(card_msg(Msg::Archive)),
        button(text("Delete").size(ts(13.0)).color(resolve("red"))).style(theme::button_ghost).on_press(card_msg(Msg::Delete)),
        Space::new().width(Fill),
        button(text("Cancel").size(ts(13.0))).style(theme::button_ghost).on_press(card_msg(Msg::Cancel)),
        button(text("Save").size(ts(13.0))).style(theme::button_primary).padding([6, 16]).on_press_maybe(s.can_save().then(|| card_msg(Msg::Save))),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    let body = column![
        row![title, close].spacing(8).align_y(Alignment::Center),
        fields,
        column![label("DESCRIPTION"), desc].spacing(6),
        column![label("CHECKLIST"), checks].spacing(6),
        column![label("COMMENTS"), comments].spacing(6),
        column![label("HISTORY"), history].spacing(6),
    ]
    .spacing(18)
    .padding(Padding::new(22.0).right(30));

    column![scrollable(body).height(Fill), container(actions).padding([12, 22])].into()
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
        let _ = app.update(Message::Card(Msg::NewComment("hi".into())));
        let _ = app.update(Message::Card(Msg::PostComment));
        assert_eq!(board(&app).columns[0].cards[0].comments.len(), 1);
        assert!(app.toasts.items.last().unwrap().undo.is_some());
        assert_eq!(editor(&app).new_comment, "");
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
}
