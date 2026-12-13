//! Middle-click scrolling is iced's `auto_scroll`: it goes on until the next click. Browsers also stop
//! when the button is held, dragged and let go; wrapping the whole window in this adds that, and draws
//! the mark: a ring that leans where it goes, with a marble rolling inside.
use crate::app::anim;
use crate::theme::{CLAUDE, alpha, tok};
use iced::advanced::graphics::geometry::{self, Path, Stroke};
use iced::advanced::widget::{Operation, Tree, tree};
use iced::advanced::{Clipboard, Layout, Renderer as _, Shell, Widget, layout, mouse, overlay, renderer};
use iced::{Color, Element, Event, Length, Point, Rectangle, Renderer, Size, Theme, Vector, window};
use std::time::Instant;

/// Let go farther than this from the press, it was a drag (iced starts scrolling at the same distance).
const DRAGGED: f32 = 20.0;

const RING: f32 = 18.0;
const MARBLE: f32 = 9.0;
/// From here on it is at its furthest, px from the press.
const FAR: f32 = 160.0;

/// The mark, where the middle button went down.
struct Ring {
    at: Point,
    /// Whether there is anything to scroll to, sideways and up and down.
    ways: (bool, bool),
    /// From the press to the pointer, along those ways.
    pull: Vector,
    /// The marble's middle, from the ring's, and its speed.
    ball: Vector,
    speed: Vector,
    /// The marble's spots, on a ball of radius 1 whose third axis points at the viewer.
    spots: [[f32; 3]; 8],
    last: Option<Instant>,
}

impl Ring {
    fn new(at: Point, ways: (bool, bool)) -> Ring {
        // Spread evenly, so one is always in sight.
        let spots = std::array::from_fn(|i| {
            let z = 1.0 - (2.0 * i as f32 + 1.0) / 8.0;
            let (r, turn) = ((1.0 - z * z).sqrt(), i as f32 * 2.4);
            [r * turn.cos(), r * turn.sin(), z]
        });
        Ring { at, ways, pull: Vector::ZERO, ball: Vector::ZERO, speed: Vector::ZERO, spots, last: None }
    }

    fn pulled(&mut self, to: Point) {
        let by = to - self.at;
        self.pull = Vector::new(if self.ways.0 { by.x } else { 0.0 }, if self.ways.1 { by.y } else { 0.0 });
    }

    /// Which way it scrolls and how hard it is pulled, 0 to 1. iced doesn't scroll closer than `DRAGGED`.
    fn way(&self) -> Option<(Vector, f32)> {
        let far = self.pull.x.hypot(self.pull.y);
        (far >= DRAGGED).then(|| (self.pull * (1.0 / far), (far / FAR).min(1.0)))
    }

    /// One frame. `false`: it has come to rest.
    fn step(&mut self, now: Instant) -> bool {
        if !anim::on() {
            return false;
        }
        let dt = self.last.replace(now).map_or(0.016, |l| now.saturating_duration_since(l).as_secs_f32()).clamp(0.001, 0.04);
        let way = self.way();
        let push = way.map_or(Vector::ZERO, |(u, hard)| u * (250.0 + 1100.0 * hard));
        self.speed = (self.speed + (push - self.ball * 60.0) * dt) * (1.0 - 5.0 * dt);
        let before = self.ball;
        self.ball += self.speed * dt;
        // It bumps softly against the ring.
        let (room, far) = (RING - MARBLE - 1.5, self.ball.x.hypot(self.ball.y));
        if far > room {
            let out = self.ball * (1.0 / far);
            self.ball = out * room;
            let into = self.speed.x * out.x + self.speed.y * out.y;
            self.speed -= out * (into.max(0.0) * 1.45);
        }
        self.roll((self.ball - before) * (1.0 / MARBLE));
        if let Some((u, hard)) = way {
            self.roll(u * ((2.5 + 13.0 * hard) * dt));
        }
        way.is_some() || self.speed.x.hypot(self.speed.y) > 1.0 || self.ball.x.hypot(self.ball.y) > 0.2
    }

    /// Turns the marble so that its near side goes `by` (radians).
    fn roll(&mut self, by: Vector) {
        let angle = by.x.hypot(by.y);
        if angle < 1e-5 {
            return;
        }
        let (u, (sin, cos)) = (by * (1.0 / angle), angle.sin_cos());
        for s in &mut self.spots {
            let along = s[0] * u.x + s[1] * u.y;
            let (to, z) = (along * cos + s[2] * sin, s[2] * cos - along * sin);
            *s = [s[0] + u.x * (to - along), s[1] + u.y * (to - along), z];
        }
    }

