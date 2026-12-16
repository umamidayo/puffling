//! The app's controls, all drawn over `Live`: action buttons, strips, dropdown fields, tiles, tick rows,
//! the switcher and the round tool buttons. Sizes are at normal text size and grow with it.
use super::cut::cut;
use super::fx::Burst;
use super::live::{Paint, glyph, live, poured};
use crate::app::anim::pop;
use crate::icons::{self, IconHandle};
use crate::theme::{MEDIUM, SOFT, accent_light, accent_soft, alpha, mix, on, resolve, ticked, tok, ts};
use iced::widget::tooltip::Position;
use iced::widget::{Space, column, container, row, text, tooltip};
use iced::{Alignment, Border, Color, Element, Fill, Font, Length, Padding, Point, Rectangle, Shadow, Size, Vector};
use std::borrow::Cow;
use std::path::Path;

/// How long a clicked button shows its tick.
const DONE: f32 = 0.9;

/// An action button: a dark rounded box with a round badge that lights when pointed at.
pub struct Action<M> {
    icon: &'static str,
    word: String,
    done: Option<&'static str>,
    main: bool,
    danger: bool,
    press: Option<M>,
}

pub fn action<M>(icon: &'static str, word: impl Into<String>) -> Action<M> {
    Action { icon, word: word.into(), done: None, main: false, danger: false, press: None }
}

impl<M> Action<M> {
    /// A click that works shows a tick and this word, and throws sparks.
    pub fn done(mut self, word: &'static str) -> Self {
        self.done = Some(word);
        self
    }
    /// The main button: its badge is always lit.
    pub fn main(mut self) -> Self {
        self.main = true;
        self
    }
    pub fn danger(mut self) -> Self {
        self.danger = true;
        self
    }
    pub fn on_press(mut self, m: M) -> Self {
        self.press = Some(m);
        self
    }
    pub fn on_press_maybe(mut self, m: Option<M>) -> Self {
        self.press = m;
        self
    }
}

impl<'a, M: Clone + 'a> From<Action<M>> for Element<'a, M> {
    fn from(a: Action<M>) -> Self {
        let (h, badge, pad) = (ts(38.0), ts(28.0), ts(5.0));
        let enabled = a.press.is_some();
        let color = if a.danger { resolve("red") } else { tok().accent };
        let (icon, tick) = (glyph(a.icon), glyph("check"));
        let label = container(text(a.word).size(ts(13.0)).font(MEDIUM).wrapping(text::Wrapping::None)).padding(Padding::ZERO.left(badge + pad * 2.0 + 2.0).right(ts(15.0))).height(h).align_y(Alignment::Center);
        let (done, main, danger) = (a.done, a.main, a.danger);
        let mut l = live(label, move |p, l| {
            let t = tok();
            let b = p.bounds;
            p.raised(b, ts(15.0), if enabled { mix(t.strip, t.text, 0.06 * l.hover) } else { alpha(t.strip, 0.6) }, 0.22);
            let at = Point::new(b.x + pad + badge / 2.0, b.center_y());
            let lit = if l.click.is_some() || (main && enabled) { 1.0 } else { l.hover };
            let fill = mix(t.badge, color, lit);
            p.circle(at, badge, if enabled { fill } else { alpha(fill, 0.5) });
            let ink = if danger { mix(color, on(color), lit) } else { mix(t.text, on(color), lit) };
            match (l.click, done) {
                (Some(s), Some(word)) => {
                    p.icon(&tick, at, ts(16.0) * pop(s / 0.13), on(color), 0.0);
                    p.label(word, Point::new(b.x + badge + pad * 2.0 + 2.0, b.center_y()), ts(13.0), MEDIUM, t.text, text::Alignment::Left);
                }
                _ => p.icon(&icon, at, ts(15.0), if enabled { ink } else { alpha(ink, 0.5) }, 0.0),
            }
        })
        .ink(move |_| if enabled { tok().text } else { alpha(tok().text, 0.45) })
        .on_press_maybe(a.press);
        if done.is_some() {
            l = l.after_click(DONE, true).sparks(move |b| vec![Burst::click(Point::new(b.x + pad + badge / 2.0, b.center_y()), color)]);
        }
        l.into()
    }
}

