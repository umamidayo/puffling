//! Right clicks, wrapping the whole window: says where one happened, and makes every text box answer it.
//! iced's text boxes only know the keyboard, so a picked Cut, Copy, Paste or Select all is typed for them.
use iced::advanced::widget::operation::{Focusable, Scrollable, TextInput};
use iced::advanced::widget::{Id, Operation, Tree, tree};
use iced::advanced::{Clipboard, Layout, Shell, Widget, layout, mouse, overlay, renderer, text};
use iced::keyboard::{self, Key, Location, Modifiers, key};
use iced::widget::text_input;
use iced::{Element, Event, Length, Point, Rectangle, Renderer, Size, Theme, Vector, window};

/// The text box that was right-clicked.
#[derive(Debug, Clone, PartialEq)]
pub struct Field {
    pub id: Option<Id>,
    /// Some of its text is selected. `None`: an editor, whose text the app holds itself.
    pub selected: Option<bool>,
}

/// What a picked strip does to the text box being typed in.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Edit {
    Cut,
    Copy,
    Paste,
    SelectAll,
}

/// Finds the text box under a point of the window: the last one found lies on top.
struct Under {
    at: Point,
    inside: Vector,
    next: Vector,
    /// Scrolled out of sight here.
    hidden: bool,
    hides: bool,
    /// Its id, and whether it has the keyboard.
    found: Option<(Option<Id>, bool)>,
}

impl Operation for Under {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
        let was = (self.inside, self.hidden);
        self.inside = was.0 + std::mem::replace(&mut self.next, Vector::ZERO);
        self.hidden |= std::mem::replace(&mut self.hides, false);
        operate(self);
        (self.inside, self.hidden) = was;
        (self.next, self.hides) = (Vector::ZERO, false);
    }
    fn scrollable(&mut self, _: Option<&Id>, bounds: Rectangle, _: Rectangle, translation: Vector, _: &mut dyn Scrollable) {
        self.hides = !bounds.contains(self.at + self.inside);
        self.next = translation;
    }
    fn focusable(&mut self, id: Option<&Id>, bounds: Rectangle, state: &mut dyn Focusable) {
        if !self.hidden && bounds.contains(self.at + self.inside) {
            self.found = Some((id.cloned(), state.is_focused()));
        }
    }
}

type Input = text_input::State<<Renderer as text::Renderer>::Paragraph>;

/// Whether the one-line box being typed in has a selection; `None` when none of them is.
fn selected(tree: &Tree) -> Option<bool> {
    if tree.tag == tree::Tag::of::<Input>() {
        let s = tree.state.downcast_ref::<Input>();
        return s.is_focused().then(|| s.cursor().selection(&text_input::Value::new(TextInput::text(s))).is_some());
    }
    tree.children.iter().find_map(selected)
}

/// The key strokes for `edit`.
fn strokes(edit: Edit) -> [Event; 4] {
    let (c, code) = match edit {
        Edit::Cut => ("x", key::Code::KeyX),
        Edit::Copy => ("c", key::Code::KeyC),
        Edit::Paste => ("v", key::Code::KeyV),
        Edit::SelectAll => ("a", key::Code::KeyA),
    };
    let (key, physical_key, modifiers) = (Key::Character(c.into()), key::Physical::Code(code), Modifiers::CTRL);
    [
        Event::Keyboard(keyboard::Event::ModifiersChanged(modifiers)),
        Event::Keyboard(keyboard::Event::KeyPressed { key: key.clone(), modified_key: key.clone(), physical_key, location: Location::Standard, modifiers, text: None, repeat: false }),
        Event::Keyboard(keyboard::Event::KeyReleased { key: key.clone(), modified_key: key, physical_key, location: Location::Standard, modifiers }),
        Event::Keyboard(keyboard::Event::ModifiersChanged(Modifiers::empty())),
    ]
}

struct RightClick<'a, M> {
    content: Element<'a, M>,
    at: fn(Point) -> M,
    field: fn(Field) -> M,
    edit: Option<(u64, Edit)>,
}

