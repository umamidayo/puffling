//! The floating panels beside the board: where the boards list and Activity are, how wide, folded into a
//! strip or open, and the mouse work that changes that.
use super::anim::Glide;
use super::{App, BoardTab, Editing, Message, activity_panel, menus, sidebar, titlebar};
use crate::prefs::PanelPrefs;
use crate::theme::{self, MEDIUM, SOFT, alpha, tok, ts};
use crate::widgets::controls::round_in;
use crate::widgets::live::{glyph, live};
use iced::widget::{Space, container, float, mouse_area, opaque, pin, row, text};
use iced::{Alignment, Color, Element, Fill, Padding, Point, Rectangle, Shadow, Size, Task, Vector, mouse};
use std::time::{Duration, Instant};

/// Around a panel; also where its edge is grabbed.
pub const GAP: f32 = 10.0;
/// A folded panel.
pub const STRIP: f32 = 52.0;
/// Dragged this far below its smallest width, a panel folds.
const FOLD: f32 = 45.0;
const GLIDE: u64 = 190;
/// Going away altogether, ms.
const LEAVES: u64 = 130;
const OPENS: Duration = Duration::from_millis(50);
const CLOSES: Duration = Duration::from_millis(250);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Which {
    Boards,
    Activity,
}

const BOTH: [Which; 2] = [Which::Boards, Which::Activity];

impl Which {
    /// Smallest, largest and first width.
    fn widths(self) -> (f32, f32, f32) {
        match self {
            Which::Boards => (160.0, 360.0, 200.0),
            Which::Activity => (260.0, 520.0, 340.0),
        }
    }
}

#[derive(Debug, Clone)]
pub enum Msg {
    /// The mouse went down on a panel's inner edge, or on its header.
    GrabEdge(Which),
    GrabHeader(Which),
    Move(Point),
    Release,
    Cancel,
    ResetWidth(Which),
    /// Folds or unfolds.
    Pin(Which),
    OnStrip(Which),
    OffStrip(Which),
    OnPanel,
    OffPanel,
    Open(Which),
    /// The timers' ends, for visit number n.
    OpenAfter(Which, u32),
    CloseAfter(u32),
}

/// What the mouse is doing to a panel.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Hand {
    Edge { which: Which, from: Option<f32>, start: f32, width: f32 },
    Header { which: Which, from: Option<Point>, at: Point, lifted: bool, right: bool },
}

#[derive(Debug, Default)]
pub struct Panels {
    /// The folded panel that is open over the board, and how far it has opened.
    peek: Option<Which>,
    peek_open: bool,
    peek_glide: Glide,
    /// Counts the pointer's comings and goings, so an old timer does nothing.
    visit: u32,
    hand: Option<Hand>,
    /// The room each panel takes on the left and on the right.
    room: [[Glide; 2]; 2],
}

fn msg(m: Msg) -> Message {
    Message::Panel(m)
}

/// Past a limit it gives a little, then less and less.
fn stretch(raw: f32, min: f32, max: f32) -> f32 {
    let give = |d: f32| 18.0 * (1.0 - 1.0 / (1.0 + d / 30.0));
    if raw > max {
        max + give(raw - max)
    } else if raw < min {
        min - give(min - raw)
    } else {
        raw
    }
}

impl Panels {
    pub fn busy(&self) -> bool {
        self.hand.is_some()
    }

    pub fn is_animating(&self, now: Instant) -> bool {
        self.peek_glide.is_animating(now) || self.room.iter().flatten().any(|g| g.is_animating(now))
    }

    /// `which` is being carried by its header.
    fn carried(&self, which: Which) -> bool {
        matches!(self.hand, Some(Hand::Header { which: h, lifted: true, .. }) if h == which)
    }
}

impl App {
    fn panel(&self, which: Which) -> &PanelPrefs {
        match which {
            Which::Boards => &self.prefs.boards_panel,
            Which::Activity => &self.prefs.activity_panel,
        }
    }