/// What stands in a round badge.
#[derive(Clone)]
pub struct Badge {
    pub icon: Option<IconHandle>,
    pub color: Color,
    /// In place of an icon: a person's.
    pub letter: Option<String>,
}

impl Badge {
    pub fn new(icon: &str, color: Color) -> Badge {
        Badge { icon: glyph(icon), color, letter: None }
    }
    pub fn letter(letter: String, color: Color) -> Badge {
        Badge { icon: None, color, letter: Some(letter) }
    }
    /// A type's, priority's or tag's own icon, or just its color.
    pub fn entry(e: &kanban_core::model::Entry, dir: &Path) -> Badge {
        Badge { icon: e.icon.as_deref().and_then(|i| icons::handle(i, dir)), color: resolve(&e.color), letter: None }
    }

    /// Draws the badge, `lit` from 0 (quiet) to 1 (in its color).
    fn draw(&self, p: &mut Paint<'_>, at: Point, across: f32, lit: f32, a: f32) {
        let t = tok();
        p.circle(at, across * (1.0 + 0.08 * lit), alpha(mix(t.badge, self.color, lit), a));
        match &self.icon {
            Some(_) => p.icon(&self.icon, at, across * 0.56 * (1.0 + 0.08 * lit), alpha(mix(mix(self.color, t.text, 0.35), on(self.color), lit), a), 0.16 * lit),
            None if self.letter.is_some() => {}
            None => p.circle(at, across * 0.36, alpha(mix(self.color, on(self.color), lit), a)),
        }
    }
}

/// One choice in a menu: a separate floating strip.
pub struct Strip<M> {
    pub label: String,
    /// A second, smaller line.
    pub note: String,
    pub badge: Badge,
    /// The current choice: lit, with a tick.
    pub on: bool,
    pub danger: bool,
    /// `None`: shown but can't be picked.
    pub press: Option<M>,
    /// − and + beside a number, instead of one press.
    pub steps: Option<(Option<M>, String, Option<M>)>,
}

impl<M> Strip<M> {
    pub fn new(label: impl Into<String>, badge: Badge, press: Option<M>) -> Strip<M> {
        Strip { label: label.into(), note: String::new(), badge, on: false, danger: false, press, steps: None }
    }
    pub fn on(mut self, on: bool) -> Self {
        self.on = on;
        self
    }
    pub fn note(mut self, note: String) -> Self {
        self.note = note;
        self
    }
    pub fn danger(mut self) -> Self {
        self.danger = true;
        self.badge.color = resolve("red");
        self
    }
}

pub fn strip_height() -> f32 {
    ts(42.0)
}

