//! The board: top bar, columns and card faces.
use super::drag::{Event as DragEvent, Item, Target};
use super::{App, BoardTab, Editing, Message};
use crate::icons;
use crate::widgets::split::split;
use crate::theme::{self, CARD_WIDTH, MEDIUM, tok, SEMIBOLD, SOFT, mix, resolve, ts};
use iced::widget::{Space, button, column, container, mouse_area, pick_list, row, scrollable, sensor, text, text_input, tooltip};
use iced::{Alignment, Color, Element, Fill, Padding, mouse};
use jiff::civil::Date;
use kanban_core::lanes;
use kanban_core::model::{Author, Board, Card, CardHeight, CardWidth, ChecklistItem, Column, LaneBy, Layout, LayoutMode, Settings};
use std::path::Path;
use std::time::Instant;

pub const EDIT_ID: &str = "inline-edit";
pub const SEARCH_ID: &str = "search";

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

const COL_PAD: f32 = 10.0;
/// Space between cards and between columns (as padding, so gaps can grow from zero smoothly).
const CARD_GAP: f32 = 8.0;
const COL_GAP: f32 = 12.0;
/// Height used before a card has reported its size.
const DEFAULT_CARD_H: f32 = 60.0;

pub fn inner_card_width(cw: f32) -> f32 {
    cw - 2.0 * COL_PAD
}

