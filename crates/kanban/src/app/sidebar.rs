//! The boards list: a row per board with its badge and counts, and the way to a new one.
use super::drag::{Event as DragEvent, Item, Target};
use super::panels::{STRIP, Which, head};
use super::{App, Editing, Message, board_view, start};
use crate::icons::{self, IconHandle};
use crate::theme::{self, MEDIUM, SOFT, alpha, mix, resolve, tok, ts};
use crate::widgets::away::away;
use crate::widgets::carry::carry;
use crate::widgets::controls::{round_in, tip, well};
use crate::widgets::live::{Live, glyph, live};
use crate::widgets::scroll::scroll;
use iced::widget::{Space, column, container, mouse_area, row, scrollable, text, text_input, tooltip};
use iced::{Alignment, Color, Element, Fill, Padding, Point, Rectangle, Size, mouse};
use kanban_core::model::Board;
use kanban_core::presets::Template;
use std::time::Instant;

pub const ROW_H: f32 = 48.0;
/// The open board's row, which also shows how its cards are spread.
const OPEN_H: f32 = 56.0;
pub const ROW_GAP: f32 = 3.0;
const PAD: f32 = 5.0;
const BADGE: f32 = 34.0;
const CONNECTED: &str = "Claude connected";

/// What a board's row shows besides its name.
#[derive(Debug, Clone, PartialEq)]
pub struct Glance {
    pub icon: Option<String>,
    pub color: String,
    pub note: String,
    /// The columns' colors and how many cards they hold.
    pub spread: Vec<(String, usize)>,
}

impl Glance {
    pub fn of(b: &Board) -> Glance {
        let (todo, done) = b.progress();
        let note = match (todo, done) {
            (0, 0) => "No cards yet".into(),
            (1, 0) if b.columns.len() == 1 => "1 card".into(),
            (n, 0) if b.columns.len() == 1 => format!("{n} cards"),
            _ => format!("{todo} to do, {done} done"),
        };
        Glance { icon: b.icon.clone(), color: b.color().into(), note, spread: b.columns.iter().map(|c| (c.color.clone(), c.cards.len())).collect() }
    }
}

/// The Claude row: connected when a Claude app used the server in the last 15 minutes.
/// shortcut: re-evaluated on redraw, so it can stay "connected" a while past 15 min on an idle window.
pub fn claude_pill_label(s: &crate::mcp::status::McpStatus, now: jiff::Timestamp) -> &'static str {
    if crate::mcp::status::connected_recently(s, now).is_some() { CONNECTED } else { "Connect Claude" }
}

/// A round badge and, unless the panel is a strip, words beside it.
fn badge_row<'a>(icon: Option<IconHandle>, color: Color, filled: bool, words: Option<Element<'a, Message>>, h: f32) -> Live<'a, Message> {
    let body = row![Space::new().width(STRIP - 2.0 * PAD).height(h)].push(words).spacing(5).align_y(Alignment::Center);
    live(container(body).width(Fill), move |p, l| {
        let t = tok();
        p.fill(p.bounds, 14.0, alpha(t.text, 0.05 * l.hover));
        let at = Point::new(p.bounds.x + (STRIP - 2.0 * PAD) / 2.0, p.bounds.center_y());
        let across = BADGE * (1.0 + 0.06 * l.hover);
        p.circle(at, across, if filled { color } else { mix(t.panel, color, 0.3) });
        p.icon(&icon, at, across * 0.5, if filled { theme::on(color) } else { mix(color, t.text, 0.5) }, 0.0);
    })
}

/// One board's row (also the floating copy while dragging).
pub fn board_row<'a>(app: &'a App, id: &'a str, name: &'a str, selected: bool, strip: bool) -> Element<'a, Message> {
    let g = app.glances.get(id);
    let color = g.map_or(tok().muted, |g| resolve(&g.color));
    let icon = g.and_then(|g| icons::handle(g.icon.as_deref()?, app.store.data_dir())).or_else(|| glyph("layout-dashboard"));
    let words = (!strip).then(|| {
        let note = container(text(g.map_or("", |g| g.note.as_str())).size(ts(11.0)).color(SOFT).wrapping(text::Wrapping::None)).clip(true);
        let name = container(text(name).size(ts(13.0)).font(MEDIUM).wrapping(text::Wrapping::None)).clip(true);
        let bar = g.filter(|g| selected && g.spread.iter().any(|s| s.1 > 0)).map(|g| container(spread(&g.spread)).padding(Padding::ZERO.top(5)));
        let dots = selected.then(|| round_in("ellipsis", SOFT, 26.0, Some(Message::Context(super::menus::Target::Board(id.into())))));
        row![column![name, note, bar].width(Fill), dots].spacing(4).align_y(Alignment::Center).padding(Padding::ZERO.right(6)).into()
    });
    let body = badge_row(icon, color, true, words, if selected { OPEN_H } else { ROW_H }).hoverable();
    // Its light comes gliding from the board that was open before.
    let hop = app.anims.hop(Instant::now()).0;
    live(body, move |p, _| {
        if selected {
            p.fill(Rectangle::new(Point::new(p.bounds.x, p.bounds.y + hop), p.bounds.size()), 14.0, alpha(tok().accent, 0.25));
        }
    })
    .into()
}

/// A thin bar split by the columns' colors.
fn spread<'a>(parts: &'a [(String, usize)]) -> Element<'a, Message> {
    live(Space::new().width(Fill).height(4), move |p, _| {
        let full: Vec<_> = parts.iter().filter(|p| p.1 > 0).collect();
        let all: usize = full.iter().map(|p| p.1).sum();
        let room = p.bounds.width - 2.0 * (full.len() as f32 - 1.0);
        let mut x = p.bounds.x;
        for (color, n) in full {
            let w = room * *n as f32 / all as f32;
            p.fill(Rectangle::new(Point::new(x, p.bounds.y), Size::new(w, 4.0)), 2.0, resolve(color));
            x += w + 2.0;
        }
    })
    .into()
}

