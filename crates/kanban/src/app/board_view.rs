//! The board: top bar, columns and card faces.
use super::{App, Editing, Message};
use crate::icons;
use crate::theme::{self, CARD_WIDTH, MEDIUM, MIDNIGHT, SEMIBOLD, SOFT, mix, resolve};
use iced::widget::{Space, button, column, container, mouse_area, row, scrollable, text, text_input};
use iced::{Alignment, Color, Element, Fill, Padding, mouse};
use jiff::civil::Date;
use kanban_core::model::{Author, Board, Card, CardHeight, CardWidth, ChecklistItem, Column};
use std::path::Path;

pub const EDIT_ID: &str = "inline-edit";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DueState {
    None,
    Normal,
    Soon,
    Overdue,
}

pub fn due_state(due: Option<Date>, today: Date) -> DueState {
    let Some(due) = due else { return DueState::None };
    if due < today {
        DueState::Overdue
    } else if due <= today.saturating_add(jiff::Span::new().days(2)) {
        DueState::Soon
    } else {
        DueState::Normal
    }
}

pub fn checklist_progress(items: &[ChecklistItem]) -> Option<(usize, usize)> {
    (!items.is_empty()).then(|| (items.iter().filter(|i| i.done).count(), items.len()))
}

pub fn excerpt(description: &str, max_lines: usize) -> String {
    let lines: Vec<&str> = description.lines().collect();
    let mut out = lines[..lines.len().min(max_lines)].join("\n");
    if lines.len() > max_lines && max_lines > 0 {
        out.push('…');
    }
    out
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WipState {
    None,
    Under,
    At,
    Over,
}

pub fn wip_state(count: usize, limit: Option<u32>) -> WipState {
    match limit.map(|l| count.cmp(&(l as usize))) {
        None => WipState::None,
        Some(std::cmp::Ordering::Less) => WipState::Under,
        Some(std::cmp::Ordering::Equal) => WipState::At,
        Some(std::cmp::Ordering::Greater) => WipState::Over,
    }
}

pub fn card_width(w: CardWidth) -> f32 {
    CARD_WIDTH[match w {
        CardWidth::S => 0,
        CardWidth::M => 1,
        CardWidth::L => 2,
        CardWidth::Xl => 3,
    }]
}

const COL_PAD: f32 = 10.0;

pub fn view(app: &App) -> Element<'_, Message> {
    let Some(ctx) = &app.ctx else {
        return container(text("No board open").color(MIDNIGHT.muted)).padding(24).into();
    };
    let b = &ctx.board;
    let dir = app.store.data_dir();
    let cw = card_width(b.layout.card_width);

    let mut top = row![].spacing(10).align_y(Alignment::Center);
    if let Some(icon) = icons::view(b.icon.as_deref(), dir, 20.0, MIDNIGHT.text) {
        top = top.push(icon);
    }
    top = top.push(text(&b.name).size(19).font(SEMIBOLD));

    let mut cols = row![].spacing(12);
    for col in &b.columns {
        cols = cols.push(column_view(app, b, col, cw, dir));
    }
    cols = cols.push(add_column(app));

    let board = scrollable(container(cols).padding(Padding::ZERO.bottom(12).right(12)))
        .direction(scrollable::Direction::Both { vertical: Default::default(), horizontal: Default::default() })
        .width(Fill)
        .height(Fill);
    column![top, board].spacing(14).padding(Padding::new(18.0).bottom(0).right(0)).into()
}

fn inline_input<'a>(value: &'a str, placeholder: &'a str) -> Element<'a, Message> {
    text_input(placeholder, value)
        .id(EDIT_ID)
        .on_input(Message::EditChanged)
        .on_submit(Message::CommitEdit)
        .size(13)
        .padding([4, 8])
        .style(theme::text_input_style)
        .into()
}

