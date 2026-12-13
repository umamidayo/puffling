//! A short value that rolls from the old text to the new one when it changes.
use crate::app::anim;
use crate::theme::ts;
use iced::advanced::widget::{Tree, tree};
use iced::advanced::{Clipboard, Layout, Renderer as _, Shell, Widget, layout, mouse, renderer};
use iced::{Animation, Color, Element, Event, Font, Length, Point, Rectangle, Renderer, Size, Theme, Vector, alignment, window};
use std::time::Instant;

struct Roll<'a, M> {
    value: String,
    size: f32,
    font: Font,
    color: Color,
    text: Element<'a, M>,
}

/// One line of text; `size` at normal text size.
pub fn roll<'a, M: 'a>(value: impl Into<String>, size: f32, font: Font, color: Color) -> Element<'a, M> {
    let value = value.into();
    let text = iced::widget::text(value.clone()).size(ts(size)).font(font).color(color).wrapping(iced::widget::text::Wrapping::None).into();
    Element::new(Roll { value, size: ts(size), font, color, text })
}

struct State {
    value: String,
    old: String,
    now: Instant,
    turn: Animation<bool>,
}

impl<M> Widget<M, Theme, Renderer> for Roll<'_, M> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }
    fn state(&self) -> tree::State {
        tree::State::new(State { value: self.value.clone(), old: String::new(), now: Instant::now(), turn: anim::motion(true, 0) })
    }
    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.text)]
    }
    fn diff(&self, tree: &mut Tree) {
        let s = tree.state.downcast_mut::<State>();
        if s.value != self.value {
            s.now = Instant::now();
            s.old = std::mem::replace(&mut s.value, self.value.clone());
            s.turn = anim::motion(false, 220).go(true, s.now);
        }
        tree.diff_children(std::slice::from_ref(&self.text));
    }
    fn size(&self) -> Size<Length> {
        self.text.as_widget().size()
    }
    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &layout::Limits) -> layout::Node {
        self.text.as_widget_mut().layout(&mut tree.children[0], renderer, limits)
    }
    fn update(&mut self, tree: &mut Tree, event: &Event, _: Layout<'_>, _: mouse::Cursor, _: &Renderer, _: &mut dyn Clipboard, shell: &mut Shell<'_, M>, _: &Rectangle) {
        let s = tree.state.downcast_mut::<State>();
        if let Event::Window(window::Event::RedrawRequested(now)) = event {
            s.now = *now;
            if s.turn.is_animating(*now) {
                shell.request_redraw();
            }
        }
    }
    fn draw(&self, tree: &Tree, renderer: &mut Renderer, theme: &Theme, style: &renderer::Style, layout: Layout<'_>, cursor: mouse::Cursor, viewport: &Rectangle) {
        let s = tree.state.downcast_ref::<State>();
        let b = layout.bounds();
        if !s.turn.is_animating(s.now) {
            return self.text.as_widget().draw(&tree.children[0], renderer, theme, style, layout, cursor, viewport);
        }
        let Some(clip) = b.expand(1.0).intersection(viewport) else { return };
        let t = s.turn.interpolate(0.0, 1.0, s.now);
        renderer.with_layer(clip, |r| {
            r.with_translation(Vector::new(0.0, b.height * (1.0 - t)), |r| self.text.as_widget().draw(&tree.children[0], r, theme, style, layout, cursor, &Rectangle::INFINITE));
            use iced::advanced::text::{self, Renderer as _};
            let old = text::Text {
                content: s.old.clone(),
                bounds: Size::new(f32::INFINITY, b.height),
                size: self.size.into(),
                line_height: Default::default(),
                font: self.font,
                align_x: iced::widget::text::Alignment::Left,
                align_y: alignment::Vertical::Top,
                shaping: text::Shaping::Advanced,
                wrapping: text::Wrapping::None,
            };
            r.fill_text(old, Point::new(b.x, b.y - b.height * t), self.color, clip);
        });
    }
}
