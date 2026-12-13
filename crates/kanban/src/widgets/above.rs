//! A small bar that floats above the spot where the mouse was let go (or above the thing itself), without
//! taking the keyboard or any click that isn't on it.
use super::popup::EDGE;
use iced::advanced::widget::{Operation, Tree, tree};
use iced::advanced::{Clipboard, Layout, Shell, Widget, layout, mouse, overlay, renderer};
use iced::{Element, Event, Length, Point, Rectangle, Renderer, Size, Theme, Vector};

struct Above<'a, M> {
    content: Element<'a, M>,
    bar: Option<Element<'a, M>>,
}

/// Shows `bar` near `content` while there is one and the mouse button is up.
pub fn above<'a, M: 'a>(content: impl Into<Element<'a, M>>, bar: Option<Element<'a, M>>) -> Element<'a, M> {
    Element::new(Above { content: content.into(), bar })
}

#[derive(Default)]
struct State {
    down: bool,
    /// Where the mouse was let go, from the content's corner.
    at: Option<Vector>,
    /// A click elsewhere took the keyboard away.
    gone: bool,
}

/// The bar's corner: centered above `at`, below it when there's no room, always inside the window.
fn place(at: Point, size: Size, window: Size) -> Point {
    let y = if at.y - size.height - 14.0 >= EDGE { at.y - size.height - 14.0 } else { at.y + 22.0 };
    Point::new((at.x - size.width / 2.0).min(window.width - size.width - EDGE).max(EDGE), y.min(window.height - size.height - EDGE).max(EDGE))
}

impl<M> Widget<M, Theme, Renderer> for Above<'_, M> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }
    fn state(&self) -> tree::State {
        tree::State::new(State::default())
    }
    fn children(&self) -> Vec<Tree> {
        std::iter::once(&self.content).chain(&self.bar).map(Tree::new).collect()
    }
    fn diff(&self, tree: &mut Tree) {
        if self.bar.is_none() {
            tree.state.downcast_mut::<State>().gone = false;
        }
        let all: Vec<_> = std::iter::once(&self.content).chain(&self.bar).map(|c| c.as_widget()).collect();
        tree.diff_children(&all);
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
        self.content.as_widget_mut().update(&mut tree.children[0], event, layout.child(0), cursor, renderer, clipboard, shell, viewport);
        let s = tree.state.downcast_mut::<State>();
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                s.down = cursor.is_over(layout.bounds());
                s.gone = !s.down;
                shell.request_redraw();
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) if std::mem::take(&mut s.down) => {
                s.at = cursor.land().position().map(|p| p - layout.position());
                shell.request_redraw();
            }
            Event::Window(iced::window::Event::Unfocused) => s.down = false,
            _ => {}
        }
    }
    fn mouse_interaction(&self, tree: &Tree, layout: Layout<'_>, cursor: mouse::Cursor, viewport: &Rectangle, renderer: &Renderer) -> mouse::Interaction {
        self.content.as_widget().mouse_interaction(&tree.children[0], layout.child(0), cursor, viewport, renderer)
    }
    fn draw(&self, tree: &Tree, renderer: &mut Renderer, theme: &Theme, style: &renderer::Style, layout: Layout<'_>, cursor: mouse::Cursor, viewport: &Rectangle) {
        self.content.as_widget().draw(&tree.children[0], renderer, theme, style, layout.child(0), cursor, viewport);
    }
    fn overlay<'b>(&'b mut self, tree: &'b mut Tree, layout: Layout<'b>, renderer: &Renderer, viewport: &Rectangle, translation: Vector) -> Option<overlay::Element<'b, M, Theme, Renderer>> {
        let s = tree.state.downcast_ref::<State>();
        let b = layout.bounds() + translation;
        // Selected with the keyboard: above the middle of its first line.
        let at = b.position() + s.at.unwrap_or(Vector::new(b.width.min(300.0) / 2.0, 6.0));
        let seen = !s.down && !s.gone && viewport.contains(Point::new(at.x.clamp(viewport.x, viewport.x + viewport.width - 1.0), at.y));
        match &mut self.bar {
            Some(bar) if seen => Some(overlay::Element::new(Box::new(Over { bar, tree: &mut tree.children[1], at }))),
            _ => self.content.as_widget_mut().overlay(&mut tree.children[0], layout.child(0), renderer, viewport, translation),
        }
    }
}

struct Over<'a, 'b, M> {
    bar: &'b mut Element<'a, M>,
    tree: &'b mut Tree,
    at: Point,
}

impl<M> overlay::Overlay<M, Theme, Renderer> for Over<'_, '_, M> {
    fn layout(&mut self, renderer: &Renderer, window: Size) -> layout::Node {
        let limits = layout::Limits::new(Size::ZERO, Size::new(window.width - 2.0 * EDGE, window.height - 2.0 * EDGE));
        let node = self.bar.as_widget_mut().layout(self.tree, renderer, &limits);
        let at = place(self.at, node.size(), window);
        layout::Node::with_children(node.size(), vec![node]).move_to(at)
    }
    fn operate(&mut self, layout: Layout<'_>, renderer: &Renderer, op: &mut dyn Operation) {
        self.bar.as_widget_mut().operate(self.tree, layout.child(0), renderer, op);
    }
    fn update(&mut self, event: &Event, layout: Layout<'_>, cursor: mouse::Cursor, renderer: &Renderer, clipboard: &mut dyn Clipboard, shell: &mut Shell<'_, M>) {
        self.bar.as_widget_mut().update(self.tree, event, layout.child(0), cursor, renderer, clipboard, shell, &layout.bounds());
        // The text behind it must not take a click on the bar, or it would lose its selection.
        if matches!(event, Event::Mouse(mouse::Event::ButtonPressed(_))) && cursor.is_over(layout.bounds()) {
            shell.capture_event();
        }
    }
    fn mouse_interaction(&self, layout: Layout<'_>, cursor: mouse::Cursor, renderer: &Renderer) -> mouse::Interaction {
        if !cursor.is_over(layout.bounds()) {
            return mouse::Interaction::None;
        }
        self.bar.as_widget().mouse_interaction(self.tree, layout.child(0), cursor, &layout.bounds(), renderer).max(mouse::Interaction::Idle)
    }
    fn draw(&self, renderer: &mut Renderer, theme: &Theme, style: &renderer::Style, layout: Layout<'_>, cursor: mouse::Cursor) {
        // Room around it for its shadow.
        self.bar.as_widget().draw(self.tree, renderer, theme, style, layout.child(0), cursor, &layout.bounds().expand(30.0));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bar_stays_in_the_window_and_off_the_text() {
        let (size, window) = (Size::new(260.0, 42.0), Size::new(620.0, 520.0));
        assert_eq!(place(Point::new(300.0, 200.0), size, window), Point::new(170.0, 144.0));
        assert_eq!(place(Point::new(10.0, 30.0), size, window), Point::new(EDGE, 52.0), "no room above");
        assert_eq!(place(Point::new(610.0, 515.0), size, window), Point::new(352.0, 459.0));
    }
}
