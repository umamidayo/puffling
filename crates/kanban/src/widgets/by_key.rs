//! A column whose parts keep their state, such as the keyboard's focus, when others come and go between them.
//! iced's `keyed_column` takes a part that comes in the middle for one at the end.
use iced::advanced::widget::{Operation, Tree, tree};
use iced::advanced::{Clipboard, Layout, Shell, Widget, layout, mouse, overlay, renderer};
use iced::{Element, Event, Length, Rectangle, Renderer, Size, Theme, Vector};
use std::collections::HashMap;

struct ByKey<'a, M> {
    keys: Vec<u64>,
    column: Element<'a, M>,
}

/// `keys`: one for each part of `column`, all different.
pub fn by_key<'a, M: 'a>(keys: Vec<u64>, column: iced::widget::Column<'a, M>) -> Element<'a, M> {
    Element::new(ByKey { keys, column: column.into() })
}

impl<M> Widget<M, Theme, Renderer> for ByKey<'_, M> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Vec<u64>>()
    }
    fn state(&self) -> tree::State {
        tree::State::new(self.keys.clone())
    }
    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.column)]
    }
    fn diff(&self, tree: &mut Tree) {
        let keys = tree.state.downcast_mut::<Vec<u64>>();
        if *keys != self.keys {
            let parts = &mut tree.children[0].children;
            let mut old: HashMap<u64, Tree> = std::mem::replace(keys, self.keys.clone()).into_iter().zip(parts.drain(..)).collect();
            parts.extend(self.keys.iter().map(|k| old.remove(k).unwrap_or_else(Tree::empty)));
        }
        tree.diff_children(std::slice::from_ref(&self.column));
    }
    fn size(&self) -> Size<Length> {
        self.column.as_widget().size()
    }
    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &layout::Limits) -> layout::Node {
        self.column.as_widget_mut().layout(&mut tree.children[0], renderer, limits)
    }
    fn operate(&mut self, tree: &mut Tree, layout: Layout<'_>, renderer: &Renderer, op: &mut dyn Operation) {
        self.column.as_widget_mut().operate(&mut tree.children[0], layout, renderer, op);
    }
    fn update(&mut self, tree: &mut Tree, event: &Event, layout: Layout<'_>, cursor: mouse::Cursor, renderer: &Renderer, clipboard: &mut dyn Clipboard, shell: &mut Shell<'_, M>, viewport: &Rectangle) {
        self.column.as_widget_mut().update(&mut tree.children[0], event, layout, cursor, renderer, clipboard, shell, viewport);
    }
    fn mouse_interaction(&self, tree: &Tree, layout: Layout<'_>, cursor: mouse::Cursor, viewport: &Rectangle, renderer: &Renderer) -> mouse::Interaction {
        self.column.as_widget().mouse_interaction(&tree.children[0], layout, cursor, viewport, renderer)
    }
    fn draw(&self, tree: &Tree, renderer: &mut Renderer, theme: &Theme, style: &renderer::Style, layout: Layout<'_>, cursor: mouse::Cursor, viewport: &Rectangle) {
        self.column.as_widget().draw(&tree.children[0], renderer, theme, style, layout, cursor, viewport);
    }
    fn overlay<'b>(&'b mut self, tree: &'b mut Tree, layout: Layout<'b>, renderer: &Renderer, viewport: &Rectangle, translation: Vector) -> Option<overlay::Element<'b, M, Theme, Renderer>> {
        self.column.as_widget_mut().overlay(&mut tree.children[0], layout, renderer, viewport, translation)
    }
}
