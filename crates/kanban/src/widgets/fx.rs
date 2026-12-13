//! The effects layer: sparks that fly on top of everything and ignore the mouse. They belong to no
//! control, so they outlive the button or window that started them.
use crate::app::anim;
use iced::advanced::widget::{Operation, Tree, tree};
use iced::advanced::{Clipboard, Layout, Shell, Widget, layout, mouse, overlay, renderer};
use iced::{Color, Element, Event, Length, Point, Rectangle, Renderer, Shadow, Size, Theme, Vector, window};
use std::cell::{Cell, RefCell};
use std::time::Instant;

/// More than this at once and new sparks are left out.
pub const MAX: usize = 300;

/// What to throw, and from where.
#[derive(Debug, Clone)]
pub struct Burst {
    /// Sparks start on the edge of this rectangle (a point is a rectangle without a size).
    pub from: Rectangle,
    pub colors: Vec<Color>,
    pub count: usize,
    /// Smallest and largest spark, px across.
    pub size: (f32, f32),
    /// Shortest and longest life, seconds.
    pub life: (f32, f32),
    /// How far they fly, px.
    pub reach: f32,
}

impl Burst {
    /// The sparks of a clicked badge.
    pub fn click(at: Point, color: Color) -> Burst {
        Burst { from: Rectangle::new(at, Size::ZERO), colors: vec![color, crate::theme::accent_light(), Color::WHITE], count: 14, size: (4.0, 7.0), life: (0.4, 0.5), reach: 46.0 }
    }
}

struct Spark {
    from: Point,
    to: Vector,
    size: f32,
    life: f32,
    color: Color,
    born: Instant,
}

thread_local! {
    static SPARKS: RefCell<Vec<Spark>> = const { RefCell::new(Vec::new()) };
    /// Bursts of clicks the app hasn't answered yet, with the failure count at the click.
    static WAITING: RefCell<Vec<(Burst, u32)>> = const { RefCell::new(Vec::new()) };
    static FAILURES: Cell<u32> = const { Cell::new(0) };
    static SEED: Cell<u32> = const { Cell::new(0x9e37_79b9) };
    /// The pointer in window coordinates (controls inside a scrolled area see it shifted).
    static POINTER: Cell<Option<Point>> = const { Cell::new(None) };
}

/// 0 to 1.
pub fn random() -> f32 {
    SEED.with(|s| {
        let mut x = s.get();
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        s.set(x);
        (x >> 8) as f32 / (1u32 << 24) as f32
    })
}

/// An action didn't work: clicks made just before it get no tick and no sparks.
pub fn failed() {
    FAILURES.with(|f| f.set(f.get().wrapping_add(1)));
}

/// How many actions have failed; unchanged since a click means the click worked.
pub fn failures() -> u32 {
    FAILURES.with(Cell::get)
}

/// Sparks for a click, once the app has handled it without failing.
pub fn on_success(b: Burst) {
    WAITING.with(|w| w.borrow_mut().push((b, failures())));
}

/// Sparks now.
pub fn burst(b: &Burst, now: Instant) {
    if !anim::on() || b.colors.is_empty() {
        return;
    }
    SPARKS.with(|s| {
        let mut s = s.borrow_mut();
        for _ in 0..b.count.min(MAX.saturating_sub(s.len())) {
            let angle = random() * std::f32::consts::TAU;
            let dir = Vector::new(angle.cos(), angle.sin());
            let r = b.from;
            let (w, h) = (r.width / 2.0, r.height / 2.0);
            // As far as the edge goes in that direction.
            let edge = if w > 0.0 && h > 0.0 { 1.0 / (dir.x.abs() / w).max(dir.y.abs() / h) } else { 0.0 };
            let from = r.center() + dir * edge;
            let far = b.reach * (0.45 + 0.55 * random());
            s.push(Spark {
                from,
                to: Vector::new(dir.x * far, dir.y * far + 6.0),
                size: b.size.0 + (b.size.1 - b.size.0) * random(),
                life: b.life.0 + (b.life.1 - b.life.0) * random(),
                color: b.colors[(random() * b.colors.len() as f32) as usize % b.colors.len()],
                born: now,
            });
        }
    });
}

/// How many sparks are flying.
#[cfg(test)]
pub fn flying() -> usize {
    SPARKS.with(|s| s.borrow().len())
}