    fn draw(&self, renderer: &mut Renderer) {
        use geometry::frame::Backend as _;
        use iced::advanced::graphics::geometry::Renderer as _;
        const HALF: f32 = 60.0;
        let k = tok();
        let mut f = renderer.new_frame(Rectangle::new(Point::new(0.0, 0.0), Size::new(2.0 * HALF, 2.0 * HALF)));
        let way = self.way();
        let (u, hard) = way.unwrap_or((Vector::new(1.0, 0.0), 0.0));
        let hard = if anim::on() { hard } else { 0.0 };
        f.push_transform();
        f.translate(Vector::new(HALF, HALF) + u * (11.0 * hard));
        f.push_transform();
        f.rotate(u.y.atan2(u.x));
        f.push_transform();
        f.scale_nonuniform(Vector::new(1.0 + 0.14 * hard, 1.0));
        let ring = Path::circle(Point::ORIGIN, RING);
        f.fill(&ring, k.panel);
        f.stroke(&ring, Stroke::default().with_width(2.0).with_color(k.accent));
        f.pop_transform();
        if way.is_some() {
            let from = RING * (1.0 + 0.14 * hard) + 5.0;
            let head = Path::new(|p| {
                p.move_to(Point::new(from + 10.0, 0.0));
                p.line_to(Point::new(from, -6.5));
                p.line_to(Point::new(from + 2.5, 0.0));
                p.line_to(Point::new(from, 6.5));
                p.close();
            });
            f.fill(&head, k.accent);
        }
        f.pop_transform();
        f.translate(self.ball);
        f.fill(&Path::circle(Point::ORIGIN, MARBLE), Color::WHITE);
        for s in self.spots.iter().filter(|s| s[2] > 0.0) {
            // Smaller towards the edge, where it turns away.
            let r = 2.6 * (0.35 + 0.65 * s[2]);
            f.fill(&Path::circle(Point::new(s[0] * (MARBLE - r), s[1] * (MARBLE - r)), r), alpha(CLAUDE, (s[2] * 4.0).min(1.0)));
        }
        f.pop_transform();
        let drawn = f.into_geometry();
        renderer.with_translation(Vector::new(self.at.x - HALF, self.at.y - HALF), |r| r.draw_geometry(drawn));
    }
}

/// Finds the scrolling area under a point of the window, and the ways it scrolls.
struct Under {
    at: Point,
    inside: Vector,
    next: Vector,
    found: Option<(bool, bool)>,
}

impl Operation for Under {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
        let was = self.inside;
        self.inside = was + std::mem::replace(&mut self.next, Vector::ZERO);
        operate(self);
        self.inside = was;
        self.next = Vector::ZERO;
    }
    fn container(&mut self, id: Option<&iced::widget::Id>, bounds: Rectangle) {
        // Over everything seen so far.
        if id == Some(&iced::widget::Id::new(COVERS)) && bounds.contains(self.at + self.inside) {
            self.found = None;
        }
    }
    fn scrollable(&mut self, _: Option<&iced::widget::Id>, bounds: Rectangle, content: Rectangle, translation: Vector, _: &mut dyn iced::advanced::widget::operation::Scrollable) {
        self.next = translation;
        if bounds.contains(self.at + self.inside) {
            self.found = Some((content.width > bounds.width + 0.5, content.height > bounds.height + 0.5));
        }
    }
}

#[cfg(test)]
thread_local! {
    /// The ways of the mark that shows.
    static SHOWN: std::cell::Cell<Option<(bool, bool)>> = const { std::cell::Cell::new(None) };
}

/// The id of a container that lies over the board.
pub const COVERS: &str = "covers";

#[derive(Default)]
struct State {
    /// Where the middle button went down.
    pressed: Option<Point>,
    ring: Option<Ring>,
}

struct HoldScroll<'a, M>(Element<'a, M>);

