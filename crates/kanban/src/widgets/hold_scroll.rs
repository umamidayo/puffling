//! Middle-click scrolling is iced's `auto_scroll`: it goes on until the next click. Browsers also stop
//! when the button is held, dragged and let go; wrapping the whole window in this adds that.
use iced::advanced::widget::{Operation, Tree, tree};
use iced::advanced::{Clipboard, Layout, Shell, Widget, layout, mouse, overlay, renderer};
use iced::{Element, Event, Length, Point, Rectangle, Renderer, Size, Theme, Vector};

/// Let go farther than this from the press, it was a drag (iced starts scrolling at the same distance).
const DRAGGED: f32 = 20.0;

struct HoldScroll<'a, M>(Element<'a, M>);

pub fn hold_scroll<'a, M: 'a>(content: impl Into<Element<'a, M>>) -> Element<'a, M> {
    Element::new(HoldScroll(content.into()))
}

impl<M> Widget<M, Theme, Renderer> for HoldScroll<'_, M> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Option<Point>>()
    }

    /// Where the middle button went down.
    fn state(&self) -> tree::State {
        tree::State::new(None::<Point>)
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
        let mut send = |event: &Event| self.0.as_widget_mut().update(&mut tree.children[0], event, layout.child(0), cursor, renderer, clipboard, shell, viewport);
        send(event);
        let pressed = tree.state.downcast_mut::<Option<Point>>();
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Middle)) => *pressed = cursor.land().position(),
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Middle)) => {
                if let (Some(from), Some(to)) = (pressed.take(), cursor.land().position())
                    && from.distance(to) > DRAGGED
                {
                    // Any wheel movement ends iced's scrolling; one of zero does nothing else.
                    send(&Event::Mouse(mouse::Event::WheelScrolled { delta: mouse::ScrollDelta::Pixels { x: 0.0, y: 0.0 } }));
                }
            }
            _ => {}
        }
    }

    fn mouse_interaction(&self, tree: &Tree, layout: Layout<'_>, cursor: mouse::Cursor, viewport: &Rectangle, renderer: &Renderer) -> mouse::Interaction {
        self.0.as_widget().mouse_interaction(&tree.children[0], layout.child(0), cursor, viewport, renderer)
    }

    fn draw(&self, tree: &Tree, renderer: &mut Renderer, theme: &Theme, style: &renderer::Style, layout: Layout<'_>, cursor: mouse::Cursor, viewport: &Rectangle) {
        self.0.as_widget().draw(&tree.children[0], renderer, theme, style, layout.child(0), cursor, viewport);
    }

    fn overlay<'b>(&'b mut self, tree: &'b mut Tree, layout: Layout<'b>, renderer: &Renderer, viewport: &Rectangle, translation: Vector) -> Option<overlay::Element<'b, M, Theme, Renderer>> {
        self.0.as_widget_mut().overlay(&mut tree.children[0], layout.child(0), renderer, viewport, translation)
    }
}

#[cfg(test)]
mod tests {
    use crate::app::tests::{add_card, test_app};
    use crate::app::{App, Message};
    use iced::advanced::widget::Id;
    use iced::time::{Duration, Instant};
    use iced::{Event, Font, Point, Vector, mouse, window};
    use iced_test::{Simulator, selector::Target};

    const START: Point = Point::new(400.0, 300.0);

    fn ui(app: &App) -> Simulator<'_, Message> {
        Simulator::with_size(iced::Settings { default_font: Font::with_name("Segoe UI"), ..Default::default() }, app.size, app.view())
    }

    fn full_board() -> (tempfile::TempDir, App) {
        let (d, mut app) = test_app();
        for i in 0..30 {
            add_card(&mut app, 0, &format!("card {i}"));
        }
        app.toasts.items.clear();
        app.size = iced::Size::new(620.0, 520.0);
        (d, app)
    }

    fn offset(ui: &mut Simulator<'_, Message>) -> Vector {
        match ui.find(Id::new("board")).unwrap() {
            Target::Scrollable { translation, .. } => translation,
            t => panic!("{t:?}"),
        }
    }

    fn middle(ui: &mut Simulator<'_, Message>, down: bool) {
        let b = mouse::Button::Middle;
        let _ = ui.simulate([Event::Mouse(if down { mouse::Event::ButtonPressed(b) } else { mouse::Event::ButtonReleased(b) })]);
    }

    fn move_to(ui: &mut Simulator<'_, Message>, p: Point) {
        ui.point_at(p);
        let _ = ui.simulate([Event::Mouse(mouse::Event::CursorMoved { position: p })]);
    }

    /// Draws for a tenth of a second; says whether the board moved.
    fn scrolls(ui: &mut Simulator<'_, Message>) -> bool {
        let (before, now) = (offset(ui), Instant::now());
        for ms in [0, 50, 100] {
            let _ = ui.simulate([Event::Window(window::Event::RedrawRequested(now + Duration::from_millis(ms)))]);
        }
        offset(ui) != before
    }

    #[test]
    fn middle_click_scrolls_both_ways_until_the_next_click() {
        let (_d, app) = full_board();
        let mut ui = ui(&app);
        move_to(&mut ui, START);
        middle(&mut ui, true);
        middle(&mut ui, false);
        assert!(!scrolls(&mut ui), "only once the pointer moves away");
        move_to(&mut ui, START + Vector::new(80.0, 80.0));
        assert!(scrolls(&mut ui));
        let at = offset(&mut ui);
        assert!(at.x > 0.0 && at.y > 0.0, "{at:?}");
        middle(&mut ui, true);
        middle(&mut ui, false);
        assert!(!scrolls(&mut ui));
    }

    #[test]
    fn letting_go_after_a_held_drag_stops() {
        let (_d, app) = full_board();
        let mut ui = ui(&app);
        move_to(&mut ui, START);
        middle(&mut ui, true);
        move_to(&mut ui, START + Vector::new(0.0, 80.0));
        assert!(scrolls(&mut ui));
        middle(&mut ui, false);
        assert!(!scrolls(&mut ui));
        // The next middle click starts again.
        middle(&mut ui, true);
        middle(&mut ui, false);
        move_to(&mut ui, START);
        assert!(scrolls(&mut ui));
    }
}