pub fn view(app: &App) -> Element<'_, Message> {
    let Some(ctx) = &app.ctx else {
        return container(text("No board open").color(tok().muted)).padding(24).into();
    };
    let b = &ctx.board;
    let dir = app.store.data_dir();
    let cw = card_width(b.layout.card_width);
    let now = Instant::now();

    let icon = icons::view(b.icon.as_deref(), dir, 20.0, tok().text).unwrap_or_else(|| icons::ui("image-plus", 18.0, tok().muted));
    let icon = button(icon).padding(4).style(theme::button_ghost).on_press(Message::OpenIconPicker(super::IconTarget::Board(b.id.clone())));
    let settings = tool(app, "sliders-horizontal", "Settings".into(), None, Message::OpenSettings);
    let search = text_input("Search cards", app.filter.text.as_deref().unwrap_or(""))
        .id(SEARCH_ID)
        .on_input(Message::SearchChanged)
        .size(ts(13.0))
        .padding([5, 8])
        .width(if app.size.width < 560.0 { 140 } else { 220 })
        .style(theme::text_input_style);
    let tab = |t: BoardTab, label: String| {
        button(text(label).size(ts(13.0))).padding([4, 12]).style(theme::chip(tok().accent, app.tab == t)).on_press(Message::Tab(t))
    };
    let tabs = row![
        tab(BoardTab::Board, "Board".into()),
        tab(BoardTab::Archive, format!("Archive ({})", ctx.archive.len())),
        tab(BoardTab::Docs, format!("Docs ({})", app.docs.pages.len())),
    ]
    .spacing(6);
    let tabs = container(tabs).id("tabs");
    let mut left = row![].spacing(8).align_y(Alignment::Center);
    if app.narrow() {
        left = left.push(container(button(icons::ui("menu", 18.0, SOFT)).padding(4).style(theme::button_ghost).on_press(Message::Sidebar(true))).id("menu"));
    }
    left = left.push(icon).push(text(&b.name).size(ts(19.0)).font(SEMIBOLD)).push(tabs);
    let mut top = row![].spacing(8).align_y(Alignment::Center);
    let on_board = app.tab == BoardTab::Board;
    let count = if on_board && app.filter.is_active() {
        let (shown, total) = shown_counts(app);
        format!("Showing {shown} of {total}")
    } else {
        String::new()
    };
    left = left.push(text(count).size(ts(12.0)).color(tok().muted));
    if on_board {
        top = top.push(container(lanes_picker(b)).id("tool-lanes")).push(container(layout_button(app)).id("tool-layout")).push(container(super::filter_bar::button_view(app)).id("tool-filter"));
    }
    let activity = tool(app, "activity", "Activity".into(), Some(app.activity_open), Message::Activity(super::activity_panel::Msg::Toggle));
    let top = top.push(container(search).id("tool-search")).push(container(activity).id("tool-activity")).push(container(settings).id("tool-settings"));
    let top = container(split(left.wrap(), top.wrap(), 8.0)).padding(Padding::ZERO.right(18));
    if !on_board {
        let body = if app.tab == BoardTab::Docs { super::docs::pages::view(app) } else { super::archive_view::view(app) };
        return column![top, body].spacing(14).padding(Padding::new(18.0).bottom(0).right(0)).into();
    }

    let cols: Element<'_, Message> = match b.layout.swimlanes {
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
    let board = scrollable(container(cols).padding(Padding::ZERO.bottom(12)))
        .id("board")
        .auto_scroll(true)
        .direction(direction)
        .width(Fill)
        .height(Fill);
    let mut page = column![top].spacing(14).padding(Padding::new(18.0).bottom(0).right(0));
    if app.filter_open {
        page = page.push(container(super::filter_bar::view(app)).padding(Padding::ZERO.right(18)));
        // A click on empty board space closes the panel; cards and headers handle their own presses.
        page = page.push(mouse_area(board).on_press(Message::Filter(super::filter_bar::Msg::Close)));
    } else if app.layout_open {
        page = page.push(container(layout_menu(b)).padding(Padding::ZERO.right(18)));
        page = page.push(mouse_area(board).on_press(Message::LayoutMenu(false)));
    } else {
        page = page.push(board);
    }
    page.into()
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
    columns_in(app, b, 0..b.columns.len(), cw, dir, now).into()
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
fn columns_in<'a>(app: &'a App, b: &'a Board, range: std::ops::Range<usize>, cw: f32, dir: &'a Path, now: Instant) -> iced::widget::Row<'a, Message> {
    let dragging_column = match app.drag.item() {
        Some(Item::Column { id, .. }) => Some(id.as_str()),
        _ => None,
    };
    let mut cols = row![];
    let last = range.end == b.columns.len();
    for (ci, col) in b.columns.iter().enumerate().take(range.end).skip(range.start) {
        cols = cols.push(column_gap(app, ci, cw, now));
        let view = column_view(app, b, ci, col, cw, dir, now, dragging_column == Some(col.id.as_str()));
        let mut area = mouse_area(container(view).padding(Padding::ZERO.right(COL_GAP)));
        if !app.drag.is_idle() {
            area = area.on_move(move |p| Message::Drag(DragEvent::HoverColumn { idx: ci, x: p.x, width: cw + COL_GAP }));
        }
        cols = cols.push(area);
    }
    if !last {
        return cols;
    }
    cols = cols.push(column_gap(app, b.columns.len(), cw, now));
    let len = b.columns.len();
    let mut end = mouse_area(add_column(app));
    if !app.drag.is_idle() {
        end = end.on_move(move |_| Message::Drag(DragEvent::HoverColumn { idx: len, x: 0.0, width: 1.0 }));
    }
    cols.push(end)
}

pub fn layout_button(app: &App) -> Element<'_, Message> {
    tool(app, "layout-grid", "Layout".into(), Some(app.layout_open), Message::LayoutMenu(!app.layout_open))
}

/// A top bar button: icon and label, or only the icon (the label as a tooltip) when space is short.
/// `on` draws it as a chip that can be lit.
pub fn tool<'a>(app: &App, icon: &'static str, label: String, on: Option<bool>, press: Message) -> Element<'a, Message> {
    let mut face = row![icons::ui(icon, 14.0, SOFT)].spacing(6).align_y(Alignment::Center);
    if !app.compact_tools() {
        face = face.push(text(label.clone()).size(ts(13.0)).color(SOFT));
    }
    let b = button(face.height(ts(13.0) * 1.3)).padding([5, 10]).on_press(press);
    let b = match on {
        Some(on) => b.style(theme::chip(tok().accent, on)),
        None => b.style(theme::button_ghost),
    };
    if !app.compact_tools() {
        return b.into();
    }
    tooltip(b, container(text(label).size(ts(12.0))).padding([4, 8]).style(theme::toast(false)), tooltip::Position::Bottom).into()
}