pub fn hold_scroll<'a, M: 'a>(content: impl Into<Element<'a, M>>) -> Element<'a, M> {
    Element::new(HoldScroll(content.into()))
}

impl<M> Widget<M, Theme, Renderer> for HoldScroll<'_, M> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::default())
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.0)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_ref(&self.0));
    }

    fn size(&self) -> Size<Length> {
        self.0.as_widget().size()
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &layout::Limits) -> layout::Node {
        let node = self.0.as_widget_mut().layout(&mut tree.children[0], renderer, limits);
        layout::Node::with_children(node.size(), vec![node])
    }

    fn operate(&mut self, tree: &mut Tree, layout: Layout<'_>, renderer: &Renderer, op: &mut dyn Operation) {
        self.0.as_widget_mut().operate(&mut tree.children[0], layout.child(0), renderer, op);
    }

    fn update(&mut self, tree: &mut Tree, event: &Event, layout: Layout<'_>, cursor: mouse::Cursor, renderer: &Renderer, clipboard: &mut dyn Clipboard, shell: &mut Shell<'_, M>, viewport: &Rectangle) {
        // What ends iced's scrolling ends the mark.
        let s = tree.state.downcast_mut::<State>();
        let ends = matches!(event, Event::Mouse(mouse::Event::ButtonPressed(_) | mouse::Event::WheelScrolled { .. }) | Event::Keyboard(_) | Event::Touch(_));
        let ended = ends && s.ring.take().is_some();
        if matches!(event, Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Middle)))
            && !ended
            && !shell.is_event_captured()
            && let Some(at) = cursor.position()
        {
            let mut under = Under { at, inside: Vector::ZERO, next: Vector::ZERO, found: None };
            self.0.as_widget_mut().operate(&mut tree.children[0], layout.child(0), renderer, &mut under);
            s.ring = under.found.map(|ways| Ring::new(at, ways));
        }
        if let Some(ring) = &mut s.ring {
            match event {
                Event::Mouse(mouse::Event::CursorMoved { position }) => {
                    ring.pulled(*position);
                    shell.request_redraw();
                }
                Event::Window(window::Event::RedrawRequested(now)) => {
                    if ring.step(*now) {
                        shell.request_redraw();
                    } else {
                        ring.last = None;
                    }
                }
                _ => {}
            }
        }
        #[cfg(test)]
        SHOWN.set(s.ring.as_ref().map(|r| r.ways));
        let mut send = |event: &Event| self.0.as_widget_mut().update(&mut tree.children[0], event, layout.child(0), cursor, renderer, clipboard, shell, viewport);
        send(event);
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Middle)) => s.pressed = cursor.land().position(),
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Middle)) => {
                if let (Some(from), Some(to)) = (s.pressed.take(), cursor.land().position())
                    && from.distance(to) > DRAGGED
                {
                    // Any wheel movement ends iced's scrolling; one of zero does nothing else.
                    s.ring = None;
                    send(&Event::Mouse(mouse::Event::WheelScrolled { delta: mouse::ScrollDelta::Pixels { x: 0.0, y: 0.0 } }));
                }
            }
            _ => {}
        }
    }

    fn mouse_interaction(&self, tree: &Tree, layout: Layout<'_>, cursor: mouse::Cursor, viewport: &Rectangle, renderer: &Renderer) -> mouse::Interaction {
        self.0.as_widget().mouse_interaction(&tree.children[0], layout.child(0), cursor, viewport, renderer)
    }

    fn draw(&self, tree: &Tree, renderer: &mut Renderer, theme: &Theme, style: &renderer::Style, layout: Layout<'_>, cursor: mouse::Cursor, viewport: &Rectangle) {
        self.0.as_widget().draw(&tree.children[0], renderer, theme, style, layout.child(0), cursor, viewport);
        if let Some(ring) = &tree.state.downcast_ref::<State>().ring {
            renderer.with_layer(*viewport, |r| ring.draw(r));
        }
    }

    fn overlay<'b>(&'b mut self, tree: &'b mut Tree, layout: Layout<'b>, renderer: &Renderer, viewport: &Rectangle, translation: Vector) -> Option<overlay::Element<'b, M, Theme, Renderer>> {
        self.0.as_widget_mut().overlay(&mut tree.children[0], layout.child(0), renderer, viewport, translation)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::tests::{add_card, test_app};
    use crate::app::{App, Message};
    use iced::Font;
    use iced::advanced::widget::Id;
    use iced::time::Duration;
    use iced_test::{Simulator, selector::Target};

    const START: Point = Point::new(400.0, 300.0);

    fn ui(app: &App) -> Simulator<'_, Message> {
        Simulator::with_size(iced::Settings { default_font: Font::with_name("Segoe UI"), ..Default::default() }, app.size, app.view())
    }

    fn full_board() -> (tempfile::TempDir, App) {
        let (d, mut app) = test_app();
        for i in 0..30 {
            add_card(&mut app, 0, &format!("card {i}"));
        }
        app.toasts.items.clear();
        app.size = iced::Size::new(620.0, 520.0);
        (d, app)
    }

    fn offset(ui: &mut Simulator<'_, Message>) -> Vector {
        match ui.find(Id::new("board")).unwrap() {
            Target::Scrollable { translation, .. } => translation,
            t => panic!("{t:?}"),
        }
    }

    fn middle(ui: &mut Simulator<'_, Message>, down: bool) {
        let b = mouse::Button::Middle;
        let _ = ui.simulate([Event::Mouse(if down { mouse::Event::ButtonPressed(b) } else { mouse::Event::ButtonReleased(b) })]);
    }

    fn move_to(ui: &mut Simulator<'_, Message>, p: Point) {
        ui.point_at(p);
        let _ = ui.simulate([Event::Mouse(mouse::Event::CursorMoved { position: p })]);
    }

    /// Draws for a tenth of a second; says whether the board moved.
    fn scrolls(ui: &mut Simulator<'_, Message>) -> bool {
        let (before, now) = (offset(ui), Instant::now());
        for ms in [0, 50, 100] {
            let _ = ui.simulate([Event::Window(window::Event::RedrawRequested(now + Duration::from_millis(ms)))]);
        }
        offset(ui) != before
    }

    #[test]
    fn middle_click_scrolls_both_ways_until_the_next_click() {
        let (_d, app) = full_board();
        let mut ui = ui(&app);
        move_to(&mut ui, START);
        middle(&mut ui, true);
        middle(&mut ui, false);
        assert_eq!(SHOWN.get(), Some((true, true)));
        assert!(!scrolls(&mut ui), "only once the pointer moves away");
        move_to(&mut ui, START + Vector::new(80.0, 80.0));
        assert!(scrolls(&mut ui));
        let at = offset(&mut ui);
        assert!(at.x > 0.0 && at.y > 0.0, "{at:?}");
        middle(&mut ui, true);
        middle(&mut ui, false);
        assert!(!scrolls(&mut ui));
    }

    #[test]
    fn the_mark_only_shows_where_something_scrolls() {
        let (_d, mut app) = full_board();
        app.size = iced::Size::new(1280.0, 800.0);
        let shown = |app: &App, at| {
            let mut ui = ui(app);
            move_to(&mut ui, at);
            middle(&mut ui, true);
            middle(&mut ui, false);
            let first = SHOWN.get();
            if first.is_some() {
                middle(&mut ui, true);
                assert_eq!(SHOWN.get(), None, "the next click ends it");
            }
            first
        };
        assert_eq!(shown(&app, START), Some((false, true)), "the columns fit beside each other");
        assert_eq!(shown(&app, Point::new(640.0, 60.0)), None, "the top bar");
        // A window covers the board, and Preferences have their own scrolling area.
        let _ = app.update(Message::OpenPrefs);
        assert_eq!(shown(&app, Point::new(20.0, 400.0)), None);
        assert!(shown(&app, Point::new(640.0, 400.0)).is_some());
    }

    #[test]
    fn the_marble_rolls_stays_inside_and_comes_to_rest() {
        anim::set_on(true);
        let mut r = Ring::new(START, (false, true));
        r.pulled(START + Vector::new(90.0, 200.0));
        let (way, hard) = r.way().unwrap();
        assert_eq!((way, hard), (Vector::new(0.0, 1.0), 1.0), "only down here");
        let was = r.spots;
        let mut t = Instant::now();
        let mut go = |r: &mut Ring, frames| (0..frames).fold(true, |_, _| {
            t += Duration::from_millis(16);
            let more = r.step(t);
            assert!(r.ball.x.hypot(r.ball.y) <= RING - MARBLE, "{:?}", r.ball);
            assert!(r.spots.iter().all(|s| (s.iter().map(|v| v * v).sum::<f32>() - 1.0).abs() < 0.01));
            more
        });
        assert!(go(&mut r, 60));
        assert!(r.ball.y > 3.0 && r.spots != was);
        r.pulled(START);
        assert!(!go(&mut r, 200), "no frames once it lies still");
        anim::set_on(false);
        r.pulled(START + Vector::new(0.0, 200.0));
        assert!(!go(&mut r, 1));
        anim::set_on(true);
    }

    #[test]
    fn letting_go_after_a_held_drag_stops() {
        let (_d, app) = full_board();
        let mut ui = ui(&app);
        move_to(&mut ui, START);
        middle(&mut ui, true);
        move_to(&mut ui, START + Vector::new(0.0, 80.0));
        assert!(scrolls(&mut ui));
        middle(&mut ui, false);
        assert!(!scrolls(&mut ui));
        // The next middle click starts again.
        middle(&mut ui, true);
        middle(&mut ui, false);
        move_to(&mut ui, START);
        assert!(scrolls(&mut ui));
    }
}