/// `lit`: the keyboard is on it. `nth`: its place in the opening order.
pub fn strip<'a, M: Clone + 'a>(s: Strip<M>, lit: bool, nth: usize) -> Element<'a, M> {
    let (h, badge, pad) = (strip_height(), ts(26.0), ts(8.0));
    let has_steps = s.steps.is_some();
    let line = |t: String, size: f32| cut(container(text(t.clone()).size(ts(size)).wrapping(text::Wrapping::None)).width(Fill).clip(true), t, ts(size), Font::with_name("Segoe UI"));
    let note = (!s.note.is_empty()).then(|| line(s.note, 11.0));
    let ink = if s.on { on(s.badge.color) } else { mix(s.badge.color, tok().text, 0.35) };
    let letter = s.badge.letter.clone().map(|l| text(l).size(badge * 0.43).font(MEDIUM).color(ink));
    let mut body = row![
        container(column![].push(letter)).center_x(badge + pad * 2.0),
        column![line(s.label, 13.0), note].width(Fill),
    ]
    .align_y(Alignment::Center)
    .height(h);
    if let Some((less, n, more)) = s.steps {
        body = body.push(round("minus", "Less", less)).push(container(text(n).size(ts(13.0)).font(MEDIUM)).center_x(ts(26.0))).push(round("plus", "More", more)).push(Space::new().width(pad));
    } else {
        body = body.push(Space::new().width(if s.on { ts(34.0) } else { ts(14.0) }));
    }
    let (enabled, danger, on_now, b) = (s.press.is_some() || has_steps, s.danger, s.on, s.badge);
    let tick = glyph("check");
    live(container(body).clip(true), move |p, l| {
        let t = tok();
        let hover = l.hover.max(if lit { 1.0 } else { 0.0 });
        let face = mix(if on_now { mix(t.strip, b.color, 0.22) } else { t.strip }, t.text, 0.07 * hover);
        let a = l.enter * if enabled { 1.0 } else { 0.6 };
        p.raised(p.bounds, ts(16.0), alpha(face, l.enter), 0.3 * l.enter);
        b.draw(p, Point::new(p.bounds.x + pad + badge / 2.0, p.bounds.center_y()), badge, if on_now { 1.0 } else { hover }, a);
        if on_now {
            p.icon(&tick, Point::new(p.bounds.x + p.bounds.width - ts(19.0), p.bounds.center_y()), ts(15.0), alpha(mix(b.color, Color::WHITE, 0.3), a), 0.0);
        }
    })
    .ink(move |l| alpha(if danger { mix(resolve("red"), Color::WHITE, 0.2) } else { tok().text }, l.enter * if enabled { 1.0 } else { 0.45 }))
    .shift(|l| Vector::new(0.0, -8.0 * (1.0 - l.enter)))
    .enter(10 * nth.min(12) as u64, 110)
    .hoverable()
    .on_press_maybe(s.press)
    .into()
}

/// A small filled button inside something bigger (a message's Undo).
pub fn small<'a, M: Clone + 'a>(word: impl text::IntoFragment<'a>, press: Option<M>) -> Element<'a, M> {
    live(container(text(word).size(ts(13.0)).font(MEDIUM).wrapping(text::Wrapping::None)).padding([0.0, ts(12.0)]).center_y(ts(30.0)), |p, l| {
        p.fill(p.bounds, ts(11.0), mix(tok().accent, Color::WHITE, 0.15 * l.hover));
    })
    .ink(|_| on(tok().accent))
    .on_press_maybe(press)
    .into()
}

/// One message of the pile; a long text makes it taller.
pub fn message<'a, M: Clone + 'a>(icon: &str, color: Color, words: &'a str, button: Option<Element<'a, M>>, bad: bool, close: M) -> Element<'a, M> {
    let (badge, pad) = (ts(30.0), ts(10.0));
    let body = row![
        Space::new().width(badge).height(ts(50.0)),
        container(text(words).size(ts(13.0)).line_height(1.25)).padding([ts(7.0), 0.0]).width(Fill),
        button,
        round("x", "Dismiss", Some(close)),
    ]
    .spacing(pad)
    .padding([0.0, pad])
    .align_y(Alignment::Center);
    let g = glyph(icon);
    live(container(body).width(ts(300.0)), move |p, _| {
        let t = tok();
        p.raised(p.bounds, ts(17.0), if bad { mix(t.dialog, resolve("red"), 0.28) } else { mix(t.strip, t.text, 0.04) }, 0.5);
        let at = Point::new(p.bounds.x + pad + badge / 2.0, p.bounds.center_y());
        p.circle(at, badge, color);
        p.icon(&g, at, badge * 0.56, on(color), 0.0);
    })
    .ink(|_| tok().text)
    .into()
}

