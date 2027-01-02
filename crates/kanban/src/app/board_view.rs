//! The board: top bar, columns and card faces.
use super::drag::{Event as DragEvent, Item, Target};
use super::{App, BoardTab, Editing, Message};
use crate::icons;
use super::menus::MenuId;
use super::anim::pop;
use crate::widgets::away::away;
use crate::widgets::below::below;
use crate::widgets::carry::carry;
use crate::widgets::controls::{SHAKE, action, hint, nothing, round_in, shake, well};
use crate::widgets::live::{glyph, live};
use crate::widgets::popup::At;
use crate::theme::{self, CARD_WIDTH, MEDIUM, tok, SEMIBOLD, SOFT, mix, resolve, ts};
use crate::widgets::roll::roll;
use crate::widgets::scroll::scroll;
use iced::widget::{Space, button, canvas, column, container, mouse_area, row, scrollable, sensor, text, text_input, tooltip::Position};
use iced::{Alignment, Color, Element, Fill, Padding, Vector, mouse};
use jiff::civil::Date;
use kanban_core::lanes;
use kanban_core::model::{Author, Board, Card, CardHeight, CardWidth, ChecklistItem, Column, LaneBy, Layout, LayoutMode, Settings, is_web};
use std::path::Path;
use std::time::Instant;

pub const EDIT_ID: &str = "inline-edit";
pub const SEARCH_ID: &str = "search";
pub const BOARD_ID: &str = "board";

/// (cards shown, cards on the board) under the current search and filters.
pub fn shown_counts(app: &App) -> (usize, usize) {
    let Some(ctx) = &app.ctx else { return (0, 0) };
    let cards = ctx.board.columns.iter().flat_map(|c| &c.cards);
    (cards.clone().filter(|c| app.is_visible(c)).count(), cards.count())
}

/// `s` with search hits highlighted (accent at 35%), as rich text.
pub fn highlighted<'a>(app: &App, s: &str, size: f32, font: iced::Font, color: Color) -> Element<'a, Message> {
    let query = app.filter.text.as_deref().unwrap_or("");
    let hits = kanban_core::search::find_ranges(s, query);
    if hits.is_empty() {
        return text(s.to_string()).size(ts(size)).font(font).color(color).into();
    }
    let mark = Color { a: 0.35, ..tok().accent };
    let mut spans: Vec<iced::widget::text::Span<'a, (), iced::Font>> = Vec::new();
    let mut at = 0;
    for r in hits {
        if r.start > at {
            spans.push(iced::widget::span(s[at..r.start].to_string()));
        }
        spans.push(iced::widget::span(s[r.clone()].to_string()).background(mark));
        at = r.end;
    }
    if at < s.len() {
        spans.push(iced::widget::span(s[at..].to_string()));
    }
    iced::widget::rich_text(spans).size(ts(size)).font(font).color(color).into()
}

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

pub fn due_color(due: Date, today: Date) -> Color {
    match due_state(Some(due), today) {
        DueState::Overdue => resolve("red"),
        DueState::Soon => resolve("yellow"),
        _ => Color::from_rgb8(0xaa, 0xb0, 0xc2),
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

/// Names of columns over their WIP limit in `new` that weren't over in `old` (matched by id).
pub fn newly_over(old: &Board, new: &Board) -> Vec<String> {
    let over = |c: &Column| wip_state(c.cards.len(), c.wip_limit) == WipState::Over;
    new.columns
        .iter()
        .filter(|c| over(c) && !old.columns.iter().any(|o| o.id == c.id && over(o)))
        .map(|c| c.name.clone())
        .collect()
}

pub fn card_width(w: CardWidth) -> f32 {
    CARD_WIDTH[match w {
        CardWidth::S => 0,
        CardWidth::M => 1,
        CardWidth::L => 2,
        CardWidth::Xl => 3,
    }]
}

const COL_PAD: f32 = 11.0;
/// Space between cards and between columns (as padding, so gaps can grow from zero smoothly).
const CARD_GAP: f32 = 10.0;
const COL_GAP: f32 = 14.0;
/// Height used before a card has reported its size.
const DEFAULT_CARD_H: f32 = 60.0;

pub fn inner_card_width(cw: f32) -> f32 {
    cw - 2.0 * COL_PAD
}

pub fn view(app: &App) -> Element<'_, Message> {
    let Some(ctx) = &app.ctx else { return super::start::view(app) };
    let b = &ctx.board;
    // A panel beside it brings its own gap.
    let around = Padding::new(18.0).bottom(0).right(0).left(if app.side_width(false) > 0.0 { 8.0 } else { 18.0 });
    let dir = app.store.data_dir();
    let cw = card_width(b.layout.card_width);
    let now = Instant::now();

    let top = container(super::top_bar::view(app, b)).padding(Padding::ZERO.right(18));
    let on_board = app.tab == BoardTab::Board;
    if !on_board {
        let body = match app.tab {
            BoardTab::Docs => super::docs::pages::view(app),
            BoardTab::Branches => super::branches::view(app),
            _ => super::archive_view::view(app),
        };
        return column![top, paged(app, body, now)].spacing(14).padding(around).into();
    }

    let (shown, all) = shown_counts(app);
    let cols: Element<'_, Message> = match b.layout.swimlanes {
        _ if app.editing == Editing::None && b.columns.is_empty() => {
            let add = action("plus", "Add a column").main().on_press(Message::StartEdit(Editing::NewColumn { value: String::new() }));
            container(nothing("No columns yet", Some(add.into()))).width((app.main_width() - 40.0).max(200.0)).into()
        }
        _ if app.editing == Editing::None && shown == 0 && all > 0 => {
            container(nothing("No cards match", Some(super::filter_bar::clear_search(app)))).width((app.main_width() - 40.0).max(200.0)).into()
        }
        Some(by) => lanes_view(app, b, by, cw, dir, now),
        None => match b.layout.mode {
            LayoutMode::Wrap => columns_rows(app, b, cw, dir, now),
            LayoutMode::Stack => columns_stack(app, b, cw, dir, now),
            LayoutMode::Row => columns_row(app, b, cw, dir, now),
        },
    };
    // Stacked bands fill the width and wrap their cards, so that board scrolls down only.
    let stacked = b.layout.swimlanes.is_none() && b.layout.mode == LayoutMode::Stack;
    let direction = if stacked {
        scrollable::Direction::Vertical(Default::default())
    } else {
        scrollable::Direction::Both { vertical: Default::default(), horizontal: Default::default() }
    };
    let board = scroll(scrollable(container(cols).padding(Padding::ZERO.bottom(12)))
        .id(BOARD_ID)
        .auto_scroll(true)
        .direction(direction)
        .width(Fill)
        .height(Fill));
    let board = mouse_area(board).on_right_press(Message::Context(super::menus::Target::Empty));
    column![top, paged(app, board.into(), now)].spacing(18).padding(around).into()
}

