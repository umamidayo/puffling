//! A menu floating over everything: next to the thing that opened it, or at a point, always inside the window.
use iced::advanced::widget::{Operation, Tree};
use iced::advanced::{Clipboard, Layout, Shell, Widget, layout, mouse, overlay, renderer};
use iced::keyboard::{self, Key, key::Named};
use iced::{Element, Event, Length, Point, Rectangle, Renderer, Size, Theme, Vector};

/// Space kept between a menu and the window's edges.
pub const EDGE: f32 = 8.0;
const GAP: f32 = 6.0;
/// With this much room under its opener a long list stays there, and scrolls.
const ENOUGH: f32 = 200.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum At {
    /// Under the opener, starting at its left edge (above it when there's too little room below).
    Below,
    /// The same, ending at its right edge.
    BelowEnd,
    Point(Point),
}

/// What the keyboard does to an open menu.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Press {
    Up,
    Down,
    Enter,
}

type KeyFn<'a, M> = Box<dyn Fn(Press) -> M + 'a>;

pub struct Menu<'a, M> {
    pub content: Element<'a, M>,
    pub at: At,
    /// Sent by a press outside the menu.
    pub close: M,
    pub key: KeyFn<'a, M>,
    /// Its choices lie next to each other, so Left and Right move too.
    pub across: bool,
}

struct Popup<'a, M> {
    anchor: Element<'a, M>,
    menu: Option<Menu<'a, M>>,
}

pub fn popup<'a, M: Clone + 'a>(anchor: impl Into<Element<'a, M>>, menu: Option<Menu<'a, M>>) -> Element<'a, M> {
    Element::new(Popup { anchor: anchor.into(), menu })
}

/// Whether a menu of `height` goes above its opener, and how tall it may be there. A list would rather be
/// shorter than leave its place under the opener; `whole` menus rather go where all of them shows.
fn room(from: Rectangle, height: f32, window: Size, whole: bool) -> (bool, f32) {
    let (below, above) = (window.height - from.y - from.height - GAP - EDGE, from.y - GAP - EDGE);
    let up = height > below && above > below && (below < ENOUGH || whole && height <= above);
    (up, if up { above } else { below })
}

/// Where a menu of `size` goes in `window`, opened by `from`.
fn place(at: At, from: Rectangle, size: Size, window: Size, up: bool) -> Point {
    let (x, y) = match at {
        At::Point(p) => (p.x, p.y),
        At::Below | At::BelowEnd => {
            let x = if at == At::Below { from.x } else { from.x + from.width - size.width };
            (x, if up { from.y - GAP - size.height } else { from.y + from.height + GAP })
        }
    };
    Point::new(x.min(window.width - size.width - EDGE).max(EDGE), y.min(window.height - size.height - EDGE).max(EDGE))
}

impl<M: Clone> Widget<M, Theme, Renderer> for Popup<'_, M> {
    fn children(&self) -> Vec<Tree> {
        let mut c = vec![Tree::new(&self.anchor)];
        c.extend(self.menu.as_ref().map(|m| Tree::new(&m.content)));
        c
    }
    fn diff(&self, tree: &mut Tree) {
        let mut c = vec![self.anchor.as_widget()];
        c.extend(self.menu.as_ref().map(|m| m.content.as_widget()));
        tree.diff_children(&c);
    }
    fn size(&self) -> Size<Length> {
        self.anchor.as_widget().size()
    }
    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &layout::Limits) -> layout::Node {
        let node = self.anchor.as_widget_mut().layout(&mut tree.children[0], renderer, limits);
        layout::Node::with_children(node.size(), vec![node])
    }
    fn operate(&mut self, tree: &mut Tree, layout: Layout<'_>, renderer: &Renderer, op: &mut dyn Operation) {
        self.anchor.as_widget_mut().operate(&mut tree.children[0], layout.child(0), renderer, op);
    }
    fn update(&mut self, tree: &mut Tree, event: &Event, layout: Layout<'_>, cursor: mouse::Cursor, renderer: &Renderer, clipboard: &mut dyn Clipboard, shell: &mut Shell<'_, M>, viewport: &Rectangle) {
        self.anchor.as_widget_mut().update(&mut tree.children[0], event, layout.child(0), cursor, renderer, clipboard, shell, viewport);
    }
    fn mouse_interaction(&self, tree: &Tree, layout: Layout<'_>, cursor: mouse::Cursor, viewport: &Rectangle, renderer: &Renderer) -> mouse::Interaction {
        self.anchor.as_widget().mouse_interaction(&tree.children[0], layout.child(0), cursor, viewport, renderer)
    }
    fn draw(&self, tree: &Tree, renderer: &mut Renderer, theme: &Theme, style: &renderer::Style, layout: Layout<'_>, cursor: mouse::Cursor, viewport: &Rectangle) {
        self.anchor.as_widget().draw(&tree.children[0], renderer, theme, style, layout.child(0), cursor, viewport);
    }
    fn overlay<'b>(&'b mut self, tree: &'b mut Tree, layout: Layout<'b>, renderer: &Renderer, viewport: &Rectangle, translation: Vector) -> Option<overlay::Element<'b, M, Theme, Renderer>> {
        match &mut self.menu {
            Some(menu) => Some(overlay::Element::new(Box::new(Over { menu, tree: &mut tree.children[1], from: layout.bounds() + translation }))),
            None => self.anchor.as_widget_mut().overlay(&mut tree.children[0], layout.child(0), renderer, viewport, translation),
        }
    }
}

