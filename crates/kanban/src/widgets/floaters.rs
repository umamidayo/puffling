//! The faint cards that float on the screen without a board, and fly into a template's columns.
use crate::app::anim;
use crate::app::start::look;
use crate::theme::{self, MEDIUM, alpha, mix, resolve, tok, ts};
use iced::widget::canvas::{self, Action, Frame, Geometry, Path, Text};
use iced::{Color, Element, Event, Point, Rectangle, Renderer, Size, Theme, Vector, mouse, window};
use kanban_core::presets::Template;
use std::time::{Duration, Instant};

const HEIGHT: f32 = 250.0;
const FLY: f32 = 0.24;
/// At most 30 frames a second while it only bobs.
const FRAME: Duration = Duration::from_millis(33);
/// Where the cards rest, in shares of the stage, and their colors.
const REST: [(f32, f32, &str); 8] =
    [(0.03, 0.06, "violet"), (0.38, 0.0, "blue"), (0.72, 0.09, "pink"), (0.14, 0.34, "yellow"), (0.55, 0.32, "green"), (0.0, 0.62, "red"), (0.36, 0.66, "violet"), (0.74, 0.60, "blue")];

/// How many cards fly into each column.
fn cards_in(t: Template) -> &'static [usize] {
    match t {
        Template::Empty => &[],
        Template::Simple => &[3, 2, 1],
        Template::Bugs => &[3, 1, 2],
        Template::Week => &[2, 1, 2, 1, 1, 1],
        Template::Ideas => &[3, 1, 1, 2],
    }
}

/// `lit`: the template whose columns show. Less than its full height makes everything smaller.
pub fn floaters<'a, M: 'a>(lit: Option<Template>, width: f32, height: f32) -> Element<'a, M> {
    canvas::Canvas::new(Floaters { lit }).width(width).height(height.clamp(0.0, HEIGHT)).into()
}

struct Floaters {
    lit: Option<Template>,
}

#[derive(Debug, Clone, Copy)]
struct Spot {
    at: Rectangle,
    color: Color,
    seen: f32,
    /// 1 while it floats freely.
    free: f32,
}

#[derive(Default)]
pub struct State {
    lit: Option<Template>,
    /// Where the cards were when `lit` last changed.
    from: Vec<Spot>,
    since: Option<Instant>,
    now: Option<Instant>,
    /// Seconds of bobbing, which stands still while the window isn't in front.
    bobbed: f32,
    behind: bool,
}

fn columns(lit: Template, width: f32) -> Vec<(Rectangle, &'static str, Color)> {
    let all = lit.columns();
    let (n, gap) = (all.len().max(1) as f32, 10.0);
    let w = ((width - gap * (n - 1.0)) / n).min(176.0);
    let left = (width - w * n - gap * (n - 1.0)) / 2.0;
    let at = |i: usize| Rectangle::new(Point::new(left + i as f32 * (w + gap), 0.0), Size::new(w, HEIGHT));
    if all.is_empty() {
        return vec![(at(0), "Your first column", resolve(look(lit).1))];
    }
    all.iter().enumerate().map(|(i, (name, color))| (at(i), *name, resolve(color))).collect()
}

/// Where every card belongs.
fn spots(lit: Option<Template>, width: f32) -> Vec<Spot> {
    let rest = REST.map(|(x, y, c)| Spot { at: Rectangle::new(Point::new(x * width, 8.0 + y * HEIGHT), Size::new(126.0, 44.0)), color: resolve(c), seen: 0.8, free: 1.0 });
    let Some(t) = lit else { return rest.to_vec() };
    let cols = columns(t, width);
    let mut places = cards_in(t).iter().enumerate().flat_map(|(i, n)| (0..*n).map(move |k| (i, k)));
    rest.into_iter()
        .map(|r| match places.next() {
            Some((i, k)) => {
                let (col, _, color) = cols[i];
                Spot { at: Rectangle::new(Point::new(col.x + 8.0, 42.0 + k as f32 * 52.0), Size::new(col.width - 16.0, 44.0)), color, seen: 1.0, free: 0.0 }
            }
            None => Spot { seen: 0.0, free: 0.0, ..r },
        })
        .collect()
}

fn between(a: &Spot, b: &Spot, t: f32) -> Spot {
    let l = |x: f32, y: f32| x + (y - x) * t;
    Spot {
        at: Rectangle::new(Point::new(l(a.at.x, b.at.x), l(a.at.y, b.at.y)), Size::new(l(a.at.width, b.at.width), l(a.at.height, b.at.height))),
        color: mix(a.color, b.color, t.clamp(0.0, 1.0)),
        seen: l(a.seen, b.seen).clamp(0.0, 1.0),
        free: l(a.free, b.free).clamp(0.0, 1.0),
    }
}

impl State {
    /// How far the cards have flown, 0 to 1.
    fn flown(&self) -> f32 {
        match (self.since, self.now) {
            (Some(s), Some(n)) if anim::on() => (n.saturating_duration_since(s).as_secs_f32() / FLY).min(1.0),
            _ => 1.0,
        }
    }

    fn cards(&self, width: f32) -> Vec<Spot> {
        let to = spots(self.lit, width);
        let t = self.flown();
        if t >= 1.0 || self.from.len() != to.len() { to } else { self.from.iter().zip(&to).map(|(a, b)| between(a, b, anim::pop(t))).collect() }
    }
}