/// Board, Archive or Docs, sliding in from its side when it was just opened.
fn paged<'a>(app: &App, page: Element<'a, Message>, now: Instant) -> Element<'a, Message> {
    let left = app.anims.turn(now);
    live(page, |_, _| {}).shift(move |_| Vector::new(60.0 * left, 0.0)).veil(theme::alpha(tok().bg, left.abs())).into()
}

/// Columns per row in the Rows arrangement, kept to 2–6 whatever the file says.
pub fn per_row(layout: &Layout) -> usize {
    usize::from(layout.per_row.clamp(2, 6))
}

/// `per_row`, or fewer when the window is too narrow for that many.
pub fn rows_shown(app: &App, layout: &Layout) -> usize {
    let fit = (app.main_width() - 28.0 + COL_GAP) / (card_width(layout.card_width) + COL_GAP);
    per_row(layout).min((fit as usize).max(1))
}

/// The column index ranges of each row when `len` columns go `n` to a row.
pub fn row_ranges(len: usize, n: usize) -> Vec<std::ops::Range<usize>> {
    (0..len).step_by(n.max(1)).map(|i| i..(i + n).min(len)).collect()
}

/// The plain layout: one column after another, with drop gaps between them.
fn columns_row<'a>(app: &'a App, b: &'a Board, cw: f32, dir: &'a Path, now: Instant) -> Element<'a, Message> {
    columns_in(app, b, 0..b.columns.len(), cw, dir, now)
}

/// The Rows arrangement: the same columns, `per_row` to a row. Gaps and hover use the real column index.
fn columns_rows<'a>(app: &'a App, b: &'a Board, cw: f32, dir: &'a Path, now: Instant) -> Element<'a, Message> {
    let mut rows = column![].spacing(16);
    let ranges = row_ranges(b.columns.len(), rows_shown(app, &b.layout));
    if ranges.is_empty() {
        return columns_row(app, b, cw, dir, now);
    }
    for r in ranges {
        rows = rows.push(columns_in(app, b, r, cw, dir, now));
    }
    rows.into()
}

/// Columns `range` with their drop gaps; the last range also gets the end gap and "+ Add column".
fn columns_in<'a>(app: &'a App, b: &'a Board, range: std::ops::Range<usize>, cw: f32, dir: &'a Path, now: Instant) -> Element<'a, Message> {
    let dragging_column = match app.drag.item() {
        Some(Item::Column { id, .. }) => Some(id.as_str()),
        _ => None,
    };
    let mut cols = row![];
    let last = range.end == b.columns.len();
    let first = range.start;
    for (ci, col) in b.columns.iter().enumerate().take(range.end).skip(first) {
        cols = cols.push(column_gap(app, ci, cw, now));
        let view = column_view(app, b, ci, col, cw, dir, now, dragging_column == Some(col.id.as_str()));
        let view = carry(view, |g| Message::Grab(g, false)).fall(app.anims.fall(&col.id, now)).nudge(Vector::new(app.anims.nudged(&col.id, now), 0.0));
        let mut area = mouse_area(container(view).padding(Padding::ZERO.right(COL_GAP)));
        if !app.drag.is_idle() {
            area = area.on_move(move |p| Message::Drag(DragEvent::HoverColumn { idx: ci, x: p.x, width: cw + COL_GAP }));
        }
        cols = cols.push(area);
    }
    if !last {
        return card_area(app, b, cols, first, false, None, cw);
    }
    cols = cols.push(column_gap(app, b.columns.len(), cw, now));
    let len = b.columns.len();
    let mut end = mouse_area(add_column(app, b));
    if !app.drag.is_idle() {
        end = end.on_move(move |_| Message::Drag(DragEvent::HoverColumn { idx: len, x: 0.0, width: 1.0 }));
    }
    card_area(app, b, cols.push(end), first, true, None, cw)
}

/// A row of columns from `first` on, where a dragged card can be let go anywhere: on a column's head, in its
/// empty space, or below it (with `to_end`, down to the bottom of the board).
fn card_area<'a>(app: &'a App, b: &'a Board, cols: iced::widget::Row<'a, Message>, first: usize, to_end: bool, lane: Option<usize>, cw: f32) -> Element<'a, Message> {
    let on = app.drag.is_dragging();
    below(cols, to_end, move |p| {
        let col = first + (p.x / (cw + COL_GAP)) as usize;
        let len = b.columns.get(col).filter(|_| on)?.cards.len();
        Some(Message::Drag(DragEvent::HoverColumnArea { col, len, lane }))
    })
}

/// The growing gap where a dragged column will land.
fn column_gap(app: &App, idx: usize, cw: f32, now: Instant) -> Element<'_, Message> {
    let w = app.anims.slot_size(&Target::ColumnSlot(idx), cw + COL_GAP, now);
    if w < 0.5 {
        return Space::new().width(0).into();
    }
    container(container(Space::new().width((w - COL_GAP).max(0.0)).height(140)).style(theme::slot))
        .padding(Padding::ZERO.right(w.min(COL_GAP)))
        .into()
}

/// The growing gap where a dragged card will land.
fn card_gap(app: &App, col: usize, idx: usize, lane: Option<usize>, full: f32, now: Instant) -> Option<Element<'_, Message>> {
    let h = app.anims.slot_size(&Target::CardSlot { col, idx, lane }, full + CARD_GAP, now);
    (h >= 0.5).then(|| {
        container(container(Space::new().width(Fill).height((h - CARD_GAP).max(0.0))).style(theme::slot))
            .padding(Padding::ZERO.bottom(h.min(CARD_GAP)))
            .into()
    })
}