struct Over<'a, 'b, M> {
    menu: &'b mut Menu<'a, M>,
    tree: &'b mut Tree,
    from: Rectangle,
}

impl<M: Clone> overlay::Overlay<M, Theme, Renderer> for Over<'_, '_, M> {
    fn layout(&mut self, renderer: &Renderer, window: Size) -> layout::Node {
        let limits = layout::Limits::new(Size::ZERO, Size::new(window.width - 2.0 * EDGE, window.height - 2.0 * EDGE));
        let mut node = self.menu.content.as_widget_mut().layout(self.tree, renderer, &limits);
        let mut up = false;
        if !matches!(self.menu.at, At::Point(_)) {
            let tall;
            (up, tall) = room(self.from, node.size().height, window, self.menu.across);
            // An opener scrolled out of sight leaves no room worth fitting.
            if node.size().height > tall && tall > 0.0 {
                node = self.menu.content.as_widget_mut().layout(self.tree, renderer, &limits.max_height(tall));
            }
        }
        let at = place(self.menu.at, self.from, node.size(), window, up);
        layout::Node::with_children(node.size(), vec![node]).move_to(at)
    }
    fn operate(&mut self, layout: Layout<'_>, renderer: &Renderer, op: &mut dyn Operation) {
        self.menu.content.as_widget_mut().operate(self.tree, layout.child(0), renderer, op);
    }
    fn update(&mut self, event: &Event, layout: Layout<'_>, cursor: mouse::Cursor, renderer: &Renderer, clipboard: &mut dyn Clipboard, shell: &mut Shell<'_, M>) {
        if let Event::Keyboard(keyboard::Event::KeyPressed { key: Key::Named(n), .. }) = event
            && let Some(p) = match n {
                Named::ArrowUp => Some(Press::Up),
                Named::ArrowDown => Some(Press::Down),
                Named::ArrowLeft if self.menu.across => Some(Press::Up),
                Named::ArrowRight if self.menu.across => Some(Press::Down),
                Named::Enter => Some(Press::Enter),
                _ => None,
            }
        {
            shell.publish((self.menu.key)(p));
            shell.capture_event();
            return;
        }
        self.menu.content.as_widget_mut().update(self.tree, event, layout.child(0), cursor, renderer, clipboard, shell, &layout.bounds());
        if let Event::Mouse(mouse::Event::ButtonPressed(_)) = event
            && !shell.is_event_captured()
        {
            if !cursor.is_over(layout.bounds()) {
                shell.publish(self.menu.close.clone());
            }
            // Nothing behind an open menu takes the click, also not through its gaps.
            shell.capture_event();
        }
    }
    fn overlay<'c>(&'c mut self, layout: Layout<'c>, renderer: &Renderer) -> Option<overlay::Element<'c, M, Theme, Renderer>> {
        self.menu.content.as_widget_mut().overlay(self.tree, layout.child(0), renderer, &layout.bounds(), Vector::ZERO)
    }
    fn mouse_interaction(&self, layout: Layout<'_>, cursor: mouse::Cursor, renderer: &Renderer) -> mouse::Interaction {
        if !cursor.is_over(layout.bounds()) {
            return mouse::Interaction::None;
        }
        self.menu.content.as_widget().mouse_interaction(self.tree, layout.child(0), cursor, &layout.bounds(), renderer).max(mouse::Interaction::Idle)
    }
    fn draw(&self, renderer: &mut Renderer, theme: &Theme, style: &renderer::Style, layout: Layout<'_>, cursor: mouse::Cursor) {
        // Room around the strips for their shadows.
        let seen = layout.bounds().expand(14.0);
        self.menu.content.as_widget().draw(self.tree, renderer, theme, style, layout.child(0), cursor, &seen);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_menu_stays_inside_the_window() {
        let window = Size::new(620.0, 520.0);
        let from = |x: f32, y: f32| Rectangle::new(Point::new(x, y), Size::new(100.0, 38.0));
        let size = Size::new(220.0, 200.0);
        assert_eq!(place(At::Below, from(40.0, 100.0), size, window, false), Point::new(40.0, 144.0));
        assert_eq!(place(At::Below, from(40.0, 400.0), size, window, true), Point::new(40.0, 194.0), "opens upwards");
        assert_eq!(place(At::BelowEnd, from(500.0, 100.0), size, window, false).x, 380.0);
        assert_eq!(room(from(40.0, 100.0), 200.0, window, false), (false, 368.0), "fits below");
        assert_eq!(room(from(40.0, 250.0), 400.0, window, false), (false, 218.0), "a long list gets shorter");
        assert_eq!(room(from(40.0, 400.0), 400.0, window, false), (true, 386.0), "too little room below");
        assert_eq!(room(from(40.0, 250.0), 230.0, window, true), (true, 236.0), "round choices show whole");
        assert_eq!(room(from(40.0, 250.0), 400.0, window, true), (false, 218.0), "they fit nowhere");
        for p in [Point::new(610.0, 515.0), Point::new(-20.0, 5.0)] {
            let at = place(At::Point(p), from(0.0, 0.0), size, window, false);
            assert!(at.x >= 0.0 && at.y >= 0.0 && at.x + size.width <= window.width && at.y + size.height <= window.height, "{at:?}");
        }
        assert_eq!(place(At::Point(Point::ORIGIN), from(0.0, 0.0), Size::new(900.0, 900.0), window, false), Point::new(EDGE, EDGE), "too big: its start shows");
    }
}