/// The ▦ Layout panel: arrangement, columns per row, card width and height (spec §7).
fn layout_menu(b: &Board) -> Element<'_, Message> {
    let l = b.layout;
    let chip = |label: &'static str, on: bool, to: Option<Layout>| {
        button(text(label).size(ts(12.0))).padding([3, 10]).style(theme::chip(tok().accent, on)).on_press_maybe(to.map(Message::SetLayout))
    };
    let lanes = l.swimlanes.is_some();
    let mut arrange = row![].spacing(6).align_y(Alignment::Center);
    for (mode, label) in [(LayoutMode::Row, "One row"), (LayoutMode::Wrap, "Rows"), (LayoutMode::Stack, "Stacked")] {
        arrange = arrange.push(chip(label, l.mode == mode, (!lanes).then_some(Layout { mode, ..l })));
    }
    if lanes {
        arrange = arrange.push(text("Swimlanes use one row").size(ts(12.0)).color(tok().muted));
    } else if l.mode == LayoutMode::Wrap {
        let n = per_row(&l) as u8;
        let step = |n: u8| Some(Layout { per_row: n, ..l });
        arrange = arrange
            .push(Space::new().width(10))
            .push(text("Columns per row").size(ts(12.0)).color(SOFT))
            .push(chip("−", false, (n > 2).then(|| step(n - 1)).flatten()))
            .push(text(n.to_string()).size(ts(13.0)))
            .push(chip("+", false, (n < 6).then(|| step(n + 1)).flatten()));
    }
    let mut width = row![].spacing(6);
    for (w, label) in [(CardWidth::S, "Narrow"), (CardWidth::M, "Normal"), (CardWidth::L, "Wide"), (CardWidth::Xl, "Extra wide")] {
        width = width.push(chip(label, l.card_width == w, Some(Layout { card_width: w, ..l })));
    }
    let mut height = row![].spacing(6);
    for (h, label) in [(CardHeight::Compact, "Compact"), (CardHeight::Comfortable, "Comfortable"), (CardHeight::Tall, "Tall")] {
        height = height.push(chip(label, l.card_height == h, Some(Layout { card_height: h, ..l })));
    }
    let line = |name: &'static str, body: iced::widget::Row<'static, Message>| row![text(name).size(ts(12.0)).color(SOFT).width(110), body.wrap()].align_y(Alignment::Center);
    container(column![line("Arrangement", arrange), line("Card width", width), line("Card height", height)].spacing(10))
        .padding(12)
        .style(theme::panel)
        .into()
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

fn inline_input<'a>(value: &'a str, placeholder: &'a str) -> Element<'a, Message> {
    text_input(placeholder, value)
        .id(EDIT_ID)
        .on_input(Message::EditChanged)
        .on_submit(Message::CommitEdit)
        .size(ts(13.0))
        .padding([4, 8])
        .style(theme::text_input_style)
        .into()
}

/// A column's header row (also used for the floating copy while dragging).
pub fn column_header<'a>(app: &'a App, col: &'a Column, dir: &'a Path) -> Element<'a, Message> {
    let color = resolve(&col.color);
    let dot = button(Space::new().width(11).height(11))
        .padding(0)
        .style(theme::swatch(color, false))
        .on_press(Message::OpenColorPicker(super::ColorTarget::Column(col.id.clone())));

    let name: Element<'a, Message> = match &app.editing {
        Editing::ColumnName { column_id, value } if *column_id == col.id => inline_input(value, "Column name"),
        _ => {
            let mut label = row![].spacing(6).align_y(Alignment::Center);
            if let Some(icon) = icons::view(col.icon.as_deref(), dir, 14.0, color) {
                label = label.push(icon);
            }
            label.push(text(&col.name).size(ts(13.0)).font(SEMIBOLD)).into()
        }
    };

    let n = col.cards.len();
    let (count, bg, fg) = match (wip_state(n, col.wip_limit), col.wip_limit) {
        (WipState::None, _) | (_, None) => (n.to_string(), tok().bg, SOFT),
        (WipState::Under, Some(l)) => (format!("{n} / {l}"), tok().bg, SOFT),
        (WipState::At, Some(l)) => (format!("{n} / {l}"), Color::from_rgb8(0x3a, 0x2e, 0x10), Color::from_rgb8(0xfd, 0xe6, 0x8a)),
        (WipState::Over, Some(l)) => (format!("{n} / {l}"), mix(tok().bg, resolve("red"), 0.25), resolve("red")),
    };
    let count = container(text(count).size(ts(11.0))).padding([0, 8]).style(theme::count_pill(bg, fg));
    let open = app.column_menu.as_deref() == Some(col.id.as_str());
    let menu = button(icons::ui("ellipsis", 15.0, if open { tok().text } else { tok().muted }))
        .padding([0, 4])
        .style(theme::button_ghost)
        .on_press(Message::ColumnMenu((!open).then(|| col.id.clone())));
    row![dot, container(name).width(Fill), count, menu].spacing(8).align_y(Alignment::Center).into()
}