fn edit_box<'a>(value: &'a str, placeholder: &'a str) -> iced::widget::TextInput<'a, Message> {
    text_input(placeholder, value).id(EDIT_ID).on_input(Message::EditChanged).on_submit(Message::CommitEdit).size(ts(13.0)).style(theme::text_input_style)
}

fn inline_input<'a>(app: &App, value: &'a str, placeholder: &'a str) -> Element<'a, Message> {
    away(well(edit_box(value, placeholder).padding([6, 10]), false), Message::LeaveEdit(app.edits))
}

/// The new card being written, in the place it will have.
fn blank_card<'a>(app: &'a App, b: &'a Board, value: &'a str) -> Element<'a, Message> {
    use super::details::Detail;
    let dots = [Detail::Type, Detail::Priority, Detail::Due].map(|d| app.detail_dot(b, d));
    let body = column![edit_box(value, "Card title, then Enter").size(ts(14.0)).padding(0), row(dots).spacing(5).wrap()].spacing(9);
    let card = live(container(body).padding([11, 14]), |p, _| {
        let s = theme::card_style(None, true, 0.0, 0.3);
        p.quad(p.bounds, s.border, s.shadow, s.background.unwrap_or(Color::TRANSPARENT.into()));
    })
    .enter(0, 150)
    .zoom(|l| 0.86 + 0.14 * pop(l.enter));
    away(card, Message::LeaveEdit(app.edits))
}

/// A ring that is `share` full, `d` across.
pub fn ring<'a>(share: f32, color: Color, d: f32) -> Element<'a, Message> {
    canvas(Ring { share, color }).width(d).height(d).into()
}

/// The count badge: a ring in the column's color that fills towards the card limit.
struct Ring {
    share: f32,
    color: Color,
}

impl canvas::Program<Message> for Ring {
    type State = ();

    fn draw(&self, _: &(), renderer: &iced::Renderer, _: &iced::Theme, bounds: iced::Rectangle, _: mouse::Cursor) -> Vec<canvas::Geometry> {
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        let (mid, width) = (frame.center(), 3.4);
        let radius = bounds.width / 2.0 - width / 2.0;
        frame.fill(&canvas::Path::circle(mid, radius), mix(tok().panel, self.color, 0.14));
        let stroke = |c| canvas::Stroke::default().with_color(c).with_width(width).with_line_cap(canvas::LineCap::Round);
        frame.stroke(&canvas::Path::circle(mid, radius), stroke(mix(tok().panel, self.color, 0.28)));
        if self.share > 0.0 {
            let start = -std::f32::consts::FRAC_PI_2;
            let arc = canvas::Path::new(|p| {
                p.arc(canvas::path::Arc { center: mid, radius, start_angle: iced::Radians(start), end_angle: iced::Radians(start + std::f32::consts::TAU * self.share.min(1.0)) });
            });
            frame.stroke(&arc, stroke(self.color));
        }
        vec![frame.into_geometry()]
    }
}

/// The badge's color and how far its ring goes: full without a limit, yellow at it, red above it.
fn ring_look(n: usize, limit: Option<u32>, color: Color) -> (Color, f32) {
    match wip_state(n, limit) {
        WipState::None => (color, 1.0),
        WipState::Under => (color, n as f32 / limit.unwrap_or(1).max(1) as f32),
        WipState::At => (resolve("yellow"), 1.0),
        WipState::Over => (resolve("red"), 1.0),
    }
}

fn count_badge<'a>(n: usize, limit: Option<u32>, color: Color) -> Element<'a, Message> {
    let (color, share) = ring_look(n, limit, color);
    let over = wip_state(n, limit) == WipState::Over;
    let d = ts(36.0);
    let badge = iced::widget::stack![
        ring(share, color, d),
        container(roll(n.to_string(), 13.0, SEMIBOLD, mix(color, Color::WHITE, 0.45))).center(d),
    ];
    // Going over the limit shakes it once.
    let badge = live(badge, |_, _| {}).pulse(over, SHAKE).shift(move |l| shake(l.click.filter(|_| over)));
    // A card more or less makes it beat once.
    live(badge, |_, _| {}).pulse(n, 0.24).zoom(|l| 1.0 + l.click.map_or(0.0, |s| ((s / 0.24).min(1.0) * std::f32::consts::PI).sin() * 0.16)).into()
}

/// A column's header row (also used for the floating copy while dragging).
pub fn column_header<'a>(app: &'a App, col: &'a Column, dir: &'a Path) -> Element<'a, Message> {
    let color = resolve(&col.color);
    let name: Element<'a, Message> = match &app.editing {
        Editing::ColumnName { column_id, value } if *column_id == col.id => inline_input(app, value, "Column name"),
        _ => {
            let label = row![].push(icons::view(col.icon.as_deref(), dir, 15.0, color)).push(text(&col.name).size(ts(14.0)).font(SEMIBOLD)).spacing(7).align_y(Alignment::Center);
            let over = (wip_state(col.cards.len(), col.wip_limit) == WipState::Over)
                .then(|| text(format!("{} over the limit", col.cards.len() - col.wip_limit.unwrap_or(0) as usize)).size(ts(11.0)).color(resolve("red")));
            column![label].push(over).into()
        }
    };
    let id = MenuId::Column(col.id.clone());
    let dots = round_in("ellipsis", "Column options", SOFT, 30.0, Some(Message::Menu(super::menus::Msg::Toggle(id.clone()))));
    row![count_badge(col.cards.len(), col.wip_limit, color), container(name).width(Fill), app.with_menu(id, At::BelowEnd, dots)].spacing(10).align_y(Alignment::Center).into()
}

#[allow(clippy::too_many_arguments)]
/// The column's top, which is also its drag handle.
fn column_head<'a>(app: &'a App, ci: usize, col: &'a Column, dir: &'a Path) -> iced::widget::Column<'a, Message> {
    let header = mouse_area(column_header(app, col, dir))
        .on_press(Message::Drag(DragEvent::Press(Item::Column { id: col.id.clone(), from_idx: ci })))
        .on_release(Message::Drag(DragEvent::Release))
        .on_double_click(Message::StartEdit(Editing::ColumnName { column_id: col.id.clone(), value: col.name.clone() }))
        .on_right_press(Message::Context(super::menus::Target::Column(col.id.clone())))
        .on_enter(Message::Hover(col.id.clone()))
        .on_exit(Message::Unhover(col.id.clone()))
        .interaction(mouse::Interaction::Grab);
    column![header].spacing(12)
}

