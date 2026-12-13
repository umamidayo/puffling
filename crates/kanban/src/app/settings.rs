//! Board settings: the priorities, types and tags of a board, and presets.
use super::drag::{Event as DragEvent, Item, Target};
use super::{App, ColorTarget, IconTarget, Message};
use crate::icons;
use crate::theme::{self, tok, SEMIBOLD, SOFT, resolve, ts};
use iced::widget::{Space, button, column, container, mouse_area, row, scrollable, text, text_input};
use iced::{Alignment, Element, Fill, mouse};
use kanban_core::model::{Board, Entry, EntryKind};
use kanban_core::presets::Preset;

pub const ROW_H: f32 = 36.0;

#[derive(Debug, Clone, PartialEq)]
pub struct State {
    pub tab: EntryKind,
    pub new_name: String,
    /// (entry id, text) while a name is being edited.
    pub renaming: Option<(String, String)>,
    /// An entry in use, waiting for "Remove it from them?".
    pub confirm_delete: Option<String>,
    pub confirm_preset: Option<Preset>,
    pub error: Option<String>,
}

#[derive(Debug, Clone)]
pub enum Msg {
    Tab(EntryKind),
    NewName(String),
    Add,
    StartRename(String),
    RenameText(String),
    CommitRename,
    Delete(String),
    ConfirmDelete,
    CancelDelete,
    Preset(Preset),
    ConfirmPreset,
    CancelPreset,
    Close,
}

impl State {
    pub fn new(tab: EntryKind) -> State {
        State { tab, new_name: String::new(), renaming: None, confirm_delete: None, confirm_preset: None, error: None }
    }
}

/// Cards on the board that use the entry.
pub fn usage(board: &Board, kind: EntryKind, id: &str) -> usize {
    let uses = |c: &kanban_core::model::Card| match kind {
        EntryKind::Type => c.card_type.as_deref() == Some(id),
        EntryKind::Priority => c.priority.as_deref() == Some(id),
        EntryKind::Tag => c.tags.iter().any(|t| t == id),
    };
    board.columns.iter().flat_map(|c| &c.cards).filter(|c| uses(c)).count()
}

/// Whether another entry of the list already has this name (any case).
pub fn name_taken(list: &[Entry], name: &str, except: Option<&str>) -> bool {
    list.iter().any(|e| Some(e.id.as_str()) != except && e.name.eq_ignore_ascii_case(name))
}

/// WIP limit text: empty clears it; otherwise a whole number of at least 1.
pub fn parse_wip(s: &str) -> Result<Option<u32>, ()> {
    match s.trim() {
        "" => Ok(None),
        t => t.parse::<u32>().ok().filter(|n| *n > 0).map(Some).ok_or(()),
    }
}

fn plural(kind: EntryKind) -> &'static str {
    match kind {
        EntryKind::Type => "Types",
        EntryKind::Priority => "Priorities",
        EntryKind::Tag => "Tags",
    }
}

fn msg(m: Msg) -> Message {
    Message::Settings(m)
}

fn cards(n: usize) -> String {
    if n == 1 { "1 card".into() } else { format!("{n} cards") }
}