/// The ⋯ menu under a column header: WIP limit, archive all, icon, delete.
fn column_menu<'a>(app: &'a App, col: &'a Column) -> Element<'a, Message> {
    let wip = super::settings::parse_wip(&app.wip_text);
    let mut wip_row = row![
        text("WIP limit").size(ts(12.0)).color(SOFT).width(Fill),
        text_input("None", &app.wip_text)
            .on_input(Message::WipText)
            .on_submit_maybe(wip.ok().map(|w| Message::SetWip(col.id.clone(), w)))
            .size(ts(12.0))
            .padding([3, 6])
            .width(64)
            .style(theme::text_input_style),
    ]
    .spacing(8)
    .align_y(Alignment::Center);
    if wip.is_err() {
        wip_row = wip_row.push(text("1 or more").size(ts(11.0)).color(resolve("red")));
    }
    let item = |icon: &'a str, label: &'a str, color: Color| row![icons::ui(icon, 13.0, color), text(label).size(ts(12.0)).color(color)].spacing(8).align_y(Alignment::Center);
    let empty = col.cards.is_empty();
    let archive = button(item("archive", "Archive all cards", if empty { tok().muted } else { tok().text }))
        .width(Fill)
        .style(theme::button_ghost)
        .on_press_maybe((!empty).then(|| Message::ArchiveColumn(col.id.clone())));
    let icon = button(item("image-plus", "Icon…", tok().text)).width(Fill).style(theme::button_ghost).on_press(Message::OpenIconPicker(super::IconTarget::Column(col.id.clone())));
    let delete: Element<'a, Message> = if empty {
        button(item("trash-2", "Delete column", resolve("red"))).width(Fill).style(theme::button_ghost).on_press(Message::DeleteColumn(col.id.clone())).into()
    } else {
        tooltip(
            button(item("trash-2", "Delete column", tok().muted)).width(Fill).style(theme::button_ghost),
            container(text("Move or archive its cards first").size(ts(12.0))).padding([4, 8]).style(theme::toast(false)),
            tooltip::Position::Bottom,
        )
        .into()
    };
    container(column![wip_row, archive, icon, delete].spacing(2)).padding(8).width(Fill).style(theme::panel).into()
}

#[allow(clippy::too_many_arguments)]
/// The column's top: accent bar, header (drag handle), WIP warning and its menu.
fn column_head<'a>(app: &'a App, ci: usize, col: &'a Column, dir: &'a Path) -> iced::widget::Column<'a, Message> {
    let color = resolve(&col.color);
    let header = mouse_area(column_header(app, col, dir))
        .on_press(Message::Drag(DragEvent::Press(Item::Column { id: col.id.clone(), from_idx: ci })))
        .on_release(Message::Drag(DragEvent::Release))
        .on_double_click(Message::StartEdit(Editing::ColumnName { column_id: col.id.clone(), value: col.name.clone() }))
        .on_right_press(Message::Context(Some(super::context_menu::Target::Column(col.id.clone()))))
        .on_enter(Message::Hover(col.id.clone()))
        .on_exit(Message::Unhover(col.id.clone()))
        .interaction(mouse::Interaction::Grab);
    let accent = container(Space::new().height(3).width(Fill)).style(theme::fill(color, 1.5));
    let menu = (app.column_menu.as_deref() == Some(col.id.as_str())).then(|| column_menu(app, col));
    let warning = (wip_state(col.cards.len(), col.wip_limit) == WipState::Over).then(|| {
        let n = col.cards.len() - col.wip_limit.unwrap_or(0) as usize;
        column![
            container(Space::new().height(2).width(Fill)).style(theme::fill(resolve("red"), 1.0)),
            text(format!("{n} over the limit")).size(ts(12.0)).color(resolve("red")),
        ]
        .spacing(4)
    });
    column![accent, header].push(warning).push(menu).spacing(10)
}