fn column_view<'a>(app: &'a App, b: &'a Board, col: &'a Column, cw: f32, dir: &'a Path) -> Element<'a, Message> {
    let color = resolve(&col.color);
    let dot = container(Space::new().width(11).height(11)).style(theme::fill(color, 6.0));

    let name: Element<'a, Message> = match &app.editing {
        Editing::ColumnName { column_id, value } if *column_id == col.id => inline_input(value, "Column name"),
        _ => {
            let mut label = row![].spacing(6).align_y(Alignment::Center);
            if let Some(icon) = icons::view(col.icon.as_deref(), dir, 14.0, color) {
                label = label.push(icon);
            }
            label = label.push(text(&col.name).size(13).font(SEMIBOLD));
            mouse_area(label)
                .on_double_click(Message::StartEdit(Editing::ColumnName { column_id: col.id.clone(), value: col.name.clone() }))
                .into()
        }
    };

    let n = col.cards.len();
    let (count, bg, fg) = match (wip_state(n, col.wip_limit), col.wip_limit) {
        (WipState::None, _) | (_, None) => (n.to_string(), MIDNIGHT.bg, SOFT),
        (WipState::Under, Some(l)) => (format!("{n} / {l}"), MIDNIGHT.bg, SOFT),
        (WipState::At, Some(l)) => (format!("{n} / {l}"), Color::from_rgb8(0x3a, 0x2e, 0x10), Color::from_rgb8(0xfd, 0xe6, 0x8a)),
        (WipState::Over, Some(l)) => (format!("{n} / {l}"), mix(MIDNIGHT.bg, resolve("red"), 0.25), resolve("red")),
    };
    let count = container(text(count).size(11)).padding([0, 8]).style(theme::count_pill(bg, fg));

    let header = row![dot, container(name).width(Fill), count].spacing(8).align_y(Alignment::Center);
    let accent = container(Space::new().height(3).width(Fill)).style(theme::fill(color, 1.5));

    let mut cards = column![].spacing(8);
    for card in &col.cards {
        cards = cards.push(card_face(app, b, card, cw - 2.0 * COL_PAD, dir));
    }

    let add: Element<'a, Message> = match &app.editing {
        Editing::NewCard { column_id, value } if *column_id == col.id => inline_input(value, "Card title, then Enter"),
        _ => button(text("+ Add card").size(13))
            .style(theme::button_ghost)
            .width(Fill)
            .on_press(Message::StartEdit(Editing::NewCard { column_id: col.id.clone(), value: String::new() }))
            .into(),
    };

    container(column![accent, header, cards, add].spacing(10))
        .padding(COL_PAD)
        .width(cw)
        .style(theme::column_style(color))
        .into()
}

fn add_column(app: &App) -> Element<'_, Message> {
    let inner: Element<'_, Message> = match &app.editing {
        Editing::NewColumn { value } => inline_input(value, "Column name, then Enter"),
        _ => button(text("+ Add column").size(13).color(MIDNIGHT.muted))
            .style(theme::button_ghost)
            .width(Fill)
            .padding(12)
            .on_press(Message::StartEdit(Editing::NewColumn { value: String::new() }))
            .into(),
    };
    container(inner).width(220).padding(4).style(|t| container::Style { background: None, ..theme::panel(t) }).into()
}