    fn panel_mut(&mut self, which: Which) -> &mut PanelPrefs {
        match which {
            Which::Boards => &mut self.prefs.boards_panel,
            Which::Activity => &mut self.prefs.activity_panel,
        }
    }

    /// There is no room for it, so it folds on its own.
    fn must_fold(&self, which: Which) -> bool {
        match which {
            Which::Boards => self.narrow(),
            Which::Activity => self.tight(),
        }
    }

    pub fn folded(&self, which: Which) -> bool {
        self.must_fold(which) || self.wants_fold(which)
    }

    /// Docs have their own say about the boards list.
    fn docs_boards(&self, which: Which) -> bool {
        which == Which::Boards && self.ctx.is_some() && self.tab == BoardTab::Docs
    }

    fn wants_fold(&self, which: Which) -> bool {
        if self.docs_boards(which) { !self.prefs.boards_open_in_docs } else { self.panel(which).folded }
    }

    fn set_folded(&mut self, which: Which, folded: bool) {
        if self.docs_boards(which) {
            self.prefs.boards_open_in_docs = !folded;
        } else {
            self.panel_mut(which).folded = folded;
        }
    }

    fn shown(&self, which: Which) -> bool {
        which == Which::Boards || (self.activity_open && self.ctx.is_some())
    }

    /// Its width when it is open.
    pub(super) fn open_width(&self, which: Which) -> f32 {
        let (min, max, _) = which.widths();
        match self.panels.hand {
            Some(Hand::Edge { which: w, width, .. }) if w == which => width,
            _ => self.panel(which).width.max(min).min(max),
        }
    }

    fn on_right(&self, which: Which) -> bool {
        match self.panels.hand {
            Some(Hand::Header { which: w, lifted: true, right, .. }) if w == which => right,
            _ => self.panel(which).right,
        }
    }

    /// What it takes beside the board in the end, without the gap.
    fn docked_width(&self, which: Which) -> f32 {
        if !self.shown(which) {
            0.0
        } else if self.folded(which) {
            STRIP
        } else {
            self.open_width(which)
        }
    }

    /// All the panels' room on one side, with their gaps.
    pub(super) fn side_width(&self, right: bool) -> f32 {
        let inside: f32 = BOTH.into_iter().filter(|w| self.on_right(*w) == right && self.shown(*w)).map(|w| self.docked_width(w) + GAP).sum();
        if inside > 0.0 { inside + GAP } else { 0.0 }
    }

    /// Width left for the board, its top bar and the docs.
    pub fn main_width(&self) -> f32 {
        self.size.width - self.side_width(false) - self.side_width(true)
    }

    /// Where a docked panel's box is.
    fn panel_at(&self, which: Which) -> Rectangle {
        // The boards list is outermost.
        let before = if which == Which::Activity && self.on_right(Which::Boards) == self.on_right(which) { self.docked_width(Which::Boards) + GAP } else { 0.0 };
        let w = self.docked_width(which);
        let x = if self.on_right(which) { self.size.width - GAP - before - w } else { GAP + before };
        Rectangle::new(Point::new(x, titlebar::HEIGHT), Size::new(w, (self.size.height - titlebar::HEIGHT - GAP).max(0.0)))
    }

    /// Open over the board: pointed at, or because something in it is being typed.
    pub fn peeking(&self, which: Which) -> bool {
        let naming = which == Which::Boards && matches!(self.editing, Editing::BoardName { .. } | Editing::NewBoard { .. });
        self.folded(which) && self.shown(which) && !self.panels.carried(which) && (naming || (self.panels.peek_open && self.panels.peek == Some(which)))
    }