fn entry_row<'a>(app: &'a App, s: &'a State, b: &'a Board, i: usize, e: &'a Entry) -> Element<'a, Message> {
    let kind = s.tab;
    let color = resolve(&e.color);
    let handle = mouse_area(container(icons::ui("grip-vertical", 14.0, tok().muted)).padding(4))
        .on_press(Message::Drag(DragEvent::Press(Item::Entry { id: e.id.clone(), from_idx: i })))
        .on_release(Message::Drag(DragEvent::Release))
        .interaction(mouse::Interaction::Grab);
    let swatch = button(Space::new().width(14).height(14))
        .padding(0)
        .style(theme::swatch(color, false))
        .on_press(Message::OpenColorPicker(ColorTarget::Entry(kind, e.id.clone())));
    let mut r = row![handle, swatch].spacing(10).align_y(Alignment::Center);
    if kind == EntryKind::Type {
        let icon = icons::view(e.icon.as_deref(), app.store.data_dir(), 15.0, color).unwrap_or_else(|| icons::ui("image-plus", 15.0, tok().muted));
        r = r.push(button(icon).padding(3).style(theme::button_ghost).on_press(Message::OpenIconPicker(IconTarget::Entry(kind, e.id.clone()))));
    }
    let name: Element<'a, Message> = match &s.renaming {
        Some((id, value)) if *id == e.id => text_input("Name", value)
            .on_input(|v| msg(Msg::RenameText(v)))
            .on_submit(msg(Msg::CommitRename))
            .id(super::board_view::EDIT_ID)
            .size(ts(13.0))
            .padding([3, 6])
            .style(theme::text_input_style)
            .into(),
        _ => button(text(&e.name).size(ts(13.0))).padding([3, 6]).style(theme::button_ghost).on_press(msg(Msg::StartRename(e.id.clone()))).into(),
    };
    let n = usage(b, kind, &e.id);
    r = r.push(container(name).width(Fill));
    r = r.push(text(if n == 0 { "unused".into() } else { format!("used by {}", cards(n)) }).size(ts(12.0)).color(tok().muted));
    r = r.push(button(icons::ui("trash-2", 13.0, tok().muted)).padding(4).style(theme::button_ghost).on_press(msg(Msg::Delete(e.id.clone()))));
    let mut area = mouse_area(container(r).height(ROW_H).align_y(Alignment::Center)).on_release(Message::Drag(DragEvent::Release));
    if app.drag.is_dragging() {
        area = area.on_move(move |p| Message::Drag(DragEvent::HoverEntry { idx: i, y: p.y, height: ROW_H }));
    }
    let mut c = column![area];
    if s.confirm_delete.as_deref() == Some(e.id.as_str()) {
        c = c.push(
            container(
                row![
                    text(format!("“{}” is used by {}. Remove it from them?", e.name, cards(n))).size(ts(12.0)).width(Fill),
                    button(text("Remove").size(ts(12.0)).color(resolve("red"))).style(theme::button_ghost).on_press(msg(Msg::ConfirmDelete)),
                    button(text("Keep").size(ts(12.0))).style(theme::button_ghost).on_press(msg(Msg::CancelDelete)),
                ]
                .spacing(6)
                .align_y(Alignment::Center),
            )
            .padding([4, 10])
            .style(theme::toast(true)),
        );
    }
    c.into()
}

/// An accent line where a dragged entry would land.
fn drop_line<'a>() -> Element<'a, Message> {
    container(Space::new().height(2).width(Fill)).style(theme::fill(tok().accent, 1.0)).into()
}