/// `local`, a place seen by a control under the pointer (seen there at `cursor`), in window coordinates.
pub fn in_window(local: Point, cursor: Option<Point>) -> Point {
    match (POINTER.with(Cell::get), cursor) {
        (Some(real), Some(seen)) => local + (real - seen),
        _ => local,
    }
}

struct Layer<'a, M>(Element<'a, M>);

/// Wraps the whole window.
pub fn layer<'a, M: 'a>(content: impl Into<Element<'a, M>>) -> Element<'a, M> {
    Element::new(Layer(content.into()))
}

impl<M> Widget<M, Theme, Renderer> for Layer<'_, M> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Instant>()
    }
    fn state(&self) -> tree::State {
        tree::State::new(Instant::now())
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
        POINTER.with(|p| p.set(cursor.land().position()));
        self.0.as_widget_mut().update(&mut tree.children[0], event, layout.child(0), cursor, renderer, clipboard, shell, viewport);
        if let Event::Window(window::Event::RedrawRequested(now)) = event {
            *tree.state.downcast_mut::<Instant>() = *now;
            for (b, failures_then) in WAITING.with(|w| w.take()) {
                if failures_then == failures() {
                    burst(&b, *now);
                }
            }
            let left = SPARKS.with(|s| {
                let mut s = s.borrow_mut();
                s.retain(|s| now.saturating_duration_since(s.born).as_secs_f32() < s.life);
                s.len()
            });
            if left > 0 {
                shell.request_redraw();
            }
        }
    }
    fn mouse_interaction(&self, tree: &Tree, layout: Layout<'_>, cursor: mouse::Cursor, viewport: &Rectangle, renderer: &Renderer) -> mouse::Interaction {
        self.0.as_widget().mouse_interaction(&tree.children[0], layout.child(0), cursor, viewport, renderer)
    }
    fn draw(&self, tree: &Tree, renderer: &mut Renderer, theme: &Theme, style: &renderer::Style, layout: Layout<'_>, cursor: mouse::Cursor, viewport: &Rectangle) {
        use iced::advanced::Renderer as _;
        self.0.as_widget().draw(&tree.children[0], renderer, theme, style, layout.child(0), cursor, viewport);
        let now = *tree.state.downcast_ref::<Instant>();
        SPARKS.with(|s| {
            let s = s.borrow();
            if s.is_empty() {
                return;
            }
            renderer.with_layer(layout.bounds(), |renderer| {
                for s in s.iter() {
                    let t = (now.saturating_duration_since(s.born).as_secs_f32() / s.life).min(1.0);
                    let out = 1.0 - (1.0 - t).powi(3);
                    let size = s.size * (1.0 - 0.7 * t);
                    let at = s.from + s.to * out;
                    let quad = renderer::Quad {
                        bounds: Rectangle::new(Point::new(at.x - size / 2.0, at.y - size / 2.0), Size::new(size, size)),
                        border: iced::border::rounded(size / 2.0),
                        shadow: Shadow::default(),
                        snap: false,
                    };
                    renderer.fill_quad(quad, crate::theme::alpha(s.color, 1.0 - t * t));
                }
            });
        });
    }
    fn overlay<'b>(&'b mut self, tree: &'b mut Tree, layout: Layout<'b>, renderer: &Renderer, viewport: &Rectangle, translation: Vector) -> Option<overlay::Element<'b, M, Theme, Renderer>> {
        self.0.as_widget_mut().overlay(&mut tree.children[0], layout.child(0), renderer, viewport, translation)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn sparks_are_capped_and_need_animations() {
        let b = Burst { count: 1000, ..Burst::click(Point::ORIGIN, Color::WHITE) };
        anim::set_on(false);
        burst(&b, Instant::now());
        assert_eq!(flying(), 0);
        anim::set_on(true);
        burst(&b, Instant::now());
        assert_eq!(flying(), MAX);
    }

    #[test]
    fn a_click_that_fails_throws_nothing_and_sparks_end() {
        anim::set_on(true);
        let mut ui = iced_test::simulator::<(), Theme, Renderer>(layer(iced::widget::space()));
        let t = Instant::now();
        let mut frame = |at: Instant| {
            let _ = ui.simulate([Event::Window(window::Event::RedrawRequested(at))]);
        };
        on_success(Burst::click(Point::ORIGIN, Color::WHITE));
        failed();
        frame(t);
        assert_eq!(flying(), 0);
        on_success(Burst::click(Point::ORIGIN, Color::WHITE));
        frame(t);
        assert_eq!(flying(), 14);
        frame(t + Duration::from_millis(600));
        assert_eq!(flying(), 0);
    }
}
