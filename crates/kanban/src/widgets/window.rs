//! A window over the app: it pops in over what dims behind it, and shrinks away when it closes. From the
//! moment it closes it takes no clicks, so nothing has to wait for it.
use crate::app::anim::{self, Glide};
use crate::theme::{alpha, tok};
use iced::advanced::widget::{Operation, Tree, tree};
use iced::advanced::{Clipboard, Layout, Renderer as _, Shell, Widget, layout, mouse, overlay, renderer};
use iced::{Color, Element, Event, Length, Point, Rectangle, Renderer, Size, Theme, Transformation, Vector, window};
use std::time::{Duration, Instant};

const OPENS: Duration = Duration::from_millis(170);
const CLOSES: Duration = Duration::from_millis(100);
const DIMS: u64 = 120;
/// A drawer's way in and out.
const SLIDES: Duration = Duration::from_millis(190);
/// How long a closed window has to stay around.
pub const GONE: Duration = Duration::from_millis(SLIDES.as_millis() as u64 + 20);
const DIM: f32 = 0.6;

pub struct Popup<'a, M> {
    dialog: Element<'a, M>,
    /// Another key is another window, which pops again.
    key: u64,
    open: bool,
    around: f32,
    leave: M,
    /// At the right, coming in from there, with nothing dimmed.
    drawer: bool,
}