    /// Lets every width follow what was just changed. `at_once`: without moving there.
    pub(super) fn settle_panels(&mut self, at_once: bool) {
        let now = Instant::now();
        let dragging = match self.panels.hand {
            Some(Hand::Edge { which, .. }) => Some(which),
            _ => None,
        };
        for which in BOTH {
            for right in [false, true] {
                let to = if self.on_right(which) == right { self.docked_width(which) } else { 0.0 };
                let g = &mut self.panels.room[which as usize][usize::from(right)];
                // An edge in the hand takes the panel along, except when that folds or unfolds it.
                if dragging == Some(which) && (to - g.target()).abs() < 60.0 {
                    g.steer(to);
                } else {
                    let ms = if to == 0.0 { LEAVES } else { GLIDE };
                    g.go(to, if at_once { 0 } else { ms }, now);
                }
            }
        }
        let open = BOTH.into_iter().find(|w| self.peeking(*w));
        if open.is_some() {
            self.panels.peek = open;
        }
        let (to, ms) = if open.is_some() { (1.0, 130) } else { (0.0, 100) };
        self.panels.peek_glide.go(to, if at_once { 0 } else { ms }, now);
    }

    /// Closes the panel that is open over the board. `false`: there was none.
    pub(super) fn close_peek(&mut self) -> bool {
        self.panels.visit += 1;
        std::mem::take(&mut self.panels.peek_open)
    }

    pub(super) fn panel_msg(&mut self, m: Msg) -> Task<Message> {
        let after = |d: Duration, m: Msg| Task::perform(async move { tokio::time::sleep(d).await }, move |_| msg(m.clone()));
        match m {
            Msg::GrabEdge(which) => {
                if !self.must_fold(which) {
                    let (start, width) = (self.docked_width(which), self.open_width(which));
                    self.panels.hand = Some(Hand::Edge { which, from: None, start, width });
                }
            }
            Msg::GrabHeader(which) => self.panels.hand = Some(Hand::Header { which, from: None, at: Point::ORIGIN, lifted: false, right: self.panel(which).right }),
            Msg::Move(p) => self.hand_moved(p),
            Msg::Release => {
                match self.panels.hand.take() {
                    Some(Hand::Edge { which, from: Some(_), width, .. }) => {
                        let (min, max, _) = which.widths();
                        // Folding keeps the width it had.
                        if !self.wants_fold(which) {
                            self.panel_mut(which).width = width.clamp(min, max);
                        }
                        self.save_prefs();
                    }
                    Some(Hand::Header { which, lifted: true, right, .. }) if self.panel(which).right != right => {
                        self.panel_mut(which).right = right;
                        self.save_prefs();
                    }
                    Some(Hand::Header { which: Which::Boards, lifted: false, .. }) => return self.menu_msg(menus::Msg::Toggle(menus::MenuId::Profile)),
                    _ => {}
                }
            }
            Msg::Cancel => {
                if let Some(Hand::Edge { which, start, .. }) = self.panels.hand.take() {
                    self.set_folded(which, start == STRIP);
                }
            }
            Msg::ResetWidth(which) => {
                self.panels.hand = None;
                self.panel_mut(which).width = which.widths().2;
                self.set_folded(which, false);
                self.save_prefs();
            }
            Msg::Pin(which) => {
                self.set_folded(which, !self.wants_fold(which));
                self.panels.peek_open = false;
                self.save_prefs();
            }
            Msg::OnStrip(which) => {
                if !self.peeking(which) && self.drag.is_idle() && !self.panels.busy() {
                    self.panels.visit += 1;
                    return after(OPENS, Msg::OpenAfter(which, self.panels.visit));
                }
            }
            // Once the panel is open it lies over the strip, and leaving the strip means nothing.
            Msg::OffStrip(which) => {
                if !self.peeking(which) {
                    self.panels.visit += 1;
                }
            }
            Msg::OnPanel => self.panels.visit += 1,
            Msg::OffPanel => {
                self.panels.visit += 1;
                return after(CLOSES, Msg::CloseAfter(self.panels.visit));
            }
            Msg::OpenAfter(which, n) => {
                if n == self.panels.visit {
                    (self.panels.peek, self.panels.peek_open) = (Some(which), true);
                }
            }
            Msg::Open(which) => {
                self.panels.visit += 1;
                (self.panels.peek, self.panels.peek_open) = (Some(which), true);
            }
            Msg::CloseAfter(n) if n == self.panels.visit => {
                // A menu of one of its rows, or a row in the hand, keeps it open.
                if self.menu.is_some() || !self.drag.is_idle() {
                    return after(CLOSES, Msg::CloseAfter(n));
                }
                self.panels.peek_open = false;
            }
            Msg::CloseAfter(_) => {}
        }
        Task::none()
    }

