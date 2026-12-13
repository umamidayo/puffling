//! Two things at the ends of one line; the second goes below the first when both don't fit.
use iced::advanced::widget::{Operation, Tree};
use iced::advanced::{Clipboard, Layout, Shell, Widget, layout, mouse, overlay, renderer};
use iced::{Element, Event, Fill, Length, Rectangle, Renderer, Shrink, Size, Theme, Vector};

struct Split<'a, M>([Element<'a, M>; 2], f32);

pub fn split<'a, M: 'a>(left: impl Into<Element<'a, M>>, right: impl Into<Element<'a, M>>, gap: f32) -> Element<'a, M> {
    Element::new(Split([left.into(), right.into()], gap))
}

impl<M> Widget<M, Theme, Renderer> for Split<'_, M> {
    fn children(&self) -> Vec<Tree> {
        self.0.iter().map(Tree::new).collect()
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(&self.0);
    }

    fn size(&self) -> Size<Length> {
        Size::new(Fill, Shrink)
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &layout::Limits) -> layout::Node {
        let (max, gap) = (limits.max().width, self.1);
        let mut lay = |i: usize| self.0[i].as_widget_mut().layout(&mut tree.children[i], renderer, &limits.loose());
        let (left, right) = (lay(0), lay(1));
        let (l, r) = (left.size(), right.size());
        let (left, right, height) = if l.width + gap + r.width <= max {
            let h = l.height.max(r.height);
            (left.move_to((0.0, (h - l.height) / 2.0)), right.move_to((max - r.width, (h - r.height) / 2.0)), h)
        } else {
            (left, right.move_to((0.0, l.height + gap)), l.height + gap + r.height)
        };
        layout::Node::with_children(Size::new(max, height), vec![left, right])
    }

    fn operate(&mut self, tree: &mut Tree, layout: Layout<'_>, renderer: &Renderer, op: &mut dyn Operation) {
        op.traverse(&mut |op| {
            for ((c, t), l) in self.0.iter_mut().zip(&mut tree.children).zip(layout.children()) {
                c.as_widget_mut().operate(t, l, renderer, op);
            }
        });
    }

    fn update(&mut self, tree: &mut Tree, event: &Event, layout: Layout<'_>, cursor: mouse::Cursor, renderer: &Renderer, clipboard: &mut dyn Clipboard, shell: &mut Shell<'_, M>, viewport: &Rectangle) {
        for ((c, t), l) in self.0.iter_mut().zip(&mut tree.children).zip(layout.children()) {
            c.as_widget_mut().update(t, event, l, cursor, renderer, clipboard, shell, viewport);
        }
    }

    fn mouse_interaction(&self, tree: &Tree, layout: Layout<'_>, cursor: mouse::Cursor, viewport: &Rectangle, renderer: &Renderer) -> mouse::Interaction {
        let each = self.0.iter().zip(&tree.children).zip(layout.children());
        each.map(|((c, t), l)| c.as_widget().mouse_interaction(t, l, cursor, viewport, renderer)).max().unwrap_or_default()
    }

    fn draw(&self, tree: &Tree, renderer: &mut Renderer, theme: &Theme, style: &renderer::Style, layout: Layout<'_>, cursor: mouse::Cursor, viewport: &Rectangle) {
        for ((c, t), l) in self.0.iter().zip(&tree.children).zip(layout.children()) {
            c.as_widget().draw(t, renderer, theme, style, l, cursor, viewport);
        }
    }

    fn overlay<'b>(&'b mut self, tree: &'b mut Tree, layout: Layout<'b>, renderer: &Renderer, viewport: &Rectangle, translation: Vector) -> Option<overlay::Element<'b, M, Theme, Renderer>> {
        overlay::from_children(&mut self.0, tree, layout, renderer, viewport, translation)
    }
}