/// Visible cards of `col` split by lane (same order as `lanes`), with their real index in the column.
/// One pass per column: the lane count and the lane's cells both read from it.
pub fn lane_buckets<'a>(app: &App, settings: &Settings, col: &'a Column, by: LaneBy, lanes: &[lanes::Lane]) -> Vec<Vec<(usize, &'a Card)>> {
    let mut out = vec![Vec::new(); lanes.len()];
    for (i, c) in col.cards.iter().enumerate().filter(|(_, c)| app.is_laid_out(c)) {
        let key = lanes::lane_of(c, settings, by);
        // lane_of only returns known ids, so a key always has a lane; None is the last ("No …") lane.
        let li = lanes.iter().position(|l| l.key.as_ref() == key).unwrap_or(lanes.len() - 1);
        out[li].push((i, c));
    }
    out
}

/// The column's cards (only those of lane `(index, by, key)` when given), with drop gaps.
#[allow(clippy::too_many_arguments)]
fn card_list<'a>(app: &'a App, b: &'a Board, ci: usize, col: &'a Column, cw: f32, dir: &'a Path, now: Instant, lane: Option<(usize, Vec<(usize, &'a Card)>)>) -> iced::widget::Column<'a, Message> {
    let li = lane.as_ref().map(|l| l.0);
    let dragged = match app.drag.item() {
        Some(Item::Card { id, .. }) => Some(id.as_str()),
        _ => None,
    };
    let full = dragged.and_then(|id| app.card_heights.get(id)).copied().unwrap_or(DEFAULT_CARD_H);
    let w = inner_card_width(cw);
    let shown: Vec<(usize, &Card)> = match lane {
        Some((_, cards)) => cards,
        None => visible_cards(app, col),
    };
    let mut cards = column![];
    // Hidden cards keep their place: indices stay real, and the gaps for slots next to hidden
    // cards show before the next visible card (or at the end).
    let mut next_slot = 0;
    for (i, card) in shown {
        for slot in next_slot..=i {
            if let Some(gap) = card_gap(app, ci, slot, li, full, now) {
                cards = cards.push(gap);
            }
        }
        next_slot = i + 1;
        let h = app.card_heights.get(&card.id).copied().unwrap_or(DEFAULT_CARD_H);
        let area = card_item(app, b, ci, i, card, w, Fill, dir, now, dragged, move |p| Message::Drag(DragEvent::HoverCard { col: ci, idx: i, y: p.y, height: h, lane: li }));
        cards = cards.push(container(area).padding(Padding::ZERO.bottom(CARD_GAP)));
    }
    for slot in next_slot..=col.cards.len() {
        if let Some(gap) = card_gap(app, ci, slot, li, full, now) {
            cards = cards.push(gap);
        }
    }
    if li.is_none() && next_slot == 0 && !col.cards.is_empty() {
        let n = col.cards.len();
        cards = cards.push(text(format!("All {n} card{} hidden by the filter", if n == 1 { "" } else { "s" })).size(ts(12.0)).color(tok().muted));
    }
    cards
}

/// A column's cards the filter shows, with their real indices.
pub fn visible_cards<'a>(app: &App, col: &'a Column) -> Vec<(usize, &'a Card)> {
    col.cards.iter().enumerate().filter(|(_, c)| app.is_laid_out(c)).collect()
}

/// How many cards the last column shows at first.
const LATEST: usize = 20;

/// The cards of the last column that stay folded away: all but those that changed last.
pub fn older(b: &Board) -> std::collections::HashSet<String> {
    let Some(done) = b.columns.last().filter(|c| b.columns.len() > 1 && c.cards.len() > LATEST) else { return Default::default() };
    let mut cards: Vec<_> = done.cards.iter().collect();
    cards.sort_by_key(|c| std::cmp::Reverse(c.updated));
    cards[LATEST..].iter().map(|c| c.id.clone()).collect()
}

/// Unfolds the older cards of the last column, or folds them again.
fn older_line<'a>(app: &App, col: &Column) -> Option<Element<'a, Message>> {
    let n = app.older.len();
    let last = app.ctx.as_ref().and_then(|c| c.board.columns.last()).is_some_and(|c| c.id == col.id);
    if !last || n == 0 || app.filter.is_active() {
        return None;
    }
    let (icon, words) = if app.older_shown() { ("chevron-up", format!("Hide {n} older")) } else { ("chevron-down", format!("Show {n} older")) };
    let line = row![icons::ui(icon, 14.0, SOFT), text(words).size(ts(13.0))].spacing(6).align_y(Alignment::Center);
    Some(button(line).style(theme::button_ghost).padding([4, 10]).on_press(Message::ShowOlder).into())
}

/// Hovering a card in the Stacked grid: cards flow sideways, so the horizontal half decides before or after.
pub fn stack_hover(col: usize, idx: usize, p: iced::Point, width: f32) -> DragEvent {
    DragEvent::HoverCard { col, idx, y: p.x, height: width, lane: None }
}

/// One card, pressable and draggable; while it's being dragged, a placeholder `slot_w` wide.
#[allow(clippy::too_many_arguments)]
fn card_item<'a>(
    app: &'a App,
    b: &'a Board,
    ci: usize,
    i: usize,
    card: &'a Card,
    w: f32,
    slot_w: impl Into<iced::Length>,
    dir: &'a Path,
    now: Instant,
    dragged: Option<&str>,
    hover: impl Fn(iced::Point) -> Message + 'a,
) -> Element<'a, Message> {
    let h = app.card_heights.get(&card.id).copied().unwrap_or(DEFAULT_CARD_H);
    let face: Element<'a, Message> = if dragged == Some(card.id.as_str()) {
        container(Space::new().width(slot_w).height(h)).style(theme::placeholder).into()
    } else {
        let id = card.id.clone();
        sensor(card_face(app, b, card, w, dir, app.anims.settle(&card.id, now)))
            .key(card.id.clone())
            .on_show({
                let id = id.clone();
                move |s| Message::CardSize(id.clone(), s.height)
            })
            .on_resize(move |s| Message::CardSize(id.clone(), s.height))
            .into()
    };
    let held = carry(face, |g| Message::Grab(g, true)).key(&card.id).fall(app.anims.fall(&card.id, now)).landing(app.anims.landing(&card.id, now)).nudge(Vector::new(0.0, app.anims.nudged(&card.id, now)));
    let mut area = mouse_area(held)
        .on_press(Message::Drag(DragEvent::Press(Item::Card { id: card.id.clone(), from_col: ci, from_idx: i })))
        // A fast click delivers press and release together, before the release listener subscribes.
        .on_release(Message::Drag(DragEvent::Release))
        .on_right_press(Message::Context(super::menus::Target::Card(card.id.clone())))
        .on_enter(Message::Hover(card.id.clone()))
        .on_exit(Message::Unhover(card.id.clone()))
        .interaction(mouse::Interaction::Pointer);
    if !app.drag.is_idle() {
        area = area.on_move(hover);
    }
    area.into()
}