    fn hand_moved(&mut self, p: Point) {
        match self.panels.hand {
            Some(Hand::Edge { which, from, start, .. }) => {
                let x = from.unwrap_or(p.x);
                let (min, max, _) = which.widths();
                let raw = start + if self.panel(which).right { x - p.x } else { p.x - x };
                self.set_folded(which, raw < min - FOLD);
                self.panels.hand = Some(Hand::Edge { which, from: Some(x), start, width: stretch(raw, min, max) });
            }
            Some(Hand::Header { which, from, lifted, .. }) => {
                let from = from.unwrap_or(p);
                let lifted = lifted || from.distance(p) > super::drag::THRESHOLD;
                let right = if lifted { p.x > self.size.width / 2.0 } else { self.panel(which).right };
                if lifted {
                    self.panels.peek_open = false;
                }
                self.panels.hand = Some(Hand::Header { which, from: Some(from), at: p, lifted, right });
            }
            None => {}
        }
    }

    /// `main` with the panels beside it. Everything keeps its place in the row, so nothing loses its state.
    pub(super) fn beside<'a>(&'a self, main: Element<'a, Message>) -> Element<'a, Message> {
        let now = Instant::now();
        let room = |which: Which, right: bool| self.panels.room[which as usize][usize::from(right)].at(now);
        let outer = |right: bool| Space::new().width((room(Which::Boards, right) + room(Which::Activity, right)).min(GAP));
        let side = |which: Which, right: bool| -> Element<'a, Message> {
            let w = room(which, right);
            let here = w > 0.5 && self.on_right(which) == right;
            let edge = if here && self.shown(which) { self.edge(which) } else { Space::new().width(w.min(GAP)).into() };
            let inner: Element<'a, Message> = if here && self.panels.carried(which) {
                // Where it will land.
                container(container(Space::new()).width(w).height(Fill).style(theme::fill(alpha(tok().accent, 0.16), 20.0))).padding(Padding::ZERO.bottom(GAP)).into()
            } else if here {
                self.panel_box(which, w, self.folded(which))
            } else {
                Space::new().width(w).into()
            };
            if right { row![edge, inner].into() } else { row![inner, edge].into() }
        };
        let all = row![
            outer(false),
            side(Which::Boards, false),
            side(Which::Activity, false),
            container(main).width(Fill).height(Fill),
            side(Which::Activity, true),
            side(Which::Boards, true),
            outer(true)
        ];
        container(all).height(Fill).style(theme::main_area).into()
    }

    /// The panel's surface, `w` wide, with its content at full width behind it while it slides.
    fn panel_box<'a>(&'a self, which: Which, w: f32, strip: bool) -> Element<'a, Message> {
        let content = match which {
            Which::Boards => sidebar::view(self, strip),
            Which::Activity => activity_panel::view(self, strip),
        };
        let full = if strip { STRIP } else { self.open_width(which) };
        let surface = container(container(content).width(full).height(Fill)).width(w).height(Fill).clip(true).style(|_| container::Style {
            background: Some(tok().panel.into()),
            border: iced::border::rounded(20.0),
            text_color: Some(tok().text),
            ..Default::default()
        });
        let body: Element<'a, Message> = if strip {
            mouse_area(surface).on_enter(msg(Msg::OnStrip(which))).on_exit(msg(Msg::OffStrip(which))).on_press(msg(Msg::Open(which))).interaction(mouse::Interaction::Pointer).into()
        } else {
            surface.into()
        };
        container(body).padding(Padding::ZERO.bottom(GAP)).height(Fill).into()
    }

    /// The gap beside a panel, whose grip lights up when pointed at.
    fn edge<'a>(&'a self, which: Which) -> Element<'a, Message> {
        if self.must_fold(which) {
            return Space::new().width(GAP).into();
        }
        let held = matches!(self.panels.hand, Some(Hand::Edge { which: h, .. }) if h == which);
        let grip = live(Space::new().width(GAP).height(Fill), |p, l| {
            let lit = l.hover.max(l.on);
            let (w, h) = (4.0, 34.0 + 14.0 * lit);
            let at = Rectangle::new(Point::new(p.bounds.center_x() - w / 2.0, p.bounds.center_y() - h / 2.0), Size::new(w, h));
            p.fill(at, 2.0, alpha(tok().accent, lit));
        })
        .hoverable()
        .on(held);
        mouse_area(grip).on_press(msg(Msg::GrabEdge(which))).on_release(msg(Msg::Release)).on_double_click(msg(Msg::ResetWidth(which))).interaction(mouse::Interaction::ResizingHorizontally).into()
    }

    /// How the board gives way to a panel over it: to which side (-1 to 1) and how dim.
    pub(super) fn covered(&self, now: Instant) -> (f32, f32) {
        let Some(which) = self.panels.peek.filter(|w| self.folded(*w) && self.shown(*w)) else { return (0.0, 0.0) };
        let t = self.panels.peek_glide.at(now);
        (if self.on_right(which) { -t } else { t }, t)
    }

    /// The folded panel that is open over the board, or a panel being carried to the other side.
    pub(super) fn floating_panel(&self) -> Option<Element<'_, Message>> {
        if let Some(Hand::Header { which, from: Some(from), at, lifted: true, .. }) = self.panels.hand {
            let (w, height) = (self.open_width(which), self.panel_at(which).height);
            // Held where it was grabbed.
            let left = if self.panel(which).right { self.size.width - GAP - w } else { GAP };
            let grab = Vector::new((from.x - left).clamp(0.0, w), from.y - titlebar::HEIGHT);
            let body = container(self.panel_box(which, w, false)).height(height + GAP);
            return Some(pin(float(body).scale(0.97)).x(at.x - grab.x).y(at.y - grab.y).into());
        }
        let which = self.panels.peek?;
        let t = self.panels.peek_glide.at(Instant::now());
        if !self.peeking(which) && (t < 0.01 || !self.folded(which) || !self.shown(which)) {
            return None;
        }
        let at = self.panel_at(which);
        let full = self.open_width(which).min(self.size.width - 2.0 * GAP);
        let w = STRIP + (full - STRIP) * t;
        let surface = container(self.panel_box(which, w, false)).height(at.height + GAP).id(crate::widgets::hold_scroll::COVERS);
        let shade = live(container(surface), move |p, _| {
            let seen = Rectangle::new(p.bounds.position(), Size::new(p.bounds.width, p.bounds.height - GAP));
            let shadow = Shadow { color: Color::from_rgba(0.0, 0.0, 0.0, 0.5 * t), offset: Vector::new(0.0, 8.0), blur_radius: 28.0 };
            p.quad(seen, iced::border::rounded(20.0), shadow, tok().panel.into());
        });
        let body = mouse_area(opaque(shade)).on_enter(msg(Msg::OnPanel)).on_exit(msg(Msg::OffPanel));
        let x = if self.on_right(which) { at.x + at.width - w } else { at.x };
        Some(pin(body).x(x.max(GAP)).y(at.y).into())
    }
}

