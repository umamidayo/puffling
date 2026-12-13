//! Text that may be cut off, with all of it in a hint while it is.
use super::controls::hint;
use iced::advanced::widget::{Operation, Tree, tree};
use iced::advanced::{Clipboard, Layout, Shell, Widget, layout, mouse, overlay, renderer};
use iced::widget::{text, tooltip};
use iced::{Element, Event, Font, Length, Rectangle, Renderer, Size, Theme, Vector};

struct Cut<'a, M> {
    /// What shows, with its hint; then the words alone, only to know how long they are.
    parts: [Element<'a, M>; 2],
}

/// `content` shows `words` in `size` and `font` on one line, as far as they fit.
pub fn cut<'a, M: 'a>(content: impl Into<Element<'a, M>>, words: impl Into<String>, size: f32, font: Font) -> Element<'a, M> {
    let words = words.into();
    let whole = text(words.clone()).size(size).font(font).wrapping(text::Wrapping::None);
    Element::new(Cut { parts: [hint(content, words, tooltip::Position::Bottom), whole.into()] })
}

/// Whether something is cut off.
#[derive(Default)]
struct State(bool);

impl<M> Widget<M, Theme, Renderer> for Cut<'_, M> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }
    fn state(&self) -> tree::State {
        tree::State::new(State::default())
    }
    fn children(&self) -> Vec<Tree> {
        self.parts.iter().map(Tree::new).collect()
    }
    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(&self.parts);
    }
    fn size(&self) -> Size<Length> {
        self.parts[0].as_widget().size()
    }
    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &layout::Limits) -> layout::Node {
        let node = self.parts[0].as_widget_mut().layout(&mut tree.children[0], renderer, limits);
        let whole = self.parts[1].as_widget_mut().layout(&mut tree.children[1], renderer, &layout::Limits::new(Size::ZERO, Size::INFINITE));
        tree.state.downcast_mut::<State>().0 = whole.size().width > node.size().width + 0.5;
        layout::Node::with_children(node.size(), vec![node])
    }
    fn operate(&mut self, tree: &mut Tree, layout: Layout<'_>, renderer: &Renderer, op: &mut dyn Operation) {
        self.parts[0].as_widget_mut().operate(&mut tree.children[0], layout.child(0), renderer, op);
    }
    fn update(&mut self, tree: &mut Tree, event: &Event, layout: Layout<'_>, cursor: mouse::Cursor, renderer: &Renderer, clipboard: &mut dyn Clipboard, shell: &mut Shell<'_, M>, viewport: &Rectangle) {
        self.parts[0].as_widget_mut().update(&mut tree.children[0], event, layout.child(0), cursor, renderer, clipboard, shell, viewport);
    }
    fn mouse_interaction(&self, tree: &Tree, layout: Layout<'_>, cursor: mouse::Cursor, viewport: &Rectangle, renderer: &Renderer) -> mouse::Interaction {
        self.parts[0].as_widget().mouse_interaction(&tree.children[0], layout.child(0), cursor, viewport, renderer)
    }
    fn draw(&self, tree: &Tree, renderer: &mut Renderer, theme: &Theme, style: &renderer::Style, layout: Layout<'_>, cursor: mouse::Cursor, viewport: &Rectangle) {
        self.parts[0].as_widget().draw(&tree.children[0], renderer, theme, style, layout.child(0), cursor, viewport);
    }
    fn overlay<'b>(&'b mut self, tree: &'b mut Tree, layout: Layout<'b>, renderer: &Renderer, viewport: &Rectangle, translation: Vector) -> Option<overlay::Element<'b, M, Theme, Renderer>> {
        let cut = tree.state.downcast_ref::<State>().0;
        cut.then(|| self.parts[0].as_widget_mut().overlay(&mut tree.children[0], layout.child(0), renderer, viewport, translation)).flatten()
    }
}