/// Stacked: each column a full-width band, its cards in a wrapping grid.
fn columns_stack<'a>(app: &'a App, b: &'a Board, cw: f32, dir: &'a Path, now: Instant) -> Element<'a, Message> {
    let dragging_column = match app.drag.item() {
        Some(Item::Column { id, .. }) => Some(id.as_str()),
        _ => None,
    };
    let mut bands = column![];
    for (ci, col) in b.columns.iter().enumerate() {
        bands = bands.push(band_gap(app, ci, now));
        let band = stack_band(app, b, ci, col, cw, dir, now, dragging_column == Some(col.id.as_str()));
        let band = carry(band, |g| Message::Grab(g, false)).fall(app.anims.fall(&col.id, now)).nudge(Vector::new(0.0, app.anims.nudged(&col.id, now)));
        let mut area = mouse_area(container(band).padding(Padding::ZERO.bottom(COL_GAP)));
        if !app.drag.is_idle() {
            // Bands vary in height, so a dropped column lands before the band under the pointer.
            area = area.on_move(move |_| Message::Drag(DragEvent::HoverColumn { idx: ci, x: 0.0, width: 1.0 }));
        }
        let (on, len) = (app.drag.is_dragging(), col.cards.len());
        bands = bands.push(below(area, ci + 1 == b.columns.len(), move |_| on.then_some(Message::Drag(DragEvent::HoverColumnArea { col: ci, len, lane: None }))));
    }
    let len = b.columns.len();
    bands = bands.push(band_gap(app, len, now));
    let mut end = mouse_area(add_column(app, b));
    if !app.drag.is_idle() {
        end = end.on_move(move |_| Message::Drag(DragEvent::HoverColumn { idx: len, x: 0.0, width: 1.0 }));
    }
    container(bands.push(end)).padding(Padding::ZERO.right(18)).into()
}

/// The growing gap where a dragged column will land between bands.
fn band_gap(app: &App, idx: usize, now: Instant) -> Element<'_, Message> {
    let h = app.anims.slot_size(&Target::ColumnSlot(idx), 60.0 + COL_GAP, now);
    if h < 0.5 {
        return Space::new().height(0).into();
    }
    container(container(Space::new().width(Fill).height((h - COL_GAP).max(0.0))).style(theme::slot)).padding(Padding::ZERO.bottom(h.min(COL_GAP))).into()
}

#[allow(clippy::too_many_arguments)]
fn stack_band<'a>(app: &'a App, b: &'a Board, ci: usize, col: &'a Column, cw: f32, dir: &'a Path, now: Instant, dim: bool) -> Element<'a, Message> {
    let dragged = match app.drag.item() {
        Some(Item::Card { id, .. }) => Some(id.as_str()),
        _ => None,
    };
    let full = dragged.and_then(|id| app.card_heights.get(id)).copied().unwrap_or(DEFAULT_CARD_H);
    let gap = |slot: usize| {
        let w = app.anims.slot_size(&Target::CardSlot { col: ci, idx: slot, lane: None }, cw + CARD_GAP, now);
        (w >= 0.5).then(|| container(container(Space::new().width((w - CARD_GAP).max(0.0)).height(full)).style(theme::slot)).padding(Padding::ZERO.right(w.min(CARD_GAP)).bottom(CARD_GAP)))
    };
    let mut grid = row![];
    let shown = visible_cards(app, col);
    let mut next_slot = 0;
    for (i, card) in shown {
        for slot in next_slot..=i {
            if let Some(g) = gap(slot) {
                grid = grid.push(g);
            }
        }
        next_slot = i + 1;
        let area = card_item(app, b, ci, i, card, cw, cw, dir, now, dragged, move |p| Message::Drag(stack_hover(ci, i, p, cw)));
        grid = grid.push(container(area).padding(Padding::ZERO.right(CARD_GAP).bottom(CARD_GAP)));
    }
    for slot in next_slot..=col.cards.len() {
        if let Some(g) = gap(slot) {
            grid = grid.push(g);
        }
    }
    let mut body = column_head(app, ci, col, dir).push(grid.wrap());
    if next_slot == 0 && !col.cards.is_empty() {
        let n = col.cards.len();
        body = body.push(text(format!("All {n} card{} hidden by the filter", if n == 1 { "" } else { "s" })).size(ts(12.0)).color(tok().muted));
    }
    let body = body.push(older_line(app, col)).push(container(add_card(app, b, ci, col, None, None)).width(cw));
    space(container(body).padding(COL_PAD).width(Fill).style(theme::column_style(resolve(&col.color), app.anims.glow(&col.id, now), dim)), col, None)
}

/// A column's surface, which has a menu where nothing on it has its own.
fn space<'a>(surface: impl Into<Element<'a, Message>>, col: &Column, lane: Option<Option<String>>) -> Element<'a, Message> {
    mouse_area(surface).on_right_press(Message::Context(super::menus::Target::Space { column: col.id.clone(), lane })).into()
}