/// Visible cards of `col` split by lane (same order as `lanes`), with their real index in the column.
/// One pass per column: the lane count and the lane's cells both read from it.
pub fn lane_buckets<'a>(app: &App, settings: &Settings, col: &'a Column, by: LaneBy, lanes: &[lanes::Lane]) -> Vec<Vec<(usize, &'a Card)>> {
    let mut out = vec![Vec::new(); lanes.len()];
    for (i, c) in col.cards.iter().enumerate().filter(|(_, c)| app.is_visible(c)) {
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
    col.cards.iter().enumerate().filter(|(_, c)| app.is_visible(c)).collect()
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
    let mut area = mouse_area(face)
        .on_press(Message::Drag(DragEvent::Press(Item::Card { id: card.id.clone(), from_col: ci, from_idx: i })))
        // A fast click delivers press and release together, before the release listener subscribes.
        .on_release(Message::Drag(DragEvent::Release))
        .on_right_press(Message::Context(Some(super::context_menu::Target::Card(card.id.clone()))))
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
        let mut area = mouse_area(container(stack_band(app, b, ci, col, cw, dir, now, dragging_column == Some(col.id.as_str()))).padding(Padding::ZERO.bottom(COL_GAP)));
        if !app.drag.is_idle() {
            // Bands vary in height, so a dropped column lands before the band under the pointer.
            area = area.on_move(move |_| Message::Drag(DragEvent::HoverColumn { idx: ci, x: 0.0, width: 1.0 }));
        }
        bands = bands.push(area);
    }
    let len = b.columns.len();
    bands = bands.push(band_gap(app, len, now));
    let mut end = mouse_area(add_column(app));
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
    let body = body.push(container(add_card(app, ci, col, None, None)).width(cw));
    container(body).padding(COL_PAD).width(Fill).style(theme::column_style(resolve(&col.color), dim)).into()
}

/// "+ Add card" (or its input while typing) at the end of a column or lane cell.
fn add_card<'a>(app: &'a App, ci: usize, col: &'a Column, li: Option<usize>, lane: Option<Option<String>>) -> Element<'a, Message> {
    let add: Element<'a, Message> = match &app.editing {
        Editing::NewCard { column_id, value, lane: l } if *column_id == col.id && *l == lane => inline_input(value, "Card title, then Enter"),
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
    let body = column_head(app, ci, col, dir).push(card_list(app, b, ci, col, cw, dir, now, None)).push(add_card(app, ci, col, None, None));
    container(body).padding(COL_PAD).width(cw).style(theme::column_style(resolve(&col.color), dim)).into()
}

/// Swimlanes: column heads once at the top, then a row of cells per lane.
fn lanes_view<'a>(app: &'a App, b: &'a Board, by: LaneBy, cw: f32, dir: &'a Path, now: Instant) -> Element<'a, Message> {
    let cell = |content: Element<'a, Message>, col: &Column| {
        container(container(content).padding(COL_PAD).width(cw).style(theme::column_style(resolve(&col.color), false))).padding(Padding::ZERO.right(COL_GAP))
    };
    let mut heads = row![];
    for (ci, col) in b.columns.iter().enumerate() {
        let mut area = mouse_area(cell(column_head(app, ci, col, dir).into(), col));
        if !app.drag.is_idle() {
            area = area.on_move(move |p| Message::Drag(DragEvent::HoverColumn { idx: ci, x: p.x, width: cw + COL_GAP }));
        }
        heads = heads.push(area);
    }
    let mut body = column![heads].spacing(10);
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
            let content = column![card_list(app, b, ci, col, cw, dir, now, Some((li, cards))), add_card(app, ci, col, Some(li), Some(lane.key.clone()))].spacing(6);
            cells = cells.push(cell(content.into(), col));
        }
        body = body.push(cells);
    }
    body.into()
}

