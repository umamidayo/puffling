//! Around everything that can be dragged: it tells where it was taken hold of, falls into its place when
//! it is let go, gives a little when a neighbour lands, and throws sparks on reaching another column.
use super::fx;
use crate::app::anim::{self, Fall, Landing};
use iced::advanced::widget::{Operation, Tree, tree};
use iced::advanced::{Clipboard, Layout, Renderer as _, Shell, Widget, layout, mouse, overlay, renderer};
use iced::{Color, Element, Event, Length, Rectangle, Renderer, Size, Theme, Vector, window};
use std::time::{Duration, Instant};

/// Where something was taken hold of.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Grab {
    /// From its top left corner.
    pub at: Vector,
    /// Its place in the window.
    pub from: Rectangle,
    /// None of it is scrolled out of sight.
    pub whole: bool,
}

pub struct Carry<'a, M> {
    content: Element<'a, M>,
    on_grab: Box<dyn Fn(Grab) -> M + 'a>,
    fall: Option<Fall>,
    landing: Option<Landing>,
    nudge: Vector,
    key: u64,
}

pub fn carry<'a, M: 'a>(content: impl Into<Element<'a, M>>, on_grab: impl Fn(Grab) -> M + 'a) -> Carry<'a, M> {
    Carry { content: content.into(), on_grab: Box::new(on_grab), fall: None, landing: None, nudge: Vector::ZERO, key: 0 }
}

impl<M> Carry<'_, M> {
    /// What it is. When something else takes its place, nothing of how it looked carries over.
    pub fn key(mut self, id: &str) -> Self {
        self.key = super::hash(id);
        self
    }
    /// It was just let go.
    pub fn fall(mut self, f: Option<Fall>) -> Self {
        self.fall = f;
        self
    }
    /// It just reached another column.
    pub fn landing(mut self, l: Option<Landing>) -> Self {
        self.landing = l;
        self
    }
    pub fn nudge(mut self, by: Vector) -> Self {
        self.nudge = by;
        self
    }
}

#[derive(Default)]
struct State {
    key: u64,
    /// The fall and landing already begun.
    fell: Option<Instant>,
    landed: Option<Instant>,
    /// How far from its place it was let go, and when it set off.
    from: Option<(Vector, Instant)>,
    /// How much of that is left.
    left: f32,
}