/// "+ Add card" (or its input while typing) at the end of a column or lane cell.
fn add_card<'a>(app: &'a App, b: &'a Board, ci: usize, col: &'a Column, li: Option<usize>, lane: Option<Option<String>>) -> Element<'a, Message> {
    let add: Element<'a, Message> = match &app.editing {
        Editing::NewCard { column_id, value, lane: l } if *column_id == col.id && *l == lane => blank_card(app, b, value),
        _ => button(text("+ Add card").size(ts(13.0)))
            .style(theme::button_ghost)
            .width(Fill)
            .on_press(Message::StartEdit(Editing::NewCard { column_id: col.id.clone(), value: String::new(), lane }))
            .into(),
    };
    let len = col.cards.len();
    let mut end = mouse_area(add);
    if !app.drag.is_idle() {
        end = end.on_move(move |_| Message::Drag(DragEvent::HoverColumnEnd { col: ci, len, lane: li }));
    }
    end.into()
}

#[allow(clippy::too_many_arguments)]
fn column_view<'a>(app: &'a App, b: &'a Board, ci: usize, col: &'a Column, cw: f32, dir: &'a Path, now: Instant, dim: bool) -> Element<'a, Message> {
    let typing = matches!(&app.editing, Editing::NewCard { column_id, .. } if *column_id == col.id);
    // The button under it is the one that helps.
    let empty = (col.cards.is_empty() && !typing).then(|| nothing("No cards yet", None));
    let body = column_head(app, ci, col, dir).push(card_list(app, b, ci, col, cw, dir, now, None)).push(older_line(app, col)).push(empty).push(add_card(app, b, ci, col, None, None));
    space(container(body).padding(COL_PAD).width(cw).style(theme::column_style(resolve(&col.color), app.anims.glow(&col.id, now), dim)), col, None)
}

/// Swimlanes: column heads once at the top, then a row of cells per lane.
fn lanes_view<'a>(app: &'a App, b: &'a Board, by: LaneBy, cw: f32, dir: &'a Path, now: Instant) -> Element<'a, Message> {
    let cell = |content: Element<'a, Message>, col: &Column| {
        container(container(content).padding(COL_PAD).width(cw).style(theme::column_style(resolve(&col.color), app.anims.glow(&col.id, now), false))).padding(Padding::ZERO.right(COL_GAP))
    };
    let mut heads = row![];
    for (ci, col) in b.columns.iter().enumerate() {
        let held = carry(cell(column_head(app, ci, col, dir).push(older_line(app, col)).into(), col), |g| Message::Grab(g, false)).fall(app.anims.fall(&col.id, now));
        let mut area = mouse_area(held);
        if !app.drag.is_idle() {
            area = area.on_move(move |p| Message::Drag(DragEvent::HoverColumn { idx: ci, x: p.x, width: cw + COL_GAP }));
        }
        heads = heads.push(area);
    }
    let mut body = column![card_area(app, b, heads, 0, false, None, cw)].spacing(10);
    let all = lanes::lanes(&b.settings, by);
    let mut buckets: Vec<Vec<Vec<(usize, &Card)>>> = b.columns.iter().map(|c| lane_buckets(app, &b.settings, c, by, &all)).collect();
    for (li, lane) in all.iter().enumerate() {
        let count: usize = buckets.iter().map(|col| col[li].len()).sum();
        let collapsed = app.lane_collapsed(&lane.key);
        let chevron = icons::ui(if collapsed { "chevron-right" } else { "chevron-down" }, 14.0, SOFT);
        let head = row![chevron, text(lane.name.clone()).size(ts(13.0)).font(SEMIBOLD), text(count.to_string()).size(ts(12.0)).color(tok().muted)].spacing(8).align_y(Alignment::Center);
        body = body.push(button(head).padding([4, 6]).style(theme::button_ghost).on_press(Message::ToggleLane(lane.key.clone())));
        if collapsed {
            continue;
        }
        let mut cells = row![];
        for (ci, col) in b.columns.iter().enumerate() {
            let cards = std::mem::take(&mut buckets[ci][li]);
            let content = column![card_list(app, b, ci, col, cw, dir, now, Some((li, cards))), add_card(app, b, ci, col, Some(li), Some(lane.key.clone()))].spacing(6);
            cells = cells.push(space(cell(content.into(), col), col, Some(lane.key.clone())));
        }
        body = body.push(card_area(app, b, cells, 0, li + 1 == all.len(), Some(li), cw));
    }
    body.into()
}

/// The narrow strip after the last column, which opens into a new one and takes its name.
fn add_column<'a>(app: &'a App, b: &'a Board) -> Element<'a, Message> {
    let (closed, height) = (ts(42.0), ts(150.0));
    let name = match &app.editing {
        Editing::NewColumn { value } => Some(value),
        _ => None,
    };
    let open = name.is_some();
    let inner = name.map(|v| inline_input(app, v, "Column name, then Enter"));
    let body = container(column![inner]).padding(COL_PAD).width(card_width(b.layout.card_width)).height(height);
    let plus = glyph("plus");
    let strip = live(body, move |p, l| {
        let t = tok();
        p.fill(p.bounds, 20.0, theme::alpha(mix(t.panel, t.text, 0.07 * l.hover * (1.0 - l.on)), 0.55 + 0.45 * l.hover.max(l.on)));
        p.icon(&plus, iced::Point::new(p.bounds.x + closed / 2.0, p.bounds.center_y()), ts(18.0), theme::alpha(mix(SOFT, t.text, l.hover), 1.0 - l.on), 0.0);
    })
    .collapsed(closed)
    .ms(120, 200)
    .on(open)
    .on_press_maybe((!open).then(|| Message::StartEdit(Editing::NewColumn { value: String::new() })));
    // The same parts open or closed, so the strip keeps its place while it opens.
    hint(strip, if open { "Type a name, then press Enter" } else { "Add a column" }, Position::Bottom)
}