fn name_box<'a>(value: &'a str) -> Element<'a, Message> {
    let input = text_input("Board name", value).id(board_view::EDIT_ID).on_input(Message::EditChanged).on_submit(Message::CommitEdit).size(ts(13.0)).padding([8, 12]);
    well(input.style(theme::text_input_style), false)
}

/// The box a new board is named in, with what it can start as.
fn new_box<'a>(value: &'a str, chosen: Template) -> Element<'a, Message> {
    let all = Template::ALL.map(|t| {
        let (icon, color) = start::look(t);
        let (g, color, d) = (glyph(icon), resolve(color), ts(28.0));
        let b = live(Space::new().width(d).height(d), move |p, l| {
            let at = p.bounds.center();
            p.circle(at, d, mix(mix(tok().strip, color, 0.25), color, l.on.max(0.4 * l.hover)));
            p.icon(&g, at, d * 0.54, mix(color, theme::on(color), l.on), 0.0);
        })
        .on(t == chosen)
        .on_press(Message::Start(start::Msg::Choose(t)));
        tooltip(b, tip(t.name()), tooltip::Position::Bottom).into()
    });
    away(column![name_box(value), row(all).spacing(4).wrap()].spacing(8).padding([4, 2]), Message::LeaveEdit)
}

pub fn view(app: &App, strip: bool) -> Element<'_, Message> {
    let now = Instant::now();
    let gap = |idx: usize| -> Element<'_, Message> {
        let h = app.anims.slot_size(&Target::BoardSlot(idx), ROW_H + ROW_GAP, now);
        if h < 0.5 {
            return Space::new().height(0).into();
        }
        container(container(Space::new().width(Fill).height((h - ROW_GAP).max(0.0))).style(theme::slot)).padding(Padding::ZERO.bottom(h.min(ROW_GAP))).into()
    };
    let dragged = match app.drag.item() {
        Some(Item::Board { id, .. }) => Some(id.as_str()),
        _ => None,
    };

    let mut list = column![];
    for (i, (id, name)) in app.boards.iter().enumerate() {
        list = list.push(gap(i));
        let selected = app.current.as_deref() == Some(id.as_str());
        if let Editing::BoardName { board_id, value } = &app.editing
            && board_id == id
            && !strip
        {
            list = list.push(container(away(name_box(value), Message::LeaveEdit)).padding(Padding::from([6, 2]).bottom(6.0 + ROW_GAP)));
            continue;
        }
        let h = if selected { OPEN_H } else { ROW_H };
        let body: Element<'_, Message> =
            if dragged == Some(id.as_str()) { container(Space::new().width(Fill).height(h)).style(theme::placeholder).into() } else { board_row(app, id, name, selected, strip) };
        if strip {
            list = list.push(container(body).padding(Padding::ZERO.bottom(ROW_GAP)));
            continue;
        }
        let held = carry(body, |g| Message::Grab(g, false)).fall(app.anims.fall(id, now)).nudge(iced::Vector::new(0.0, app.anims.nudged(id, now)));
        let mut area = mouse_area(held)
            .on_press(Message::Drag(DragEvent::Press(Item::Board { id: id.clone(), from_idx: i })))
            .on_release(Message::Drag(DragEvent::Release))
            .on_double_click(Message::StartEdit(Editing::BoardName { board_id: id.clone(), value: name.clone() }))
            .on_right_press(Message::Context(super::menus::Target::Board(id.clone())))
            .on_enter(Message::Hover(id.clone()))
            .on_exit(Message::Unhover(id.clone()))
            .interaction(mouse::Interaction::Pointer);
        if !app.drag.is_idle() {
            area = area.on_move(move |p| Message::Drag(DragEvent::HoverBoard { idx: i, y: p.y, height: h }));
        }
        list = list.push(container(area).padding(Padding::ZERO.bottom(ROW_GAP)));
    }
    list = list.push(gap(app.boards.len()));
    let words = |t: &'static str| (!strip).then(|| container(text(t).size(ts(13.0)).wrapping(text::Wrapping::None)).width(Fill).clip(true).into());
    let press = |m: Message| (!strip).then_some(m);
    list = list.push(match &app.editing {
        Editing::NewBoard { value, template } if !strip => new_box(value, *template),
        _ => badge_row(glyph("plus"), tok().muted, false, words("New board"), 44.0).ink(|l| mix(SOFT, tok().text, l.hover)).on_press_maybe(press(Message::AddBoard)).into(),
    });
    let list: Element<'_, Message> = if strip { container(list).height(Fill).clip(true).into() } else { scroll(scrollable(list).auto_scroll(true).height(Fill)) };

    let label = claude_pill_label(&app.mcp_status, jiff::Timestamp::now());
    let on = label == CONNECTED;
    let claude = badge_row(glyph("sparkles"), if on { tok().accent } else { tok().muted }, on, words(label), 42.0).on_press_maybe(press(Message::OpenConnect));
    let prefs = badge_row(glyph("sliders-horizontal"), tok().muted, false, words("Preferences"), 42.0).on_press_maybe(press(Message::OpenPrefs));
    let body = column![list, claude, prefs].spacing(2).padding([0.0, PAD]);
    column![Space::new().height(6), head(app, Which::Boards, "layout-grid", "Boards", strip, None), Space::new().height(4), body].padding(Padding::ZERO.bottom(8)).into()
}