/// `content` moves the panel when it's dragged. A click on the boards list's opens the choice of profiles.
pub fn grip<'a>(which: Which, content: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    mouse_area(content).on_press(msg(Msg::GrabHeader(which))).on_release(msg(Msg::Release)).interaction(mouse::Interaction::Grab).into()
}

/// Folds or unfolds a panel, if there's room for that.
pub fn fold_button(app: &App, which: Which) -> Option<Element<'_, Message>> {
    let (icon, hint) = if app.wants_fold(which) { ("pin", "Keep it open") } else { ("pin-off", "Fold it into a strip") };
    (!app.must_fold(which)).then(|| round_in(icon, hint, SOFT, 26.0, Some(msg(Msg::Pin(which)))))
}

/// A panel's header, which is also its handle: its icon and name, then its buttons.
pub fn head<'a>(app: &'a App, which: Which, icon: &str, name: &'a str, strip: bool, more: Option<Element<'a, Message>>) -> Element<'a, Message> {
    let g = glyph(icon);
    let spot = live(Space::new().width(STRIP).height(ts(38.0)), move |p, _| p.icon(&g, p.bounds.center(), ts(17.0), SOFT, 0.0));
    if strip {
        return spot.into();
    }
    let line = row![spot, container(text(name).size(ts(14.0)).font(MEDIUM)).width(Fill), fold_button(app, which), more].spacing(2).align_y(Alignment::Center);
    grip(which, container(line).padding(Padding::ZERO.right(8)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::fit::DEFAULT;
    use crate::app::tests::test_app;
    use crate::prefs::Prefs;

    fn send(app: &mut App, m: Msg) {
        let _ = app.update(msg(m));
    }
    fn drag(app: &mut App, from: (f32, f32), to: (f32, f32)) {
        send(app, Msg::Move(from.into()));
        send(app, Msg::Move(to.into()));
    }
    fn resize(app: &mut App, w: f32) {
        let _ = app.update(Message::Window(titlebar::Msg::Resized(Size::new(w, 700.0))));
    }

    #[test]
    fn dragging_the_edge_resizes_and_folds_and_is_remembered() {
        let (d, mut app) = test_app();
        assert_eq!(app.main_width(), DEFAULT.width - 200.0 - 2.0 * GAP);
        send(&mut app, Msg::GrabEdge(Which::Boards));
        drag(&mut app, (215.0, 300.0), (275.0, 300.0));
        assert_eq!(app.docked_width(Which::Boards), 260.0, "it follows");
        assert_eq!(Prefs::load(d.path()).boards_panel.width, 200.0, "saved when let go");
        send(&mut app, Msg::Move(Point::new(900.0, 300.0)));
        let w = app.docked_width(Which::Boards);
        assert!(w > 360.0 && w < 380.0, "gives a little past the limit: {w}");
        send(&mut app, Msg::Release);
        assert_eq!(Prefs::load(d.path()).boards_panel.width, 360.0);

        send(&mut app, Msg::GrabEdge(Which::Boards));
        drag(&mut app, (375.0, 300.0), (60.0, 300.0));
        assert_eq!(app.docked_width(Which::Boards), STRIP);
        send(&mut app, Msg::Release);
        let p = Prefs::load(d.path()).boards_panel;
        assert!(p.folded && p.width == 360.0, "{p:?}");
        send(&mut app, Msg::GrabEdge(Which::Boards));
        drag(&mut app, (67.0, 300.0), (235.0, 300.0));
        send(&mut app, Msg::Release);
        assert_eq!(app.docked_width(Which::Boards), 220.0, "pulled open again");
        send(&mut app, Msg::ResetWidth(Which::Boards));
        assert_eq!(app.docked_width(Which::Boards), 200.0);
        let _ = app.view();
    }

    #[test]
    fn a_header_dragged_across_changes_sides() {
        let (d, mut app) = test_app();
        app.activity_open = true;
        send(&mut app, Msg::GrabHeader(Which::Boards));
        drag(&mut app, (80.0, 50.0), (1100.0, 80.0));
        assert!(app.on_right(Which::Boards), "the slot is already there");
        let _ = app.view();
        send(&mut app, Msg::Cancel);
        assert!(!app.on_right(Which::Boards));
        send(&mut app, Msg::GrabHeader(Which::Boards));
        drag(&mut app, (80.0, 50.0), (1100.0, 80.0));
        send(&mut app, Msg::Release);
        assert!(Prefs::load(d.path()).boards_panel.right);
        let (b, a) = (app.panel_at(Which::Boards), app.panel_at(Which::Activity));
        assert_eq!((b.x + b.width, a.x + a.width), (DEFAULT.width - GAP, b.x - GAP), "the boards list is outermost");
        assert_eq!(app.side_width(false), 0.0);
        // A click on the header is not a move.
        send(&mut app, Msg::GrabHeader(Which::Boards));
        drag(&mut app, (1200.0, 50.0), (1202.0, 50.0));
        send(&mut app, Msg::Release);
        assert!(app.on_right(Which::Boards));
    }

    #[test]
    fn a_strip_opens_when_pointed_at_and_stays_while_the_pointer_is_there() {
        let (_d, mut app) = test_app();
        send(&mut app, Msg::Pin(Which::Boards));
        assert!(app.folded(Which::Boards) && !app.peeking(Which::Boards));
        send(&mut app, Msg::OnStrip(Which::Boards));
        let n = app.panels.visit;
        send(&mut app, Msg::OffStrip(Which::Boards));
        send(&mut app, Msg::OpenAfter(Which::Boards, n));
        assert!(!app.peeking(Which::Boards), "only passing by");
        send(&mut app, Msg::OnStrip(Which::Boards));
        let n = app.panels.visit;
        send(&mut app, Msg::OpenAfter(Which::Boards, n));
        assert!(app.peeking(Which::Boards));
        // The panel now covers the strip; the two messages can come in either order.
        send(&mut app, Msg::OnPanel);
        send(&mut app, Msg::OffStrip(Which::Boards));
        send(&mut app, Msg::OffPanel);
        let n = app.panels.visit;
        send(&mut app, Msg::OnPanel);
        send(&mut app, Msg::CloseAfter(n));
        assert!(app.peeking(Which::Boards), "came back in time");
        let _ = app.view();
        send(&mut app, Msg::OffPanel);
        let n = app.panels.visit;
        send(&mut app, Msg::CloseAfter(n));
        assert!(!app.peeking(Which::Boards));
        send(&mut app, Msg::Open(Which::Boards));
        let _ = app.update(Message::Key(crate::app::keys::Action::Escape));
        assert!(!app.peeking(Which::Boards));
        send(&mut app, Msg::Open(Which::Boards));
        send(&mut app, Msg::Pin(Which::Boards));
        assert!(!app.folded(Which::Boards));
    }

    #[test]
    fn docs_fold_the_boards_list_and_remember_it_being_opened_there() {
        let (d, mut app) = test_app();
        let tab = |app: &mut App, t| drop(app.update(Message::Tab(t)));
        tab(&mut app, BoardTab::Docs);
        assert!(app.folded(Which::Boards));
        tab(&mut app, BoardTab::Board);
        assert!(!app.folded(Which::Boards), "leaving Docs brings it back");
        tab(&mut app, BoardTab::Docs);
        send(&mut app, Msg::Pin(Which::Boards));
        assert!(!app.folded(Which::Boards));
        tab(&mut app, BoardTab::Board);
        send(&mut app, Msg::Pin(Which::Boards));
        assert!(app.folded(Which::Boards));
        tab(&mut app, BoardTab::Docs);
        assert!(!app.folded(Which::Boards), "each place has its own");
        let saved = Prefs::load(d.path());
        assert!(saved.boards_open_in_docs && saved.boards_panel.folded);
    }

    #[test]
    fn small_windows_fold_both_and_growing_brings_them_back() {
        let (d, mut app) = test_app();
        app.activity_open = true;
        resize(&mut app, 620.0);
        assert!(app.folded(Which::Boards) && app.folded(Which::Activity));
        assert_eq!(app.main_width(), 620.0 - 2.0 * (STRIP + 2.0 * GAP));
        send(&mut app, Msg::GrabEdge(Which::Boards));
        assert!(!app.panels.busy(), "nothing to resize here");
        resize(&mut app, 1300.0);
        assert!(!app.folded(Which::Boards) && !app.folded(Which::Activity));
        assert!(!Prefs::load(d.path()).boards_panel.folded);
    }
}