/// `dialog` in the middle of the app, `around` away from its edges at least. A click beside it sends `leave`.
pub fn window<'a, M: Clone + 'a>(dialog: impl Into<Element<'a, M>>, key: u64, open: bool, around: f32, leave: M) -> Element<'a, M> {
    Element::new(Popup { dialog: dialog.into(), key, open, around, leave, drawer: false })
}

/// `content` beside the app's right edge, as high as the app.
pub fn drawer<'a, M: Clone + 'a>(content: impl Into<Element<'a, M>>, key: u64, open: bool, leave: M) -> Element<'a, M> {
    Element::new(Popup { dialog: content.into(), key, open, around: 10.0, leave, drawer: true })
}

struct State {
    key: u64,
    /// `None` until the first frame.
    since: Option<Instant>,
    closed: Option<Instant>,
    dim: Glide,
    now: Instant,
}

/// The size and how much is still covered, `t` (0 to 1) into opening.
fn opening(t: f32) -> (f32, f32) {
    let size = if t < 0.65 { 0.88 + 0.14 * (1.0 - (1.0 - t / 0.65).powi(2)) } else { 1.02 - 0.02 * ((t - 0.65) / 0.35) };
    (size, (1.0 - t).powi(2))
}

impl State {
    /// How much of a drawer is still or again out of sight.
    fn slid(&self) -> f32 {
        if !anim::on() {
            return 0.0;
        }
        let t = |from: Option<Instant>| from.map_or(0.0, |s| (self.now.saturating_duration_since(s).as_secs_f32() / SLIDES.as_secs_f32()).min(1.0));
        if self.closed.is_some() { t(self.closed).powi(2) } else { (1.0 - t(self.since)).powi(3) }
    }

    /// `None`: nothing of the window is left.
    fn look(&self) -> Option<(f32, f32)> {
        if !anim::on() {
            return Some((1.0, 0.0));
        }
        let t = |from: Option<Instant>, lasts: Duration| from.map_or(0.0, |s| (self.now.saturating_duration_since(s).as_secs_f32() / lasts.as_secs_f32()).min(1.0));
        if self.closed.is_some() {
            let t = t(self.closed, CLOSES);
            return (t < 1.0).then_some((1.0 - 0.06 * t, t));
        }
        Some(opening(t(self.since, OPENS)))
    }
}

impl<'a, M: Clone + 'a> Widget<M, Theme, Renderer> for Popup<'a, M> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }
    fn state(&self) -> tree::State {
        tree::State::new(State { key: self.key, since: None, closed: None, dim: Glide::default(), now: Instant::now() })
    }
    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.dialog)]
    }
    fn diff(&self, tree: &mut Tree) {
        let s = tree.state.downcast_mut::<State>();
        if s.key != self.key || (self.open && s.closed.is_some()) {
            (s.key, s.since, s.closed) = (self.key, None, None);
        }
        tree.diff_children(std::slice::from_ref(&self.dialog));
    }
    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fill)
    }
    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &layout::Limits) -> layout::Node {
        let all = limits.max();
        let room = Size::new((all.width - 2.0 * self.around).max(0.0), (all.height - 2.0 * self.around).max(0.0));
        let node = self.dialog.as_widget_mut().layout(&mut tree.children[0], renderer, &layout::Limits::new(Size::ZERO, room));
        let left = all.width - node.size().width;
        let at = Point::new(if self.drawer { left - self.around } else { left / 2.0 }, (all.height - node.size().height) / 2.0);
        layout::Node::with_children(all, vec![node.move_to(at)])
    }
    fn operate(&mut self, tree: &mut Tree, layout: Layout<'_>, renderer: &Renderer, op: &mut dyn Operation) {
        if self.open {
            op.container(Some(&iced::widget::Id::new(super::hold_scroll::COVERS)), layout.bounds());
            self.dialog.as_widget_mut().operate(&mut tree.children[0], layout.child(0), renderer, op);
        }
    }
    fn update(&mut self, tree: &mut Tree, event: &Event, layout: Layout<'_>, cursor: mouse::Cursor, renderer: &Renderer, clipboard: &mut dyn Clipboard, shell: &mut Shell<'_, M>, viewport: &Rectangle) {
        if let Event::Window(window::Event::RedrawRequested(now)) = event {
            let s = tree.state.downcast_mut::<State>();
            s.now = *now;
            if self.open {
                s.since.get_or_insert(*now);
            } else {
                s.closed.get_or_insert(*now);
            }
            s.dim.go(if self.open { 1.0 } else { 0.0 }, DIMS, *now);
            let from = if self.open { s.since } else { s.closed };
            if s.dim.is_animating(*now) || (anim::on() && from.is_some_and(|f| now.saturating_duration_since(f) < SLIDES)) {
                shell.request_redraw();
            }
        }
        if !self.open {
            return;
        }
        self.dialog.as_widget_mut().update(&mut tree.children[0], event, layout.child(0), cursor, renderer, clipboard, shell, viewport);
        if !shell.is_event_captured()
            && let Event::Mouse(mouse::Event::ButtonPressed(b)) = event
            && cursor.is_over(layout.bounds())
        {
            if *b == mouse::Button::Left && !cursor.is_over(layout.child(0).bounds()) {
                shell.publish(self.leave.clone());
            }
            shell.capture_event();
        }
    }
    fn mouse_interaction(&self, tree: &Tree, layout: Layout<'_>, cursor: mouse::Cursor, viewport: &Rectangle, renderer: &Renderer) -> mouse::Interaction {
        if !self.open {
            return mouse::Interaction::None;
        }
        // Never "none", which would let what is behind see the pointer.
        match self.dialog.as_widget().mouse_interaction(&tree.children[0], layout.child(0), cursor, viewport, renderer) {
            mouse::Interaction::None => mouse::Interaction::Idle,
            i => i,
        }
    }
    fn draw(&self, tree: &Tree, renderer: &mut Renderer, theme: &Theme, style: &renderer::Style, layout: Layout<'_>, cursor: mouse::Cursor, viewport: &Rectangle) {
        let s = tree.state.downcast_ref::<State>();
        if self.drawer {
            if !self.open && !anim::on() {
                return;
            }
            let dialog = layout.child(0);
            let to = Transformation::translate(s.slid() * (dialog.bounds().width + 2.0 * self.around), 0.0);
            let draw = |r: &mut Renderer| self.dialog.as_widget().draw(&tree.children[0], r, theme, style, dialog, cursor, viewport);
            return renderer.with_layer(*viewport, |r| r.with_transformation(to, draw));
        }
        let dim = if anim::on() { s.dim.at(s.now) } else { f32::from(u8::from(self.open)) };
        renderer.fill_quad(renderer::Quad { bounds: layout.bounds(), ..Default::default() }, alpha(Color::BLACK, DIM * dim));
        let Some((size, covered)) = s.look() else { return };
        let dialog = layout.child(0);
        let draw = |r: &mut Renderer| {
            self.dialog.as_widget().draw(&tree.children[0], r, theme, style, dialog, cursor, viewport);
            if covered > 0.01 {
                // iced can't draw a window see-through, so its contents fade into its own color.
                let quad = renderer::Quad { bounds: dialog.bounds(), border: iced::border::rounded(24.0), ..Default::default() };
                r.with_layer(*viewport, |r| r.fill_quad(quad, alpha(tok().dialog, covered)));
            }
        };
        if (size - 1.0).abs() < 0.001 {
            return draw(renderer);
        }
        let mid = dialog.bounds().center();
        let to = Transformation::translate(mid.x, mid.y) * Transformation::scale(size) * Transformation::translate(-mid.x, -mid.y);
        renderer.with_layer(*viewport, |r| r.with_transformation(to, draw));
    }
    fn overlay<'b>(&'b mut self, tree: &'b mut Tree, layout: Layout<'b>, renderer: &Renderer, viewport: &Rectangle, translation: Vector) -> Option<overlay::Element<'b, M, Theme, Renderer>> {
        if !self.open {
            return None;
        }
        self.dialog.as_widget_mut().overlay(&mut tree.children[0], layout.child(0), renderer, viewport, translation)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced::widget::{Space, button, stack, text};
    use iced_test::{Simulator, simulator};

    #[test]
    fn it_grows_past_its_size_and_settles() {
        assert_eq!(opening(0.0), (0.88, 1.0));
        assert!((opening(0.65).0 - 1.02).abs() < 1e-4);
        assert!((opening(1.0).0 - 1.0).abs() < 1e-4 && opening(1.0).1 == 0.0);
    }

    #[test]
    fn a_closed_window_lets_clicks_through_at_once() {
        let ui = |open| -> Simulator<'static, &'static str> {
            let under = button(Space::new().width(iced::Fill).height(iced::Fill)).on_press("under");
            simulator(stack![under, window(button(text("in")).on_press("in"), 1, open, 30.0, "leave")])
        };
        let click = |open, at| {
            let mut ui = ui(open);
            ui.point_at(at);
            let _ = ui.simulate(iced_test::simulator::click());
            ui.into_messages().collect::<Vec<_>>()
        };
        let (mid, beside) = (Point::new(512.0, 384.0), Point::new(20.0, 20.0));
        assert_eq!(click(true, mid), ["in"]);
        assert_eq!(click(true, beside), ["leave"]);
        assert_eq!((click(false, mid), click(false, beside)), (vec!["under"], vec!["under"]));
        let mut ui: Simulator<'_, &str> = simulator(drawer(button(Space::new().width(300).height(iced::Fill)).on_press("in"), 1, true, "leave"));
        for x in [1000.0, 600.0] {
            ui.point_at(Point::new(x, 20.0));
            let _ = ui.simulate(iced_test::simulator::click());
        }
        assert_eq!(ui.into_messages().collect::<Vec<_>>(), ["in", "leave"]);
    }
}