pub fn view<'a>(app: &'a App, s: &'a State, b: &'a Board) -> Element<'a, Message> {
    let mut tabs = row![].spacing(8).align_y(Alignment::Center);
    for k in [EntryKind::Type, EntryKind::Priority, EntryKind::Tag] {
        tabs = tabs.push(button(text(plural(k)).size(ts(13.0))).padding([4, 12]).style(theme::chip(tok().accent, s.tab == k)).on_press(msg(Msg::Tab(k))));
    }
    let head = row![
        text("Board settings").size(ts(16.0)).font(SEMIBOLD).width(Fill),
        button(icons::ui("x", 16.0, SOFT)).style(theme::button_ghost).padding(6).on_press(msg(Msg::Close)),
    ]
    .align_y(Alignment::Center);

    let list = b.settings.list(s.tab);
    let line_at = match (app.drag.item(), app.effective_target()) {
        (Some(Item::Entry { .. }), Some(Target::EntrySlot(slot))) => Some(slot),
        _ => None,
    };
    let mut rows = column![];
    for (i, e) in list.iter().enumerate() {
        if line_at == Some(i) {
            rows = rows.push(drop_line());
        }
        rows = rows.push(entry_row(app, s, b, i, e));
    }
    if line_at == Some(list.len()) {
        rows = rows.push(drop_line());
    }

    let mut add = row![
        text_input("Add one, then Enter", &s.new_name)
            .on_input(|v| msg(Msg::NewName(v)))
            .on_submit(msg(Msg::Add))
            .size(ts(13.0))
            .padding([5, 8])
            .style(theme::text_input_style),
    ]
    .spacing(10)
    .align_y(Alignment::Center);
    if let Some(e) = &s.error {
        add = add.push(text(e).size(ts(12.0)).color(resolve("red")));
    }

    let mut presets = row![text("Start over from a preset").size(ts(12.0)).color(tok().muted).width(Fill)].spacing(6).align_y(Alignment::Center);
    for (p, name) in [(Preset::Software, "Software"), (Preset::Personal, "Personal"), (Preset::Simple, "Simple")] {
        presets = presets.push(button(text(name).size(ts(12.0))).padding([3, 10]).style(theme::chip(tok().accent, s.confirm_preset == Some(p))).on_press(msg(Msg::Preset(p))));
    }
    let mut bottom = column![presets].spacing(8);
    if s.confirm_preset.is_some() {
        bottom = bottom.push(
            container(
                row![
                    text("Replaces all priorities, types and tags. Cards keep their other fields.").size(ts(12.0)).width(Fill),
                    button(text("Replace").size(ts(12.0)).color(resolve("red"))).style(theme::button_ghost).on_press(msg(Msg::ConfirmPreset)),
                    button(text("Keep").size(ts(12.0))).style(theme::button_ghost).on_press(msg(Msg::CancelPreset)),
                ]
                .spacing(6)
                .align_y(Alignment::Center),
            )
            .padding([4, 10])
            .style(theme::toast(true)),
        );
    }

    column![head, tabs, scrollable(rows).auto_scroll(true).height(iced::Length::Shrink), add, bottom].spacing(14).padding(22).width(520).into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::drag::{Event as DragEvent, Item};
    use crate::app::tests::{add_card, board, test_app};
    use crate::app::{App, Message, Modal};
    use kanban_core::model::PALETTE;
    use kanban_core::ops::{CardPatch, Op};

    fn st(app: &App) -> &State {
        match &app.modal {
            Modal::Settings(s) => s,
            _ => panic!("settings not open"),
        }
    }

    fn open(app: &mut App, tab: EntryKind) {
        let _ = app.update(Message::OpenSettings);
        let _ = app.update(Message::Settings(Msg::Tab(tab)));
    }

    fn set_priority(app: &mut App, card: &str, p: &str) {
        app.run_op(Op::UpdateCard { card_id: card.into(), patch: CardPatch { priority: Some(Some(p.into())), ..Default::default() } });
    }

    #[test]
    fn add_entry_uses_next_palette_color_and_refuses_duplicates() {
        let (_d, mut app) = test_app();
        open(&mut app, EntryKind::Tag);
        let n = board(&app).settings.tags.len();
        let _ = app.update(Message::Settings(Msg::NewName("Blocked".into())));
        let _ = app.update(Message::Settings(Msg::Add));
        let tags = &board(&app).settings.tags;
        assert_eq!(tags.len(), n + 1);
        assert_eq!(tags[n].name, "Blocked");
        assert_eq!(tags[n].color, PALETTE[n % PALETTE.len()]);
        assert_eq!(st(&app).new_name, "");
        let _ = app.update(Message::Settings(Msg::NewName("blocked".into())));
        let _ = app.update(Message::Settings(Msg::Add));
        assert_eq!(board(&app).settings.tags.len(), n + 1);
        assert_eq!(st(&app).error.as_deref(), Some("Already exists"));
    }

    #[test]
    fn delete_unused_is_immediate_used_asks() {
        let (_d, mut app) = test_app();
        open(&mut app, EntryKind::Priority);
        let ps = board(&app).settings.priorities.clone();
        let _ = app.update(Message::Settings(Msg::Delete(ps[0].id.clone())));
        assert!(board(&app).settings.priorities.iter().all(|p| p.id != ps[0].id));
        assert!(app.toasts.items.last().unwrap().undo.is_some());
        let card = add_card(&mut app, 0, "a");
        set_priority(&mut app, &card, &ps[1].id);
        let _ = app.update(Message::Settings(Msg::Delete(ps[1].id.clone())));
        assert_eq!(st(&app).confirm_delete.as_deref(), Some(ps[1].id.as_str()));
        assert!(board(&app).settings.priorities.iter().any(|p| p.id == ps[1].id));
        let _ = app.view();
        let _ = app.update(Message::Settings(Msg::ConfirmDelete));
        assert!(board(&app).settings.priorities.iter().all(|p| p.id != ps[1].id));
        assert_eq!(board(&app).columns[0].cards[0].priority, None);
        assert_eq!(st(&app).confirm_delete, None);
    }

    #[test]
    fn preset_needs_confirmation() {
        let (_d, mut app) = test_app();
        open(&mut app, EntryKind::Type);
        let before = board(&app).settings.clone();
        let _ = app.update(Message::Settings(Msg::Preset(Preset::Simple)));
        assert_eq!(board(&app).settings, before);
        let _ = app.view();
        let _ = app.update(Message::Settings(Msg::ConfirmPreset));
        // Presets make fresh ids, so compare what the user sees.
        let shape = |s: &kanban_core::model::Settings| [EntryKind::Type, EntryKind::Priority, EntryKind::Tag].map(|k| s.list(k).iter().map(|e| (e.name.clone(), e.color.clone())).collect::<Vec<_>>());
        assert_eq!(shape(&board(&app).settings), shape(&Preset::Simple.settings()));
        assert_ne!(shape(&before), shape(&Preset::Simple.settings()));
        let _ = app.update(Message::Key(crate::app::keys::Action::Undo));
        assert_eq!(board(&app).settings, before);
    }

    #[test]
    fn usage_counts_cards() {
        let (_d, mut app) = test_app();
        let p = board(&app).settings.priorities[0].id.clone();
        for t in ["a", "b"] {
            let c = add_card(&mut app, 0, t);
            set_priority(&mut app, &c, &p);
        }
        add_card(&mut app, 0, "c");
        assert_eq!(usage(board(&app), EntryKind::Priority, &p), 2);
        assert_eq!(usage(board(&app), EntryKind::Tag, &p), 0);
    }

    #[test]
    fn rename_refuses_duplicates() {
        let (_d, mut app) = test_app();
        open(&mut app, EntryKind::Priority);
        let ps = board(&app).settings.priorities.clone();
        let _ = app.update(Message::Settings(Msg::StartRename(ps[0].id.clone())));
        let _ = app.update(Message::Settings(Msg::RenameText(ps[1].name.to_uppercase())));
        let _ = app.update(Message::Settings(Msg::CommitRename));
        assert_eq!(board(&app).settings.priorities[0].name, ps[0].name);
        assert_eq!(st(&app).error.as_deref(), Some("Already exists"));
        let _ = app.update(Message::Settings(Msg::RenameText("Urgent".into())));
        let _ = app.update(Message::Settings(Msg::CommitRename));
        assert_eq!(board(&app).settings.priorities[0].name, "Urgent");
        assert_eq!(st(&app).renaming, None);
    }

    #[test]
    fn entry_drag_reorders() {
        let (_d, mut app) = test_app();
        open(&mut app, EntryKind::Priority);
        let ids: Vec<String> = board(&app).settings.priorities.iter().map(|e| e.id.clone()).collect();
        assert!(ids.len() >= 3);
        let _ = app.update(Message::Drag(DragEvent::Press(Item::Entry { id: ids[0].clone(), from_idx: 0 })));
        let _ = app.update(Message::Drag(DragEvent::Move(iced::Point::new(0.0, 0.0))));
        let _ = app.update(Message::Drag(DragEvent::Move(iced::Point::new(0.0, 40.0))));
        let _ = app.update(Message::Drag(DragEvent::HoverEntry { idx: 2, y: 30.0, height: 36.0 }));
        let _ = app.view();
        let _ = app.update(Message::Drag(DragEvent::Release));
        let now: Vec<String> = board(&app).settings.priorities.iter().map(|e| e.id.clone()).collect();
        assert_eq!(now[2], ids[0]);
        assert!(matches!(app.modal, Modal::Settings(_)));
    }

    #[test]
    fn archive_all_is_one_undo() {
        let (_d, mut app) = test_app();
        for t in ["a", "b", "c"] {
            add_card(&mut app, 0, t);
        }
        let col = board(&app).columns[0].id.clone();
        let _ = app.update(Message::ArchiveColumn(col));
        assert!(board(&app).columns[0].cards.is_empty());
        let _ = app.update(Message::Key(crate::app::keys::Action::Undo));
        assert_eq!(board(&app).columns[0].cards.len(), 3);
    }

    #[test]
    fn delete_nonempty_column_refused() {
        let (_d, mut app) = test_app();
        add_card(&mut app, 0, "a");
        let (col, n) = (board(&app).columns[0].id.clone(), board(&app).columns.len());
        let _ = app.update(Message::DeleteColumn(col));
        assert_eq!(board(&app).columns.len(), n);
        assert!(app.toasts.items.last().unwrap().error);
        let empty = board(&app).columns[1].id.clone();
        let _ = app.update(Message::DeleteColumn(empty));
        assert_eq!(board(&app).columns.len(), n - 1);
    }

    #[test]
    fn set_wip_limit_and_clear() {
        let (_d, mut app) = test_app();
        let col = board(&app).columns[0].id.clone();
        let _ = app.update(Message::ColumnMenu(Some(col.clone())));
        let _ = app.view();
        let _ = app.update(Message::SetWip(col.clone(), Some(3)));
        assert_eq!(board(&app).columns[0].wip_limit, Some(3));
        let _ = app.update(Message::SetWip(col, None));
        assert_eq!(board(&app).columns[0].wip_limit, None);
    }

    #[test]
    fn wip_text_parses() {
        assert_eq!(parse_wip(""), Ok(None));
        assert_eq!(parse_wip(" 4 "), Ok(Some(4)));
        assert!(parse_wip("0").is_err() && parse_wip("-1").is_err() && parse_wip("x").is_err());
    }
}