/// One card face, `width` px wide. `lift` 0..1 is how picked-up it looks (drag ghost = 1, settling after a drop).
pub fn card_face<'a>(app: &'a App, b: &'a Board, card: &'a Card, width: f32, dir: &'a Path, lift: f32) -> Element<'a, Message> {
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
    head = head.push(container(highlighted(app, &card.title, 14.0, MEDIUM, tok().text)).width(Fill));
    let mut body = column![head].spacing(6);

    let lines = match b.layout.card_height {
        CardHeight::Compact => 0,
        CardHeight::Comfortable => 2,
        CardHeight::Tall => 4,
    };
    if lines > 0 && !card.description.trim().is_empty() {
        body = body.push(highlighted(app, &excerpt(card.description.trim(), lines), 12.0, iced::Font::with_name("Segoe UI"), SOFT));
    }

    let mut chips = row![].spacing(9).align_y(Alignment::Center);
    // Entry names are text in their color behind a dot, light enough to read on any card.
    let named = |name: String, font, color: Color| {
        let ink = mix(color, Color::WHITE, 0.25);
        row![container(Space::new().width(6).height(6)).style(theme::dot(color)), roll(name, 11.0, font, ink)].spacing(5).align_y(Alignment::Center)
    };
    // Roughly how wide the names and the rest are, to see whether they fit on one line.
    let (mut names, mut rest) = (0.0, 0.0);
    let about = |s: &str, size: f32| s.chars().count() as f32 * ts(size) * 0.56;
    if let Some(p) = pri {
        names += about(&p.name, 11.0) + 20.0;
        chips = chips.push(named(p.name.clone(), SEMIBOLD, resolve(&p.color)));
    }
    for tag in card.tags.iter().filter_map(|id| s.tags.iter().find(|t| t.id == *id)) {
        names += about(&tag.name, 11.0) + 20.0;
        chips = chips.push(named(tag.name.clone(), MEDIUM, resolve(&tag.color)));
    }
    if card.last_moved_by == Author::Claude {
        let ai = app.who(card.last_moved_by, card.last_moved_who.as_deref()).words();
        names += about(&ai, 11.0) + 20.0;
        chips = chips.push(named(ai, MEDIUM, tok().accent));
    }

    let mut right = row![].spacing(8).align_y(Alignment::Center);
    let today = jiff::ZonedDateTime::now().date();
    if let Some(due) = card.due {
        let c = due_color(due, today);
        let label = due.strftime("%b %-d").to_string();
        rest += about(&label, 10.0) + 22.0;
        right = right.push(container(roll(label, 10.0, iced::Font::with_name("Segoe UI"), c)).padding([1, 7]).id("card-due").style(theme::count_pill(tok().bg, c)));
    }
    // The branch a card is worked on shows by name, in the color of how far it is.
    let (branches, links): (Vec<&String>, Vec<&String>) = card.links.iter().partition(|l| crate::linked::branch(l).is_some());
    for l in branches {
        let name = crate::linked::branch(l).unwrap_or_default();
        let (stands, color) = app.branch_stands(name).unwrap_or_else(|| ("See its work".into(), resolve("blue")));
        // The end of a long name tells more than its start.
        let skip = name.chars().count().saturating_sub(26);
        let short = if skip > 0 { format!("…{}", name.chars().skip(skip + 1).collect::<String>()) } else { name.to_string() };
        names += about(&short, 11.0) + 28.0;
        let words = row![icons::ui("git-branch", 11.0, color), text(short).size(ts(11.0)).font(MEDIUM).color(mix(color, Color::WHITE, 0.25)).wrapping(text::Wrapping::None)].spacing(4).align_y(Alignment::Center);
        let open = button(words).padding(0).style(theme::button_ghost).on_press(Message::Branches(super::branches::look(l)));
        chips = chips.push(hint(open, stands, Position::Top));
    }
    if let [link] = links[..] {
        rest += ts(11.0) + 8.0;
        let to = match () {
            _ if is_web(link) => super::docs::Msg::OpenLink(link.clone()),
            _ if crate::linked::is_file(link) => super::docs::Msg::Go(super::docs::editor::Goal::File(link.clone())),
            _ if let Some(c) = crate::linked::commit(link) => super::docs::Msg::Go(super::docs::editor::Goal::Commit(c.into())),
            _ => super::docs::Msg::Open(link.clone()),
        };
        let open = button(icons::ui(super::details::link_icon(link), 11.0, SOFT)).padding(0).style(theme::button_ghost).on_press(Message::Docs(to));
        right = right.push(hint(open, app.link_told(link), Position::Top));
    } else if !links.is_empty() {
        rest += ts(21.0) + 11.0;
        right = right.push(row![icons::ui("link", 11.0, SOFT), text(links.len()).size(ts(10.0)).color(SOFT)].spacing(3).align_y(Alignment::Center));
    }
    if !card.comments.is_empty() {
        rest += ts(21.0) + 11.0;
        right = right.push(row![icons::ui("message-square", 11.0, SOFT), text(card.comments.len()).size(ts(10.0)).color(SOFT)].spacing(3).align_y(Alignment::Center));
    }
    if let Some((done, total)) = checklist_progress(&card.checklist) {
        let frac = done as f32 / total as f32;
        rest += ts(20.0) + 50.0;
        let bar = container(container(Space::new().width(38.0 * frac).height(4)).style(theme::fill(resolve("green"), 2.0)))
            .width(38)
            .height(4)
            .style(theme::fill(tok().bg, 2.0));
        right = right.push(row![roll(format!("{done}/{total}"), 10.0, iced::Font::with_name("Segoe UI"), SOFT), bar].spacing(4).align_y(Alignment::Center));
    }
    if !card.people.is_empty() {
        let across = ts(20.0);
        let all: Vec<_> = card.people.iter().map(|p| app.who(Author::User, Some(p))).collect();
        rest += across * (1.0 + 0.75 * (all.len() - 1) as f32) + 8.0;
        let names = all.iter().map(|w| w.words()).collect::<Vec<_>>().join(", ");
        right = right.push(hint(container(super::people::faces(&all, across)).id("card-people"), names, Position::Top));
    }
    if !compact || !card.people.is_empty() || pri.is_some() || !card.tags.is_empty() || card.due.is_some() {
        // Where they don't fit, the names get lines of their own, so that nothing is squeezed.
        let inside = width - if compact { 24.0 } else { 28.0 };
        body = if names > 0.0 && rest > 0.0 && names + rest - 11.0 > inside {
            body.push(chips.wrap().vertical_spacing(4.0)).push(right)
        } else {
            body.push(row![container(chips.wrap()).width(Fill), right].spacing(6).align_y(Alignment::Center))
        };
    }

    let here = app.at_card(&card.id);
    if let Some(w) = &here {
        body = body.push(text(format!("{} has this open", w.name)).size(ts(11.0)).color(w.color).wrapping(text::Wrapping::None));
    }
    let ring = here.map(|w| w.color);

    let selected = app.selected.as_deref() == Some(card.id.as_str());
    let seen = app.anims.seen(&card.id, Instant::now());
    let wash = card.color.as_deref().or(ty.map(|e| e.color.as_str())).map(resolve);
    let pad = if compact { Padding::from([7, 12]) } else { Padding::from([11, 14]) };
    live(container(body).padding(pad).width(width), move |p, l| {
        let s = theme::card_style(wash, selected, l.hover, lift);
        p.quad(p.bounds, s.border, s.shadow, s.background.unwrap_or(Color::TRANSPARENT.into()));
        p.fill(p.bounds, 14.0, theme::alpha(theme::CLAUDE, 0.34 * seen.wash));
        if let Some(color) = ring {
            p.quad(p.bounds, iced::Border { color, width: 2.0, radius: 14.0.into() }, Default::default(), Color::TRANSPARENT.into());
        }
    })
    .hoverable()
    .zoom(move |_| 1.0 - 0.12 * seen.small)
    .veil(theme::alpha(tok().panel, seen.hidden))
    .shift(move |l| iced::Vector::new(0.0, -2.0 * l.hover * (1.0 - lift)))
    .ink(|_| tok().text)
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::tests::{add_card, board, test_app};
    use kanban_core::model::{Author, ChecklistItem, Comment};
    use kanban_core::ops::{CardPatch, Op};

    #[test]
    fn layout_menu_changes_are_saved_and_undoable() {
        use kanban_core::model::{Layout, LayoutMode};
        let (_d, mut app) = test_app();
        let layout = Layout { mode: LayoutMode::Wrap, per_row: 4, ..board(&app).layout };
        let _ = app.update(Message::SetLayout(layout));
        assert_eq!((board(&app).layout.mode, board(&app).layout.per_row), (LayoutMode::Wrap, 4));
        let id = app.current.clone().unwrap();
        assert_eq!(app.store.load_board(&id).unwrap().board.layout.mode, LayoutMode::Wrap, "saved");
        let _ = app.update(Message::Key(crate::app::keys::Action::Undo));
        assert_eq!(board(&app).layout.mode, LayoutMode::Row);
    }

    #[test]
    fn stacked_drop_uses_horizontal_half() {
        use crate::app::drag::{Drag, Event, Item, Target};
        use iced::Point;
        let (_d, mut app) = test_app();
        for t in ["alpha", "bravo", "charlie"] {
            add_card(&mut app, 0, t);
        }
        let at = |app: &App, t: &str| board(app).columns[0].cards.iter().position(|c| c.title == t).unwrap();
        let (bravo, charlie) = (at(&app, "bravo"), at(&app, "charlie"));
        let mut d = Drag::default();
        d.handle(Event::Press(Item::Card { id: "x".into(), from_col: 1, from_idx: 0 }));
        d.handle(Event::Move(Point::new(0.0, 0.0)));
        d.handle(Event::Move(Point::new(20.0, 0.0)));
        // Left half of a card: before it; right half: after it. The pointer's height doesn't matter.
        d.handle(stack_hover(0, bravo, Point::new(10.0, 50.0), 276.0));
        assert_eq!(d.target(), Some(&Target::CardSlot { col: 0, idx: bravo, lane: None }));
        d.handle(stack_hover(0, bravo, Point::new(200.0, 5.0), 276.0));
        assert_eq!(d.target(), Some(&Target::CardSlot { col: 0, idx: bravo + 1, lane: None }));
        // With a filter hiding the others, the grid still reports real indices.
        app.filter.text = Some("charlie".into());
        let shown: Vec<(usize, String)> = visible_cards(&app, &board(&app).columns[0]).into_iter().map(|(i, c)| (i, c.title.clone())).collect();
        assert_eq!(shown, vec![(charlie, "charlie".to_string())]);
        d.handle(stack_hover(0, shown[0].0, Point::new(10.0, 0.0), 276.0));
        assert_eq!(d.target(), Some(&Target::CardSlot { col: 0, idx: charlie, lane: None }));
    }

    #[test]
    fn per_row_out_of_range_is_clamped() {
        use kanban_core::model::Layout;
        let at = |n| per_row(&Layout { per_row: n, ..Layout::default() });
        assert_eq!((at(0), at(1), at(2), at(6), at(9)), (2, 2, 2, 6, 6));
    }

    #[test]
    fn rows_layout_chunks_columns() {
        assert_eq!(row_ranges(5, 2), vec![0..2, 2..4, 4..5]);
        assert_eq!(row_ranges(3, 3), vec![0..3]);
        assert_eq!(row_ranges(0, 3), Vec::<std::ops::Range<usize>>::new());
    }

    #[test]
    fn due_states() {
        let today = jiff::civil::date(2026, 12, 11);
        assert_eq!(due_state(None, today), DueState::None);
        assert_eq!(due_state(Some(jiff::civil::date(2026, 12, 13)), today), DueState::Soon);
        assert_eq!(due_state(Some(jiff::civil::date(2026, 12, 14)), today), DueState::Normal);
        assert_eq!(due_state(Some(jiff::civil::date(2026, 12, 10)), today), DueState::Overdue);
    }

    #[test]
    fn the_ring_fills_towards_the_limit() {
        let c = resolve("blue");
        assert_eq!(ring_look(2, None, c), (c, 1.0));
        assert_eq!(ring_look(1, Some(4), c), (c, 0.25));
        assert_eq!(ring_look(4, Some(4), c), (resolve("yellow"), 1.0));
        assert_eq!(ring_look(5, Some(4), c), (resolve("red"), 1.0));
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
        let items = [ChecklistItem::new("a".into(), true), ChecklistItem::new("b".into(), false)];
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
            checklist: Some(vec![ChecklistItem::new("x".into(), true)]),
            ..Default::default()
        };
        app.run_op(Op::UpdateCard { card_id: id.clone(), patch }).unwrap();
        let comment = Comment { id: "c1".into(), author: Author::Claude, text: "hi".into(), at: jiff::Timestamp::now(), who: None };
        app.run_op(Op::AddComment { card_id: id.clone(), comment }).unwrap();
        app.selected = Some(id);
        let _ = app.view();
    }
}