/// A message that stays until it's dealt with: its buttons stand under the words. `lit`: the keyboard is on it.
pub fn message_card<'a, M: Clone + 'a>(icon: &str, color: Color, words: &'a str, buttons: Option<Element<'a, M>>, close: Option<M>, lit: bool) -> Element<'a, M> {
    let (badge, pad) = (ts(30.0), ts(10.0));
    let words = column![text(words).size(ts(13.0)).line_height(1.35)].push(buttons).spacing(8).width(Fill);
    let body = row![Space::new().width(badge), words].push(close.map(|m| round("x", "Done with this", Some(m)))).spacing(pad).padding(pad);
    let g = glyph(icon);
    live(container(body).width(ts(330.0)), move |p, _| {
        let t = tok();
        p.raised(p.bounds, ts(17.0), mix(t.strip, t.text, if lit { 0.1 } else { 0.02 }), 0.4);
        let at = Point::new(p.bounds.x + pad + badge / 2.0, p.bounds.y + pad + badge / 2.0);
        p.circle(at, badge, color);
        p.icon(&g, at, badge * 0.56, on(color), 0.0);
    })
    .ink(|_| tok().text)
    .into()
}

/// A small icon-only button with a round hover; `name` is its hint.
pub fn round<'a, M: Clone + 'a>(icon: &str, name: impl Into<Hint<'a>>, press: Option<M>) -> Element<'a, M> {
    round_in(icon, name, SOFT, 26.0, press)
}

pub fn round_in<'a, M: Clone + 'a>(icon: &str, name: impl Into<Hint<'a>>, color: Color, across: f32, press: Option<M>) -> Element<'a, M> {
    hint(dot(icon, color, across, press), name, Position::Bottom)
}

/// The button of `round_in` without a hint, for a place that gives it its own.
pub fn dot<'a, M: Clone + 'a>(icon: &str, color: Color, across: f32, press: Option<M>) -> Element<'a, M> {
    let (g, d, enabled) = (glyph(icon), ts(across), press.is_some());
    live(Space::new().width(d).height(d), move |p, l| {
        let at = p.bounds.center();
        p.circle(at, d, alpha(tok().text, 0.12 * l.hover));
        p.icon(&g, at, d * 0.56, if enabled { mix(color, tok().text, 0.5 * l.hover) } else { alpha(color, 0.4) }, 0.0);
    })
    .on_press_maybe(press)
    .into()
}

/// A closed dropdown: its current choice's badge and name. It flashes when the choice changes.
pub fn field<'a, M: Clone + 'a>(label: String, b: Badge, width: impl Into<Length>, open: bool, press: M) -> Element<'a, M> {
    let (h, badge, pad) = (ts(38.0), ts(24.0), ts(7.0));
    let chevron = glyph("chevron-down");
    let color = b.color;
    let body = container(text(label.clone()).size(ts(13.0)).wrapping(text::Wrapping::None)).padding(Padding::ZERO.left(badge + pad * 2.0).right(ts(30.0))).height(h).align_y(Alignment::Center).width(width).clip(true);
    live(body, move |p, l| {
        let t = tok();
        let flash = l.click.map_or(0.0, |s| (1.0 - s / 0.32).max(0.0));
        let r = p.bounds;
        p.raised(r, ts(15.0), mix(mix(t.strip, t.text, 0.06 * l.hover.max(l.on)), color, 0.45 * flash), 0.22);
        b.draw(p, Point::new(r.x + pad + badge / 2.0, r.center_y()), badge, l.hover.max(l.on).max(flash), 1.0);
        p.icon(&chevron, Point::new(r.x + r.width - ts(17.0), r.center_y()), ts(14.0), SOFT, std::f32::consts::PI * l.on);
    })
    .ink(|_| tok().text)
    .pulse(label, 0.32)
    .sparks(move |r| vec![Burst { count: 10, ..Burst::click(Point::new(r.x + pad + badge / 2.0, r.center_y()), color) }])
    .on(open)
    .on_press(press)
    .into()
}