impl<M> canvas::Program<M> for Floaters {
    type State = State;

    fn update(&self, s: &mut State, event: &Event, bounds: Rectangle, _: mouse::Cursor) -> Option<Action<M>> {
        match event {
            Event::Window(window::Event::Unfocused) => s.behind = true,
            Event::Window(window::Event::Focused) => {
                s.behind = false;
                return Some(Action::request_redraw());
            }
            Event::Window(window::Event::RedrawRequested(now)) => {
                let passed = s.now.map_or(0.0, |n| now.saturating_duration_since(n).as_secs_f32());
                s.bobbed += passed.min(0.1);
                s.now = Some(*now);
                if self.lit != s.lit {
                    s.from = s.cards(bounds.width * HEIGHT / bounds.height.max(1.0));
                    (s.lit, s.since) = (self.lit, Some(*now));
                }
                return match () {
                    _ if !anim::on() => None,
                    _ if s.flown() < 1.0 => Some(Action::request_redraw()),
                    _ if s.lit.is_none() && !s.behind => Some(Action::request_redraw_at(*now + FRAME)),
                    _ => None,
                };
            }
            _ => {}
        }
        None
    }

    fn draw(&self, s: &State, renderer: &Renderer, _: &Theme, bounds: Rectangle, _: mouse::Cursor) -> Vec<Geometry> {
        let k = tok();
        let mut f = Frame::new(renderer, bounds.size());
        let scale = bounds.height / HEIGHT;
        if scale < 0.2 {
            return Vec::new();
        }
        f.scale(scale);
        let width = bounds.width / scale;
        if let Some(t) = s.lit {
            let seen = s.flown();
            for (at, name, _) in columns(t, width) {
                f.fill(&Path::rounded_rectangle(at.position(), at.size(), 17.0.into()), alpha(k.panel, seen));
                let size = (at.width / name.len() as f32 * 1.6).min(ts(13.0));
                f.fill_text(Text { content: name.into(), position: Point::new(at.x + 12.0, at.y + 12.0), color: alpha(k.text, seen), size: size.into(), font: MEDIUM, ..Text::default() });
            }
        }
        for (i, c) in s.cards(width).iter().enumerate().filter(|(_, c)| c.seen > 0.01) {
            // Each goes up and down in its own time, turning a little.
            let wave = (s.bobbed / 7.2 * std::f32::consts::TAU + i as f32 * 1.4).sin() * c.free;
            let turn = [-4.0f32, 3.0, -2.0, 5.0][i % 4].to_radians() * (0.7 + 0.3 * wave) * c.free;
            f.with_save(|f| {
                f.translate(Vector::new(c.at.center_x(), c.at.center_y() + wave * 6.5));
                f.rotate(turn);
                let corner = Point::new(-c.at.width / 2.0, -c.at.height / 2.0);
                let body = mix(k.card, c.color, 0.26 + 0.14 * (1.0 - c.free));
                f.fill(&Path::rounded_rectangle(corner, c.at.size(), 12.0.into()), theme::alpha(body, c.seen));
                let line = Size::new((c.at.width - 24.0) * 0.7, 8.0);
                f.fill(&Path::rounded_rectangle(corner + Vector::new(12.0, 12.0), line, 4.0.into()), alpha(mix(k.card, c.color, 0.55), c.seen));
            });
        }
        vec![f.into_geometry()]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use canvas::Program;

    #[test]
    fn every_template_has_room_for_its_cards() {
        for t in Template::ALL {
            assert_eq!(cards_in(t).len(), t.columns().len(), "{t:?}");
            assert!(cards_in(t).iter().sum::<usize>() <= REST.len());
            for w in [300.0, 560.0] {
                for c in spots(Some(t), w).iter().filter(|c| c.seen > 0.0) {
                    assert!(c.at.x >= 0.0 && c.at.x + c.at.width <= w + 0.5 && c.at.y + c.at.height <= HEIGHT, "{t:?} at {w}: {c:?}");
                }
            }
        }
    }

    /// The only thing that moves on its own, so it must stop when nobody can be looking.
    #[test]
    fn it_stands_still_behind_other_windows() {
        anim::set_on(true);
        let asks = |p: &Floaters, s: &mut State, e: Event| Program::<()>::update(p, s, &e, Rectangle::with_size(Size::new(560.0, HEIGHT)), mouse::Cursor::Unavailable).is_some();
        let frame = |at| Event::Window(window::Event::RedrawRequested(at));
        let (p, mut s, t0) = (Floaters { lit: None }, State::default(), Instant::now());
        assert!(asks(&p, &mut s, frame(t0)));
        asks(&p, &mut s, Event::Window(window::Event::Unfocused));
        assert!(!asks(&p, &mut s, frame(t0 + FRAME)));
        assert!(asks(&p, &mut s, Event::Window(window::Event::Focused)));
        // In its columns it doesn't bob either.
        let p = Floaters { lit: Some(Template::Simple) };
        assert!(asks(&p, &mut s, frame(t0 + FRAME * 2)), "flying");
        assert!(!asks(&p, &mut s, frame(t0 + Duration::from_secs(1))));
        anim::set_on(false);
        assert!(!asks(&Floaters { lit: None }, &mut s, frame(t0 + Duration::from_secs(2))), "animations off");
        anim::set_on(true);
    }
}