/// The "Lanes" dropdown.
fn lanes_picker(b: &Board) -> Element<'_, Message> {
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct Choice(Option<LaneBy>);
    impl std::fmt::Display for Choice {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str(match self.0 {
                None => "No lanes",
                Some(LaneBy::Priority) => "Lanes: Priority",
                Some(LaneBy::Type) => "Lanes: Type",
                Some(LaneBy::Tag) => "Lanes: Tag",
            })
        }
    }
    let all = [None, Some(LaneBy::Priority), Some(LaneBy::Type), Some(LaneBy::Tag)].map(Choice);
    pick_list(all, Some(Choice(b.layout.swimlanes)), |c| Message::SetLanes(c.0)).text_size(ts(13.0)).padding([5, 10]).into()
}

fn add_column(app: &App) -> Element<'_, Message> {
    let inner: Element<'_, Message> = match &app.editing {
        Editing::NewColumn { value } => inline_input(value, "Column name, then Enter"),
        _ => button(text("+ Add column").size(ts(13.0)).color(tok().muted))
            .style(theme::button_ghost)
            .width(Fill)
            .padding(12)
            .on_press(Message::StartEdit(Editing::NewColumn { value: String::new() }))
            .into(),
    };
    container(inner).width(220).padding(4).style(|t| container::Style { background: None, ..theme::panel(t) }).into()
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

    let mut chips = row![].spacing(6).align_y(Alignment::Center);
    if let Some(p) = pri {
        chips = chips.push(text(p.name.to_uppercase()).size(ts(10.0)).font(SEMIBOLD).color(resolve(&p.color)));
    }
    for tag in card.tags.iter().filter_map(|id| s.tags.iter().find(|t| t.id == *id)) {
        chips = chips.push(container(text(&tag.name).size(ts(10.0))).padding([1, 8]).style(theme::pill(resolve(&tag.color))));
    }
    if card.last_moved_by == Author::Claude {
        chips = chips.push(container(text("Claude").size(ts(10.0))).padding([1, 8]).style(theme::pill(tok().accent)));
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
        right = right.push(container(text(label).size(ts(10.0)).color(c)).padding([1, 7]).style(theme::count_pill(tok().bg, c)));
    }
    if let Some(doc) = &card.linked_doc {
        let open = button(icons::ui("file-text", 11.0, SOFT)).padding(0).style(theme::button_ghost).on_press(Message::Docs(super::docs::Msg::Open(doc.clone())));
        right = right.push(tooltip(open, container(text(doc.as_str()).size(ts(12.0))).padding([4, 8]).style(theme::toast(false)), tooltip::Position::Top));
    }
    if !card.comments.is_empty() {
        right = right.push(row![icons::ui("message-square", 11.0, SOFT), text(card.comments.len()).size(ts(10.0)).color(SOFT)].spacing(3).align_y(Alignment::Center));
    }
    if let Some((done, total)) = checklist_progress(&card.checklist) {
        let frac = done as f32 / total as f32;
        let bar = container(container(Space::new().width(38.0 * frac).height(4)).style(theme::fill(resolve("green"), 2.0)))
            .width(38)
            .height(4)
            .style(theme::fill(tok().bg, 2.0));
        right = right.push(row![text(format!("{done}/{total}")).size(ts(10.0)).color(SOFT), bar].spacing(4).align_y(Alignment::Center));
    }
    if !compact || pri.is_some() || !card.tags.is_empty() || card.due.is_some() {
        body = body.push(row![chips.wrap(), Space::new().width(Fill), right].spacing(6).align_y(Alignment::Center));
    }

    let selected = app.selected.as_deref() == Some(card.id.as_str());
    let hovered = app.hovered.as_deref() == Some(card.id.as_str());
    let glow = app.anims.glow_amount(&card.id, std::time::Instant::now());
    let tint = card.color.as_deref().map(resolve);
    let stripe = pri.map(|p| (resolve(&p.color), width));
    let pad = if compact { Padding::from([6, 9]).left(12) } else { Padding::from([10, 12]).left(14) };
    container(body)
        .padding(pad)
        .width(width)
        .style(move |_| theme::with_glow(theme::card_style(tint, stripe, selected, hovered, lift), glow))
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