/// `at` is sent with every right click, before whatever it opens; `field` with one on a text box.
/// `edit` is done once for each number.
pub fn right_click<'a, M: 'a>(content: impl Into<Element<'a, M>>, at: fn(Point) -> M, field: fn(Field) -> M, edit: Option<(u64, Edit)>) -> Element<'a, M> {
    Element::new(RightClick { content: content.into(), at, field, edit })
}

/// The last edit that was done.
#[derive(Default)]
struct State(u64);

impl<M> Widget<M, Theme, Renderer> for RightClick<'_, M> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }
    fn state(&self) -> tree::State {
        tree::State::new(State::default())
    }
    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }
    fn diff(&self, tree: &mut Tree) {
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
        let (done, child) = (tree.state.downcast_mut::<State>(), &mut tree.children[0]);
        if let Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right)) = event
            && let Some(at) = cursor.position()
        {
            shell.publish((self.at)(at));
            let mut under = Under { at, inside: Vector::ZERO, next: Vector::ZERO, hidden: false, hides: false, found: None };
            if self.content.as_widget().mouse_interaction(child, layout.child(0), cursor, viewport, renderer) == mouse::Interaction::Text {
                self.content.as_widget_mut().operate(child, layout.child(0), renderer, &mut under);
            }
            if let Some((id, focused)) = under.found {
                if !focused {
                    // A left click puts the keyboard there. With the keyboard there already, it would only lose the selection.
                    for e in [mouse::Event::ButtonPressed(mouse::Button::Left), mouse::Event::ButtonReleased(mouse::Button::Left)] {
                        self.content.as_widget_mut().update(child, &Event::Mouse(e), layout.child(0), cursor, renderer, clipboard, shell, viewport);
                    }
                }
                shell.publish((self.field)(Field { id, selected: selected(child) }));
                shell.capture_event();
                return;
            }
        }
        self.content.as_widget_mut().update(child, event, layout.child(0), cursor, renderer, clipboard, shell, viewport);
        if let (Event::Window(window::Event::RedrawRequested(_)), Some((n, edit))) = (event, self.edit)
            && std::mem::replace(&mut done.0, n) != n
        {
            for e in strokes(edit) {
                self.content.as_widget_mut().update(child, &e, layout.child(0), cursor, renderer, clipboard, shell, viewport);
            }
        }
    }
    fn mouse_interaction(&self, tree: &Tree, layout: Layout<'_>, cursor: mouse::Cursor, viewport: &Rectangle, renderer: &Renderer) -> mouse::Interaction {
        self.content.as_widget().mouse_interaction(&tree.children[0], layout.child(0), cursor, viewport, renderer)
    }
    fn draw(&self, tree: &Tree, renderer: &mut Renderer, theme: &Theme, style: &renderer::Style, layout: Layout<'_>, cursor: mouse::Cursor, viewport: &Rectangle) {
        self.content.as_widget().draw(&tree.children[0], renderer, theme, style, layout.child(0), cursor, viewport);
    }
    fn overlay<'b>(&'b mut self, tree: &'b mut Tree, layout: Layout<'b>, renderer: &Renderer, viewport: &Rectangle, translation: Vector) -> Option<overlay::Element<'b, M, Theme, Renderer>> {
        self.content.as_widget_mut().overlay(&mut tree.children[0], layout.child(0), renderer, viewport, translation)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced::widget::{column, scrollable, space};
    use iced_test::{Simulator, simulator};

    #[derive(Debug, Clone, PartialEq)]
    enum M {
        At(Point),
        Field(Field),
        Typed(&'static str, String),
    }

    fn input(id: &'static str, value: &str) -> Element<'static, M> {
        text_input("Name", value).id(id).on_input(move |v| M::Typed(id, v)).into()
    }

    fn screen(edit: Option<(u64, Edit)>) -> Simulator<'static, M> {
        let far = scrollable(column![input("far", "far"), space().height(400)]).height(60);
        simulator(right_click(column![input("a", "some words"), input("b", "b"), far], M::At, M::Field, edit))
    }

    fn press(ui: &mut Simulator<'static, M>, at: Point) {
        ui.point_at(at);
        let _ = ui.simulate([Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right)), Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Right))]);
    }

    fn spot(ui: &mut Simulator<'static, M>, id: &'static str) -> Point {
        ui.find(Id::new(id)).unwrap().bounds().center()
    }

    fn field(id: &'static str, selected: bool) -> M {
        M::Field(Field { id: Some(Id::new(id)), selected: Some(selected) })
    }

    #[test]
    fn a_text_box_gets_the_keyboard_and_keeps_its_selection() {
        let mut ui = screen(None);
        let (a, b) = (spot(&mut ui, "a"), spot(&mut ui, "b"));
        press(&mut ui, a);
        let _ = ui.simulate(strokes(Edit::SelectAll));
        press(&mut ui, a);
        press(&mut ui, b);
        let _ = ui.typewrite("!");
        let got: Vec<_> = ui.into_messages().collect();
        assert_eq!(got[..6], [M::At(a), field("a", false), M::At(a), field("a", true), M::At(b), field("b", false)]);
        assert!(matches!(&got[6..], [M::Typed("b", t)] if t.contains('!')), "{got:?}");
    }

    #[test]
    fn a_picked_edit_is_done_once_in_the_box_being_typed_in() {
        let mut ui = screen(Some((1, Edit::Cut)));
        let a = spot(&mut ui, "a");
        press(&mut ui, a);
        let _ = ui.simulate(strokes(Edit::SelectAll));
        for _ in 0..2 {
            let _ = ui.simulate([Event::Window(window::Event::RedrawRequested(std::time::Instant::now()))]);
        }
        let typed: Vec<_> = ui.into_messages().filter(|m| matches!(m, M::Typed(..))).collect();
        assert_eq!(typed, [M::Typed("a", String::new())]);
    }
}