/// An on/off setting. `note` explains it.
pub fn tile<'a, M: Clone + 'a>(icon: &str, name: &'a str, note: &'a str, on_now: bool, color: Color, press: M) -> Element<'a, M> {
    let state = if on_now { "On" } else { "Off" };
    let under = if note.is_empty() { state.to_string() } else { format!("{state} · {note}") };
    let under = text(under).size(ts(11.0)).color(if on_now { mix(tok().text, SOFT, 0.3) } else { SOFT });
    tile_with(icon, name, under, on_now, color, Some(press))
}

/// The same tile with anything `under` its name.
pub fn tile_with<'a, M: Clone + 'a>(icon: &str, name: &'a str, under: impl Into<Element<'a, M>>, on_now: bool, color: Color, press: Option<M>) -> Element<'a, M> {
    let (badge, pad) = (ts(34.0), ts(12.0));
    let body = container(column![text(name).size(ts(13.0)).font(MEDIUM), under.into()].spacing(2))
        .padding(Padding::from([8.0, pad]).left(badge + pad * 2.0))
        .width(Fill)
        .height(Length::Shrink)
        .align_y(Alignment::Center);
    let body = row![Space::new().height(ts(58.0)), body].align_y(Alignment::Center);
    let g = glyph(icon);
    live(body, move |p, l| {
        let t = tok();
        let base = mix(t.strip, t.text, 0.05 * l.hover);
        p.fill(p.bounds, ts(17.0), poured(mix(base, color, 0.36), base, l.on, false));
        let at = Point::new(p.bounds.x + pad + badge / 2.0, p.bounds.center_y());
        p.circle(at, badge, mix(t.badge, color, l.on));
        let wiggle = if on_now { (l.on * std::f32::consts::PI * 3.0).sin() * 0.3 * (1.0 - l.on) } else { 0.0 };
        p.icon(&g, at, badge * 0.54, mix(t.text, on(color), l.on), wiggle);
    })
    .ink(|_| tok().text)
    .ms(120, 320)
    .on(on_now)
    .on_press_maybe(press)
    .into()
}

