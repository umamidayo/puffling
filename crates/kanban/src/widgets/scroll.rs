//! Scrolling areas with the app's own bar: a thin capsule that grows and lights up when pointed at, and
//! gives a little when it hits an end. iced's scrollable does the scrolling; its own bar is invisible.
use crate::app::anim;
use crate::theme::{alpha, mix, tok};
use iced::advanced::widget::operation::Scrollable as Target;
use iced::advanced::widget::{Operation, Tree, tree};
use iced::advanced::{Clipboard, Layout, Renderer as _, Shell, Widget, layout, mouse, overlay, renderer};
use iced::widget::{Scrollable, scrollable};
use iced::{Animation, Color, Element, Event, Length, Rectangle, Renderer, Size, Theme, Vector, window};
use std::time::Instant;

/// The bar's place along the edge, and the capsule's thickness at rest and when pointed at.
const EDGE: f32 = 14.0;
const THIN: f32 = 6.0;
const THICK: f32 = 13.0;
const CLEAR: f32 = 8.0;

/// `hold_scroll` draws the middle-click mark instead of iced.
const NO_MARK: scrollable::AutoScroll = scrollable::AutoScroll {
    background: iced::Background::Color(Color::TRANSPARENT),
    border: iced::Border { color: Color::TRANSPARENT, width: 0.0, radius: iced::border::Radius { top_left: 0.0, top_right: 0.0, bottom_right: 0.0, bottom_left: 0.0 } },
    shadow: iced::Shadow { color: Color::TRANSPARENT, offset: Vector::ZERO, blur_radius: 0.0 },
    icon: Color::TRANSPARENT,
};

pub fn scroll<'a, M: 'a>(area: Scrollable<'a, M, Theme, Renderer>) -> Element<'a, M> {
    let hidden = scrollable::Rail {
        background: None,
        border: Default::default(),
        scroller: scrollable::Scroller { background: Color::TRANSPARENT.into(), border: Default::default() },
    };
    Element::new(Scroll(area.style(move |t, s| scrollable::Style { vertical_rail: hidden, horizontal_rail: hidden, gap: None, auto_scroll: NO_MARK, ..scrollable::default(t, s) }).into()))
}

struct Scroll<'a, M>(Element<'a, M>);

/// One direction's capsule: where it starts and how long it is.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Capsule {
    at: f32,
    len: f32,
    /// At the start or the end.
    ends: (bool, bool),
}

/// `view` and `content` are lengths, `offset` how far it is scrolled. As iced places its own, so that dragging fits.
fn capsule(view: f32, content: f32, offset: f32) -> Option<Capsule> {
    if content <= view + 1.0 {
        return None;
    }
    let ratio = view / content;
    Some(Capsule { at: offset * ratio, len: (view * ratio).max(2.0), ends: (offset < 1.0, offset > content - view - 1.0) })
}

#[derive(Default)]
struct Read(Option<(Size, Vector)>);

impl Operation for Read {
    fn traverse(&mut self, _: &mut dyn FnMut(&mut dyn Operation)) {}
    fn scrollable(&mut self, _: Option<&iced::widget::Id>, _: Rectangle, content: Rectangle, translation: Vector, _: &mut dyn Target) {
        self.0 = Some((content.size(), translation));
    }
}

struct Bar {
    now: Option<Capsule>,
    lit: Animation<bool>,
    held: bool,
    /// When it last ran into an end.
    bump: Option<Instant>,
}

struct State {
    now: Instant,
    /// Vertical, horizontal.
    bars: [Bar; 2],
}

