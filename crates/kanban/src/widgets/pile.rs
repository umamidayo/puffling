//! The messages in the bottom right corner: the newest in front, older ones peeking out behind it. Pointing
//! at them fans them out, and one dragged sideways is thrown away.
use crate::app::anim;
use iced::advanced::widget::{Operation, Tree, tree};
use iced::advanced::{Clipboard, Layout, Renderer as _, Shell, Widget, layout, mouse, overlay, renderer};
use iced::{Animation, Element, Event, Length, Point, Rectangle, Renderer, Size, Theme, Transformation, Vector, window};
use std::time::Instant;

const MARGIN: f32 = 16.0;
/// How far an older message shows behind the one in front of it.
const PEEK: f32 = 12.0;
const GAP: f32 = 8.0;
const THROW: f32 = 70.0;
const FLY: f32 = 360.0;

pub struct Pile<'a, M> {
    /// Oldest first.
    items: Vec<(u64, Element<'a, M>)>,
    hold: fn(bool) -> M,
    throw: fn(u64) -> M,
}

/// `hold` tells whether the pointer is on the pile, `throw` that a message was dragged away.
pub fn pile<'a, M: 'a>(items: Vec<(u64, Element<'a, M>)>, hold: fn(bool) -> M, throw: fn(u64) -> M) -> Element<'a, M> {
    Element::new(Pile { items, hold, throw })
}

struct Slot {
    id: u64,
    enter: Animation<bool>,
    /// How far it is dragged aside, and the way back or out from there.
    dx: f32,
    back: Option<Animation<bool>>,
    out: Option<Animation<bool>>,
}

impl Slot {
    fn x(&self, now: Instant) -> f32 {
        let go = |a: &Option<Animation<bool>>| a.as_ref().map_or(0.0, |a| a.interpolate(0.0, 1.0, now));
        (1.0 - self.enter.interpolate(0.0, 1.0, now)) * FLY + self.dx * (1.0 - go(&self.back)) + self.dx.signum() * FLY * go(&self.out)
    }
    fn moving(&self, now: Instant) -> bool {
        self.enter.is_animating(now) || [&self.back, &self.out].into_iter().flatten().any(|a| a.is_animating(now))
    }
}

struct State {
    now: Instant,
    slots: Vec<Slot>,
    fan: Animation<bool>,
    /// The dragged message and where the pointer took it.
    grab: Option<(u64, f32)>,
}

/// Top edges of messages `heights` (oldest first) whose lowest edge is at `bottom`; `fan` from 0 (piled up) to 1.
fn tops(heights: &[f32], bottom: f32, fan: f32) -> Vec<f32> {
    let front = bottom - heights.last().copied().unwrap_or(0.0);
    let mut below = 0.0;
    let mut out: Vec<f32> = heights
        .iter()
        .rev()
        .enumerate()
        .map(|(behind, h)| {
            below += h + if behind > 0 { GAP } else { 0.0 };
            let piled = (front - PEEK * behind as f32).min(bottom - h);
            piled + (bottom - below - piled) * fan
        })
        .collect();
    out.reverse();
    out
}

impl<M> Pile<'_, M> {
    /// The part of the window the messages take up.
    fn area(layout: Layout<'_>) -> Option<Rectangle> {
        layout.children().map(|c| c.bounds()).reduce(|a, b| a.union(&b))
    }
}

impl<M> Widget<M, Theme, Renderer> for Pile<'_, M> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }
    fn state(&self) -> tree::State {
        tree::State::new(State { now: Instant::now(), slots: Vec::new(), fan: anim::motion(false, 140), grab: None })
    }
    fn children(&self) -> Vec<Tree> {
        Vec::new()
    }
    fn diff(&self, tree: &mut Tree) {
        let s = tree.state.downcast_mut::<State>();
        let mut old: Vec<(Slot, Tree)> = s.slots.drain(..).zip(tree.children.drain(..)).collect();
        for (id, item) in &self.items {
            let (slot, mut child) = match old.iter().position(|(o, _)| o.id == *id) {
                Some(i) => old.remove(i),
                None => (Slot { id: *id, enter: anim::motion(false, 200).go(true, Instant::now()), dx: 0.0, back: None, out: None }, Tree::new(item)),
            };
            child.diff(item);
            s.slots.push(slot);
            tree.children.push(child);
        }
        s.grab = s.grab.filter(|(id, _)| self.items.iter().any(|(i, _)| i == id));
    }
    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fill)
    }
    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &layout::Limits) -> layout::Node {
        if tree.children.len() != self.items.len() {
            self.diff(tree);
        }
        let size = limits.max();
        let s = tree.state.downcast_ref::<State>();
        let fan = s.fan.interpolate(0.0, 1.0, s.now);
        let inner = layout::Limits::new(Size::ZERO, Size::new(size.width - 2.0 * MARGIN, size.height));
        let nodes: Vec<_> = self.items.iter_mut().zip(&mut tree.children).map(|((_, e), t)| e.as_widget_mut().layout(t, renderer, &inner)).collect();
        let tops = tops(&nodes.iter().map(|n| n.size().height).collect::<Vec<_>>(), size.height - MARGIN, fan);
        layout::Node::with_children(size, nodes.into_iter().zip(tops).map(|(n, y)| { let x = size.width - MARGIN - n.size().width; n.move_to(Point::new(x, y)) }).collect())
    }
    fn operate(&mut self, tree: &mut Tree, layout: Layout<'_>, renderer: &Renderer, op: &mut dyn Operation) {
        for (((_, e), t), l) in self.items.iter_mut().zip(&mut tree.children).zip(layout.children()) {
            e.as_widget_mut().operate(t, l, renderer, op);
        }
    }
    fn update(&mut self, tree: &mut Tree, event: &Event, layout: Layout<'_>, cursor: mouse::Cursor, renderer: &Renderer, clipboard: &mut dyn Clipboard, shell: &mut Shell<'_, M>, viewport: &Rectangle) {
        // The front one first: it covers the others while they are piled up.
        for (((_, e), t), l) in self.items.iter_mut().zip(&mut tree.children).zip(layout.children()).rev() {
            e.as_widget_mut().update(t, event, l, cursor, renderer, clipboard, shell, viewport);
            if shell.is_event_captured() {
                break;
            }
        }
        let s = tree.state.downcast_mut::<State>();
        let over = s.grab.is_some() || Self::area(layout).is_some_and(|a| cursor.is_over(a));
        if s.fan.value() != over && !matches!(event, Event::Keyboard(_)) {
            s.now = s.now.max(Instant::now());
            s.fan = anim::motion(!over, 140).go(over, s.now);
            shell.publish((self.hold)(over));
            shell.invalidate_layout();
            shell.request_redraw();
        }
        match event {
            Event::Window(window::Event::RedrawRequested(now)) => {
                s.now = *now;
                if s.fan.is_animating(*now) || s.slots.iter().any(|x| x.moving(*now)) {
                    shell.invalidate_layout();
                    shell.request_redraw();
                }
                for x in s.slots.iter_mut().filter(|x| x.out.as_ref().is_some_and(|o| !o.is_animating(*now))) {
                    shell.publish((self.throw)(x.id));
                }
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) if !shell.is_event_captured() => {
                let hit = layout.children().zip(&mut s.slots).rev().find(|(l, _)| cursor.is_over(l.bounds()));
                if let (Some((_, x)), Some(p)) = (hit, cursor.position()) {
                    (x.dx, x.back) = (0.0, None);
                    s.grab = Some((x.id, p.x));
                    shell.capture_event();
                }
            }
            Event::Mouse(mouse::Event::CursorMoved { position }) => {
                if let Some((id, from)) = s.grab
                    && let Some(x) = s.slots.iter_mut().find(|x| x.id == id)
                {
                    x.dx = position.x - from;
                    shell.request_redraw();
                }
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                if let Some((id, _)) = s.grab.take()
                    && let Some(x) = s.slots.iter_mut().find(|x| x.id == id)
                {
                    let now = Instant::now();
                    let go = Some(anim::motion(false, 140).go(true, now));
                    if x.dx.abs() > THROW { x.out = go } else { x.back = go }
                    shell.request_redraw();
                }
            }
            _ => {}
        }
    }
    fn mouse_interaction(&self, tree: &Tree, layout: Layout<'_>, cursor: mouse::Cursor, viewport: &Rectangle, renderer: &Renderer) -> mouse::Interaction {
        if !Self::area(layout).is_some_and(|a| cursor.is_over(a)) {
            return mouse::Interaction::None;
        }
        let inner = self.items.iter().zip(&tree.children).zip(layout.children()).map(|(((_, e), t), l)| e.as_widget().mouse_interaction(t, l, cursor, viewport, renderer)).max();
        inner.unwrap_or_default().max(mouse::Interaction::Idle)
    }
    fn draw(&self, tree: &Tree, renderer: &mut Renderer, theme: &Theme, style: &renderer::Style, layout: Layout<'_>, cursor: mouse::Cursor, viewport: &Rectangle) {
        let s = tree.state.downcast_ref::<State>();
        let fan = s.fan.interpolate(0.0, 1.0, s.now);
        for (i, (((_, e), t), l)) in self.items.iter().zip(&tree.children).zip(layout.children()).enumerate() {
            let behind = (self.items.len() - 1 - i) as f32 * (1.0 - fan);
            let scale = 1.0 - 0.05 * behind;
            let b = l.bounds();
            let pin = Vector::new(b.center_x(), b.y);
            let to = Transformation::translate(pin.x + s.slots.get(i).map_or(0.0, |x| x.x(s.now)), pin.y) * Transformation::scale(scale) * Transformation::translate(-pin.x, -pin.y);
            renderer.with_layer(*viewport, |r| r.with_transformation(to, |r| e.as_widget().draw(t, r, theme, style, l, cursor, &Rectangle::INFINITE)));
        }
    }
    fn overlay<'b>(&'b mut self, _: &'b mut Tree, _: Layout<'b>, _: &Renderer, _: &Rectangle, _: Vector) -> Option<overlay::Element<'b, M, Theme, Renderer>> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn older_messages_peek_out_and_fan_out() {
        let piled = tops(&[50.0, 50.0, 50.0], 500.0, 0.0);
        assert_eq!(piled, [426.0, 438.0, 450.0], "each 12 px higher than the one in front");
        assert_eq!(tops(&[50.0, 50.0, 50.0], 500.0, 1.0), [334.0, 392.0, 450.0]);
        let tall = tops(&[90.0, 50.0], 500.0, 0.0);
        assert!(tall[0] + 90.0 <= 500.0, "a tall one behind stays above the bottom: {tall:?}");
    }
}