impl<'a, M: 'a> Widget<M, Theme, Renderer> for Carry<'a, M> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }
    fn state(&self) -> tree::State {
        tree::State::new(State { key: self.key, ..Default::default() })
    }
    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }
    fn diff(&self, tree: &mut Tree) {
        if tree.state.downcast_ref::<State>().key != self.key {
            (tree.state, tree.children) = (self.state(), self.children());
            return;
        }
        // Cards change places, and this one's state may have been another card's.
        if self.fall.is_none() {
            tree.state.downcast_mut::<State>().from = None;
        }
        tree.diff_children(std::slice::from_ref(&self.content));
    }
    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }
    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &layout::Limits) -> layout::Node {
        let node = self.content.as_widget_mut().layout(&mut tree.children[0], renderer, limits);
        layout::Node::with_children(node.size(), vec![node])
    }
    fn operate(&mut self, tree: &mut Tree, layout: Layout<'_>, renderer: &Renderer, op: &mut dyn Operation) {
        self.content.as_widget_mut().operate(&mut tree.children[0], layout.child(0), renderer, op);
    }
    fn update(&mut self, tree: &mut Tree, event: &Event, layout: Layout<'_>, cursor: mouse::Cursor, renderer: &Renderer, clipboard: &mut dyn Clipboard, shell: &mut Shell<'_, M>, viewport: &Rectangle) {
        let bounds = layout.bounds();
        match event {
            // Before its content, which begins the drag.
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                if let Some(p) = cursor.position_over(bounds) {
                    let from = Rectangle::new(fx::in_window(bounds.position(), Some(p)), bounds.size());
                    shell.publish((self.on_grab)(Grab { at: p - bounds.position(), from, whole: bounds.is_within(viewport) }));
                }
            }
            Event::Window(window::Event::RedrawRequested(now)) => {
                let s = tree.state.downcast_mut::<State>();
                let pointer = cursor.land().position();
                if let Some(f) = self.fall
                    && s.fell != Some(f.at)
                {
                    s.fell = Some(f.at);
                    // Timed from the drop, so a card whose place in the list changes meanwhile doesn't fall twice.
                    s.from = pointer.filter(|_| anim::on()).map(|p| (p - f.grab - bounds.position(), f.at));
                }
                s.left = s.from.map_or(0.0, |(_, at)| 1.0 - anim::out(*now, at, Duration::from_millis(anim::FALL)));
                if s.left > 0.0 {
                    shell.request_redraw();
                } else {
                    s.from = None;
                    if let Some(l) = self.landing
                        && s.landed != Some(l.at)
                    {
                        s.landed = Some(l.at);
                        if bounds.intersects(viewport) && now.saturating_duration_since(l.at) < Duration::from_millis(2 * anim::FALL) {
                            let from = Rectangle::new(fx::in_window(bounds.position(), pointer), bounds.size());
                            let colors = vec![l.color, l.color, l.color, Color::WHITE];
                            fx::burst(&fx::Burst { from, colors, count: if l.last { 40 } else { 20 }, size: (1.5, 3.0), life: (0.3, 0.55), reach: 44.0 }, *now);
                            shell.request_redraw();
                        }
                    }
                }
            }
            _ => {}
        }
        self.content.as_widget_mut().update(&mut tree.children[0], event, layout.child(0), cursor, renderer, clipboard, shell, viewport);
    }
    fn mouse_interaction(&self, tree: &Tree, layout: Layout<'_>, cursor: mouse::Cursor, viewport: &Rectangle, renderer: &Renderer) -> mouse::Interaction {
        self.content.as_widget().mouse_interaction(&tree.children[0], layout.child(0), cursor, viewport, renderer)
    }
    fn draw(&self, tree: &Tree, renderer: &mut Renderer, theme: &Theme, style: &renderer::Style, layout: Layout<'_>, cursor: mouse::Cursor, viewport: &Rectangle) {
        let s = tree.state.downcast_ref::<State>();
        let draw = |r: &mut Renderer, viewport: &Rectangle| self.content.as_widget().draw(&tree.children[0], r, theme, style, layout.child(0), cursor, viewport);
        let by = s.from.map_or(Vector::ZERO, |(from, _)| from * s.left) + self.nudge;
        match s.from {
            // Over the cards it passes.
            Some(_) => renderer.with_layer(*viewport, |r| r.with_translation(by, |r| draw(r, &(*viewport - by)))),
            None if by != Vector::ZERO => renderer.with_translation(by, |r| draw(r, &(*viewport - by))),
            None => draw(renderer, viewport),
        }
    }
    fn overlay<'b>(&'b mut self, tree: &'b mut Tree, layout: Layout<'b>, renderer: &Renderer, viewport: &Rectangle, translation: Vector) -> Option<overlay::Element<'b, M, Theme, Renderer>> {
        self.content.as_widget_mut().overlay(&mut tree.children[0], layout.child(0), renderer, viewport, translation)
    }
}

impl<'a, M: 'a> From<Carry<'a, M>> for Element<'a, M> {
    fn from(c: Carry<'a, M>) -> Self {
        Element::new(c)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced::{Point, widget::{container, space}};
    use iced_test::simulator;

    #[test]
    fn a_neighbour_that_moves_up_does_not_roll() {
        use crate::widgets::live::live;
        let held = |id: &'static str, on| -> Element<'static, Grab> { carry(live(space().width(9).height(9), |_, _| {}).on(on), |g| g).key(id).into() };
        let mut tree = Tree::new(held("a", false));
        let fresh = |t: &Tree| t.state.downcast_ref::<State>().fell.is_none();
        tree.state.downcast_mut::<State>().fell = Some(Instant::now());
        tree.diff(held("a", true));
        assert!(!fresh(&tree), "the same one keeps its state");
        tree.diff(held("b", true));
        assert!(fresh(&tree));
    }

    #[test]
    fn it_says_where_it_was_taken_and_sparks_once_it_has_landed() {
        anim::set_on(true);
        let t = Instant::now();
        let landing = Landing { at: t, color: Color::WHITE, last: false };
        let body = carry(space().width(100).height(40), |g| g).fall(Some(Fall { at: t, grab: Vector::new(10.0, 10.0) })).landing(Some(landing));
        let mut ui = simulator::<Grab, Theme, Renderer>(fx::layer(container(body).padding(20)));
        ui.point_at(Point::new(50.0, 45.0));
        let mut frame = |ms| {
            let _ = ui.simulate([Event::Window(window::Event::RedrawRequested(t + Duration::from_millis(ms)))]);
            fx::flying()
        };
        assert_eq!((frame(0), frame(80)), (0, 0), "still falling");
        assert_eq!(frame(anim::FALL + 5), 20);
        assert_eq!(frame(anim::FALL + 10), 20, "only once");
        assert_eq!(frame(anim::FALL + 700), 0);
        let _ = ui.simulate(iced_test::simulator::click());
        let g = ui.into_messages().next().unwrap();
        assert_eq!((g.at, g.from.position(), g.whole), (Vector::new(30.0, 25.0), Point::new(20.0, 20.0), true));
    }
}