impl<M> Widget<M, Theme, Renderer> for Scroll<'_, M> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }
    fn state(&self) -> tree::State {
        let bar = || Bar { now: None, lit: anim::motion(false, 110), held: false, bump: None };
        tree::State::new(State { now: Instant::now(), bars: [bar(), bar()] })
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
        let bounds = layout.bounds();
        self.0.as_widget_mut().update(&mut tree.children[0], event, layout.child(0), cursor, renderer, clipboard, shell, viewport);
        let s = tree.state.downcast_mut::<State>();
        s.now = match event {
            Event::Window(window::Event::RedrawRequested(now)) => *now,
            _ => s.now.max(Instant::now()),
        };
        let mut read = Read::default();
        self.0.as_widget_mut().operate(&mut tree.children[0], layout.child(0), renderer, &mut read);
        let (content, by) = read.0.unwrap_or_default();
        let found = [capsule(bounds.height, content.height, by.y), capsule(bounds.width, content.width, by.x)];
        let at = cursor.position_in(bounds);
        let over = [at.is_some_and(|p| p.x > bounds.width - EDGE), at.is_some_and(|p| p.y > bounds.height - EDGE)];
        for ((bar, now), over) in s.bars.iter_mut().zip(found).zip(over) {
            let over = over && now.is_some();
            match event {
                Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => bar.held = over,
                Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => bar.held = false,
                _ => {}
            }
            if bar.lit.value() != (over || bar.held) {
                bar.lit = anim::motion(bar.lit.value(), 110).go(over || bar.held, s.now);
                shell.request_redraw();
            }
            if bar.now != now {
                let hit = |c: Capsule, was: Capsule| (c.ends.0 && !was.ends.0) || (c.ends.1 && !was.ends.1);
                if anim::on() && now.zip(bar.now).is_some_and(|(c, was)| hit(c, was)) {
                    bar.bump = Some(s.now);
                }
                bar.now = now;
                shell.request_redraw();
            }
            bar.bump = bar.bump.filter(|b| s.now.saturating_duration_since(*b).as_secs_f32() < SQUEEZE);
            if bar.lit.is_animating(s.now) || bar.bump.is_some() {
                shell.request_redraw();
            }
        }
    }
    fn mouse_interaction(&self, tree: &Tree, layout: Layout<'_>, cursor: mouse::Cursor, viewport: &Rectangle, renderer: &Renderer) -> mouse::Interaction {
        self.0.as_widget().mouse_interaction(&tree.children[0], layout.child(0), cursor, viewport, renderer)
    }
    fn draw(&self, tree: &Tree, renderer: &mut Renderer, theme: &Theme, style: &renderer::Style, layout: Layout<'_>, cursor: mouse::Cursor, viewport: &Rectangle) {
        self.0.as_widget().draw(&tree.children[0], renderer, theme, style, layout.child(0), cursor, viewport);
        let s = tree.state.downcast_ref::<State>();
        let b = layout.bounds();
        let Some(clip) = b.intersection(viewport) else { return };
        if s.bars.iter().all(|bar| bar.now.is_none()) {
            return;
        }
        renderer.with_layer(clip, |r| {
            for (i, bar) in s.bars.iter().enumerate() {
                let Some(c) = bar.now else { continue };
                let lit = bar.lit.interpolate(0.0, 1.0, s.now);
                let thick = THIN + (THICK - THIN) * lit;
                // Running into an end squeezes it against that end.
                let t = bar.bump.map_or(0.0, |at| (s.now.saturating_duration_since(at).as_secs_f32() / SQUEEZE).min(1.0));
                let len = (c.len * (1.0 - 0.18 * (t * std::f32::consts::PI).sin())).max(thick);
                let at = if c.ends.1 { c.at + c.len - len } else { c.at };
                // Clear of the round corners a scrolled dialog has.
                let whole = if i == 0 { b.height } else { b.width };
                let fit = (whole - 2.0 * CLEAR).max(0.0) / whole;
                let (at, len) = (CLEAR + at * fit, len * fit);
                let inset = (EDGE - thick) / 2.0;
                let at = if i == 0 {
                    Rectangle { x: b.x + b.width - EDGE + inset, y: b.y + at, width: thick, height: len }
                } else {
                    Rectangle { x: b.x + at, y: b.y + b.height - EDGE + inset, width: len, height: thick }
                };
                let t = tok();
                r.fill_quad(renderer::Quad { bounds: at, border: iced::border::rounded(thick / 2.0), ..Default::default() }, mix(alpha(t.muted, 0.6), t.accent, lit));
            }
        });
    }
    fn overlay<'b>(&'b mut self, tree: &'b mut Tree, layout: Layout<'b>, renderer: &Renderer, viewport: &Rectangle, translation: Vector) -> Option<overlay::Element<'b, M, Theme, Renderer>> {
        self.0.as_widget_mut().overlay(&mut tree.children[0], layout.child(0), renderer, viewport, translation)
    }
}

/// How long the squeeze takes, in seconds.
const SQUEEZE: f32 = 0.24;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capsule_shows_the_visible_part() {
        assert_eq!(capsule(100.0, 100.0, 0.0), None, "everything fits");
        assert_eq!(capsule(100.0, 400.0, 0.0), Some(Capsule { at: 0.0, len: 25.0, ends: (true, false) }));
        assert_eq!(capsule(100.0, 400.0, 300.0), Some(Capsule { at: 75.0, len: 25.0, ends: (false, true) }));
    }
}