/// One card face. `width` is the card's outer width (used for the priority stripe).
pub fn card_face<'a>(app: &'a App, b: &'a Board, card: &'a Card, width: f32, dir: &'a Path) -> Element<'a, Message> {
    let s = &b.settings;
    let find = |list: &'a [kanban_core::model::Entry], id: &Option<String>| id.as_ref().and_then(|id| list.iter().find(|e| e.id == *id));
    let ty = find(&s.types, &card.card_type);
    let pri = find(&s.priorities, &card.priority);
    let compact = b.layout.card_height == CardHeight::Compact;

    let mut head = row![].spacing(7).align_y(Alignment::Center);
    if let Some(e) = ty
        && let Some(icon) = icons::view(e.icon.as_deref(), dir, 14.0, resolve(&e.color))
    {
        head = head.push(icon);
    }
    head = head.push(text(&card.title).size(14).font(MEDIUM).width(Fill));
    let mut body = column![head].spacing(6);

    let lines = match b.layout.card_height {
        CardHeight::Compact => 0,
        CardHeight::Comfortable => 2,
        CardHeight::Tall => 4,
    };
    if lines > 0 && !card.description.trim().is_empty() {
        body = body.push(text(excerpt(card.description.trim(), lines)).size(12).color(SOFT));
    }

    let mut chips = row![].spacing(6).align_y(Alignment::Center);
    if let Some(p) = pri {
        chips = chips.push(text(p.name.to_uppercase()).size(10).font(SEMIBOLD).color(resolve(&p.color)));
    }
    for tag in card.tags.iter().filter_map(|id| s.tags.iter().find(|t| t.id == *id)) {
        chips = chips.push(container(text(&tag.name).size(10)).padding([1, 8]).style(theme::pill(resolve(&tag.color))));
    }
    if card.last_moved_by == Author::Claude {
        chips = chips.push(container(text("Claude").size(10)).padding([1, 8]).style(theme::pill(MIDNIGHT.accent)));
    }

    let mut right = row![].spacing(8).align_y(Alignment::Center);
    let today = jiff::ZonedDateTime::now().date();
    let due_color = match due_state(card.due, today) {
        DueState::Overdue => Some(resolve("red")),
        DueState::Soon => Some(resolve("yellow")),
        DueState::Normal => Some(Color::from_rgb8(0xaa, 0xb0, 0xc2)),
        DueState::None => None,
    };
    if let (Some(due), Some(c)) = (card.due, due_color) {
        let label = due.strftime("%b %-d").to_string();
        right = right.push(container(text(label).size(10).color(c)).padding([1, 7]).style(theme::count_pill(MIDNIGHT.bg, c)));
    }
    if !card.comments.is_empty() {
        right = right.push(row![icons::ui("message-square", 11.0, SOFT), text(card.comments.len()).size(10).color(SOFT)].spacing(3).align_y(Alignment::Center));
    }
    if let Some((done, total)) = checklist_progress(&card.checklist) {
        let frac = done as f32 / total as f32;
        let bar = container(container(Space::new().width(38.0 * frac).height(4)).style(theme::fill(resolve("green"), 2.0)))
            .width(38)
            .height(4)
            .style(theme::fill(MIDNIGHT.bg, 2.0));
        right = right.push(row![text(format!("{done}/{total}")).size(10).color(SOFT), bar].spacing(4).align_y(Alignment::Center));
    }
    if !compact || pri.is_some() || !card.tags.is_empty() || card.due.is_some() {
        body = body.push(row![chips.wrap(), Space::new().width(Fill), right].spacing(6).align_y(Alignment::Center));
    }

    let selected = app.selected.as_deref() == Some(card.id.as_str());
    let tint = card.color.as_deref().map(resolve);
    let stripe = pri.map(|p| (resolve(&p.color), width));
    let pad = if compact { Padding::from([6, 9]).left(12) } else { Padding::from([10, 12]).left(14) };
    let face = container(body)
        .padding(pad)
        .width(Fill)
        .style(move |_| theme::card_style(tint, stripe, selected, false));
    mouse_area(face).on_press(Message::SelectCard(Some(card.id.clone()))).interaction(mouse::Interaction::Pointer).into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::tests::{add_card, board, test_app};
    use kanban_core::model::{Author, ChecklistItem, Comment};
    use kanban_core::ops::{CardPatch, Op};

    #[test]
    fn due_states() {
        let today = jiff::civil::date(2026, 12, 11);
        assert_eq!(due_state(None, today), DueState::None);
        assert_eq!(due_state(Some(jiff::civil::date(2026, 12, 13)), today), DueState::Soon);
        assert_eq!(due_state(Some(jiff::civil::date(2026, 12, 14)), today), DueState::Normal);
        assert_eq!(due_state(Some(jiff::civil::date(2026, 12, 10)), today), DueState::Overdue);
    }

    #[test]
    fn wip_states() {
        assert_eq!(wip_state(2, None), WipState::None);
        assert_eq!(wip_state(2, Some(3)), WipState::Under);
        assert_eq!(wip_state(3, Some(3)), WipState::At);
        assert_eq!(wip_state(4, Some(3)), WipState::Over);
    }

    #[test]
    fn excerpt_cuts_with_ellipsis() {
        assert_eq!(excerpt("a\nb\nc", 2), "a\nb…");
        assert_eq!(excerpt("a", 2), "a");
        assert_eq!(excerpt("a\nb", 0), "");
    }

    #[test]
    fn checklist_progress_counts() {
        assert_eq!(checklist_progress(&[]), None);
        let items = [ChecklistItem { text: "a".into(), done: true }, ChecklistItem { text: "b".into(), done: false }];
        assert_eq!(checklist_progress(&items), Some((1, 2)));
    }

    #[test]
    fn view_builds_for_busy_board() {
        let (_d, mut app) = test_app();
        let id = add_card(&mut app, 0, "Busy");
        let s = &board(&app).settings;
        let patch = CardPatch {
            description: Some("line one\nline two\nline three".into()),
            card_type: Some(s.types.first().map(|e| e.id.clone())),
            priority: Some(s.priorities.first().map(|e| e.id.clone())),
            tags: Some(s.tags.iter().map(|e| e.id.clone()).collect()),
            due: Some(Some(jiff::civil::date(2020, 1, 1))),
            color: Some(Some("pink".into())),
            checklist: Some(vec![ChecklistItem { text: "x".into(), done: true }]),
            ..Default::default()
        };
        app.run_op(Op::UpdateCard { card_id: id.clone(), patch }).unwrap();
        let comment = Comment { id: "c1".into(), author: Author::Claude, text: "hi".into(), at: jiff::Timestamp::now() };
        app.run_op(Op::AddComment { card_id: id.clone(), comment }).unwrap();
        app.selected = Some(id);
        let _ = app.view();
    }
}