/// Things side by side, `per_row` to a row, all equally wide.
pub fn grid<'a, M: 'a>(items: Vec<Element<'a, M>>, per_row: usize, gap: f32) -> Element<'a, M> {
    let mut rows = column![].spacing(gap);
    let mut items = items.into_iter().peekable();
    while items.peek().is_some() {
        let mut r = row![].spacing(gap).align_y(Alignment::Center);
        for _ in 0..per_row {
            r = r.push(match items.next() {
                Some(i) => container(i).width(Fill),
                None => container(Space::new()).width(Fill),
            });
        }
        rows = rows.push(r);
    }
    rows.into()
}

/// A round check circle in front of `content`; the row fills with color when ticked.
pub fn tick_row<'a, M: Clone + 'a>(item: &str, done: bool, content: impl Into<Element<'a, M>>, press: M) -> Element<'a, M> {
    let (across, pad) = (ts(22.0), ts(8.0));
    let body = row![Space::new().width(across + pad * 1.6).height(ts(36.0)), content.into()].align_y(Alignment::Center).padding(Padding::ZERO.right(pad));
    let tick = glyph("check");
    let circle = move |b: Rectangle| Point::new(b.x + pad + across / 2.0, b.center_y());
    live(body, move |p, l| {
        let t = tok();
        p.fill(p.bounds, ts(13.0), poured(ticked(), alpha(t.text, 0.05 * l.hover), l.on, true));
        let at = circle(p.bounds);
        let grown = if done { pop((l.on * 1.6).min(1.0)) } else { l.on };
        p.circle(at, across, mix(mix(t.muted, t.accent, l.hover), t.accent, l.on));
        p.circle(at, across - 4.0, if l.on < 1.0 { mix(t.dialog, t.accent, l.on) } else { t.accent });
        p.icon(&tick, at, ts(14.0) * grown.max(0.0), on(t.accent), 0.0);
    })
    .key(item)
    .ms(120, 260)
    .on(done)
    .sparks(move |b| {
        if done {
            return Vec::new();
        }
        let edge = Rectangle::new(Point::new(b.x + b.width - 4.0, b.y), Size::new(2.0, b.height));
        let small = |from: Rectangle, count| Burst { from, count, size: (2.5, 4.5), reach: 30.0, ..Burst::click(Point::ORIGIN, tok().accent) };
        vec![small(Rectangle::new(circle(b), Size::ZERO), 9), small(edge, 6)]
    })
    .on_press(press)
    .into()
}

/// One place to go to in a `switcher`.
pub struct Place<M> {
    pub icon: &'static str,
    pub name: String,
    pub on: bool,
    pub press: M,
}

/// Icons in a row; the current one widens to show its name.
pub fn switcher<'a, M: Clone + 'a>(places: Vec<Place<M>>) -> Element<'a, M> {
    let d = ts(38.0);
    let mut r = row![].spacing(4);
    for p in places {
        let (g, name) = (glyph(p.icon), p.name.clone());
        let body = row![Space::new().width(d).height(d), text(p.name).size(ts(13.0)).font(MEDIUM).wrapping(text::Wrapping::None), Space::new().width(ts(14.0))].align_y(Alignment::Center);
        let l = live(body, move |p, l| {
            let t = tok();
            let b = p.bounds;
            p.fill(b, ts(12.0), mix(mix(t.bg, t.strip, 0.6 + 0.4 * l.hover), accent_soft(), l.on));
            p.icon(&g, Point::new(b.x + d / 2.0, b.y + d / 2.0), ts(17.0), mix(mix(SOFT, t.text, l.hover), accent_light(), l.on), 0.0);
        })
        .ink(|l| alpha(tok().text, l.on))
        .ms(120, 200)
        .on(p.on)
        .collapsed(d)
        .on_press(p.press);
        r = r.push(hint(l, name, Position::Bottom));
    }
    r.into()
}

/// A round button of the top bar: gray and still until pointed at, then in its color with its name below.
pub fn tool<'a, M: Clone + 'a>(icon: &str, name: &'static str, count: usize, color: Color, active: bool, press: M) -> Element<'a, M> {
    marked(icon, name, (count, tok().accent), color, active, press)
}

/// A tool whose number has its own color.
pub fn marked<'a, M: Clone + 'a>(icon: &str, name: &'static str, (count, mark): (usize, Color), color: Color, active: bool, press: M) -> Element<'a, M> {
    let d = ts(38.0);
    let g = glyph(icon);
    live(Space::new().width(d).height(d), move |p, l| {
        let t = tok();
        let at = p.bounds.center();
        let lit = l.hover.max(l.on);
        p.circle(at, d, mix(t.tool, color, 0.24 * lit));
        p.icon(&g, at, ts(17.0), mix(Color::from_rgb8(0xa9, 0xaf, 0xc3), color, lit), 0.0);
        if l.hover > 0.0 && !name.is_empty() {
            p.label(name, Point::new(at.x, p.bounds.y + d + ts(9.0)), ts(11.0), MEDIUM, alpha(color, l.hover), text::Alignment::Center);
        }
        if count > 0 {
            let c = Point::new(at.x + d * 0.36, at.y - d * 0.36);
            p.circle(c, ts(16.0), mark);
            p.label(&count.to_string(), c, ts(10.0), MEDIUM, on(mark), text::Alignment::Center);
        }
    })
    .on(active)
    .on_press(press)
    .into()
}

/// A text box in its dark well, which gets a bright rim and a glow while typing. `bad`: a red rim, after one shake.
pub fn well<'a, M: Clone + 'a>(input: impl Into<Element<'a, M>>, bad: bool) -> Element<'a, M> {
    live(input, move |p, l| {
        let t = tok();
        let color = if bad { resolve("red") } else { t.accent };
        let rim = if bad { 1.0 } else { l.on };
        let border = Border { color: alpha(color, rim), width: 2.0 * rim, radius: (p.bounds.height / 2.0).min(15.0).into() };
        let glow = Shadow { color: alpha(color, 0.35 * l.on), offset: Vector::ZERO, blur_radius: 12.0 };
        p.quad(p.bounds, border, glow, mix(t.well, t.strip, 0.2 * l.hover + 0.25 * l.on).into());
    })
    .hoverable()
    .on_focus()
    .ms(90, 120)
    .pulse(bad, SHAKE)
    .shift(move |l| shake(l.click.filter(|_| bad)))
    .into()
}

pub const SHAKE: f32 = 0.26;

/// Where something is, `since` seconds into shaking its head once.
pub fn shake(since: Option<f32>) -> Vector {
    Vector::new(since.map_or(0.0, |s| (s / SHAKE * std::f32::consts::TAU * 2.5).sin() * 4.0 * (1.0 - s / SHAKE).max(0.0)), 0.0)
}

/// What a hint says: a few words, and the keys that do the same.
pub struct Hint<'a>(Cow<'a, str>, &'static str);

impl<'a> From<&'a str> for Hint<'a> {
    fn from(words: &'a str) -> Self {
        Hint(words.into(), "")
    }
}
impl From<String> for Hint<'_> {
    fn from(words: String) -> Self {
        Hint(words.into(), "")
    }
}
impl<'a> From<(&'a str, &'static str)> for Hint<'a> {
    fn from((words, keys): (&'a str, &'static str)) -> Self {
        Hint(words.into(), keys)
    }
}

/// Resting on `content` this long brings up its hint.
pub const HINT_AFTER: std::time::Duration = std::time::Duration::from_millis(450);

/// `content` with a small box of words beside it, once the pointer has rested there.
pub fn hint<'a, M: 'a>(content: impl Into<Element<'a, M>>, says: impl Into<Hint<'a>>, at: Position) -> Element<'a, M> {
    let Hint(words, keys) = says.into();
    let keys = (!keys.is_empty()).then(|| text(keys).size(ts(12.0)).color(SOFT));
    let says = container(row![text(words).size(ts(12.0))].push(keys).spacing(8)).padding([4, 8]).max_width(360).style(crate::theme::toast(false));
    tooltip(content, says, at).delay(HINT_AFTER).into()
}

/// A place with nothing in it yet: two faint cards, a short line, and the one button that helps.
pub fn nothing<'a, M: Clone + 'a>(line: &'a str, help: Option<Element<'a, M>>) -> Element<'a, M> {
    let cards = live(Space::new().width(120).height(58), |p, _| {
        let k = tok();
        for (x, y, a) in [(22.0, 0.0, 0.05), (0.0, 18.0, 0.09)] {
            let at = Rectangle::new(Point::new(p.bounds.x + x, p.bounds.y + y), Size::new(98.0, 38.0));
            p.fill(at, 12.0, mix(k.panel, k.text, a));
            p.fill(Rectangle::new(Point::new(at.x + 12.0, at.y + 12.0), Size::new(46.0, 6.0)), 3.0, mix(k.panel, k.text, a + 0.09));
        }
    });
    container(column![cards, text(line).size(ts(13.0)).color(SOFT)].push(help).spacing(12).align_x(Alignment::Center)).center_x(Length::Fill).padding([18, 8]).into()
}

/// The faint line a dialog's sections are told apart by: a small heading.
pub fn heading<'a, M: 'a>(t: &'a str) -> Element<'a, M> {
    text(t).size(ts(12.0)).font(MEDIUM).color(SOFT).into()
}
