//! A page lying over a list: its handle, clicked or dragged, slides the whole page aside.
use crate::app::anim::Glide;
use crate::icons::IconHandle;
use crate::theme::{SOFT, mix, tok, ts};
use crate::widgets::live::{Paint, glyph};
use iced::advanced::widget::{Operation, Tree, tree};
use iced::advanced::{Clipboard, Layout, Renderer as _, Shell, Widget, layout, mouse, overlay, renderer};
use iced::{Border, Color, Element, Event, Length, Point, Rectangle, Renderer, Shadow, Size, Theme, Vector, border, widget::Id, window};
use std::time::Instant;

/// The widget id of the handle.
pub const HANDLE: &str = "aside-handle";
const SLIDE: u64 = 210;
/// Dragged less than this, it was a click.
const STILL: f32 = 4.0;

struct Aside<'a, M> {
    /// The list, then the page.
    parts: [Element<'a, M>; 2],
    open: bool,
    set: fn(bool) -> M,
    corners: border::Radius,
    chevron: Option<IconHandle>,
}

/// `page` on its own surface over `list`. `open`: moved aside. `set` is sent when the handle changes that.
pub fn aside<'a, M: 'a>(list: impl Into<Element<'a, M>>, page: impl Into<Element<'a, M>>, open: bool, corners: border::Radius, set: fn(bool) -> M) -> Element<'a, M> {
    Element::new(Aside { parts: [list.into(), page.into()], open, set, corners, chevron: glyph("chevron-right") })
}

#[derive(Default)]
struct State {
    glide: Glide,
    /// How far aside the page is.
    x: f32,
    /// How far it goes.
    full: f32,
    grab: Option<Grab>,
    lit: bool,
}

#[derive(Clone, Copy)]
struct Grab {
    from: f32,
    x: f32,
    moved: bool,
}

/// The list's room: what it needs, but some of the page always stays in sight.
fn room(width: f32) -> f32 {
    ts(236.0).min(width - 60.0).max(0.0)
}

/// Whether the page is wide enough beside the list to work in, so that the list can stay. In a narrower place the page
/// only moves over.
pub fn beside(width: f32) -> bool {
    width - room(width) >= 380.0
}

/// Whether the page stays aside when it is let go at `x`, having started at `start`.
fn stays(x: f32, start: f32, full: f32) -> bool {
    x > full * if start > 0.0 { 0.74 } else { 0.3 }
}

fn handle(page: Rectangle, lit: bool) -> Rectangle {
    Rectangle::new(Point::new(page.x, page.y + 15.0), Size::new(ts(if lit { 26.0 } else { 20.0 }), ts(44.0)))
}

impl<M> Widget<M, Theme, Renderer> for Aside<'_, M> {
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
        Size::new(Length::Fill, Length::Fill)
    }
    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &layout::Limits) -> layout::Node {
        let size = limits.max();
        let s = tree.state.downcast_mut::<State>();
        let full = room(size.width);
        if full != s.full {
            // First shown, or the window changed: it is where it belongs at once.
            s.full = full;
            s.x = if self.open { full } else { 0.0 };
            s.glide.go(s.x, 0, Instant::now());
        }
        let x = s.x;
        let mut lay = |i: usize, w: f32| self.parts[i].as_widget_mut().layout(&mut tree.children[i], renderer, &layout::Limits::new(Size::ZERO, Size::new(w, size.height)));
        // At once, not along the way: a long page is laid out only once.
        let taken = if self.open && beside(size.width) { full } else { 0.0 };
        let (list, page) = (lay(0, full), lay(1, size.width - taken));
        layout::Node::with_children(size, vec![list, page.move_to((x, 0.0))])
    }
    fn operate(&mut self, tree: &mut Tree, layout: Layout<'_>, renderer: &Renderer, op: &mut dyn Operation) {
        let s = tree.state.downcast_ref::<State>();
        let first = usize::from(s.x <= 0.0 && !self.open);
        op.container(Some(&Id::new(HANDLE)), handle(layout.child(1).bounds(), false));
        op.traverse(&mut |op| {
            for i in first..2 {
                self.parts[i].as_widget_mut().operate(&mut tree.children[i], layout.child(i), renderer, op);
            }
        });
    }
    fn update(&mut self, tree: &mut Tree, event: &Event, layout: Layout<'_>, cursor: mouse::Cursor, renderer: &Renderer, clipboard: &mut dyn Clipboard, shell: &mut Shell<'_, M>, viewport: &Rectangle) {
        let s = tree.state.downcast_mut::<State>();
        let bounds = layout.bounds();
        let page = layout.child(1).bounds();
        let Some(seen) = bounds.intersection(viewport) else { return };
        let here = cursor.is_over(seen);
        let on_handle = here && cursor.is_over(handle(page, s.lit));
        let no = mouse::Cursor::Unavailable;
        let over_page = cursor.is_over(page);
        let cursors = [if here && !over_page && s.grab.is_none() { cursor } else { no }, if on_handle || s.grab.is_some() || (here && !over_page) { no } else { cursor }];
        for (i, c) in cursors.into_iter().enumerate() {
            self.parts[i].as_widget_mut().update(&mut tree.children[i], event, layout.child(i), c, renderer, clipboard, shell, &seen);
        }
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) if on_handle && !shell.is_event_captured() => {
                if let Some(p) = cursor.position() {
                    s.grab = Some(Grab { from: p.x, x: s.x, moved: false });
                    shell.capture_event();
                }
            }
            Event::Mouse(mouse::Event::CursorMoved { position }) if let Some(g) = &mut s.grab => {
                let by = position.x - g.from;
                g.moved |= by.abs() >= STILL;
                if g.moved {
                    s.x = (g.x + by).clamp(0.0, s.full + 26.0);
                    s.glide.go(s.x, 0, Instant::now());
                    shell.invalidate_layout();
                    shell.request_redraw();
                }
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) if let Some(g) = s.grab.take() => {
                let open = if g.moved { stays(s.x, g.x, s.full) } else { !self.open };
                if open != self.open {
                    shell.publish((self.set)(open));
                }
                shell.capture_event();
                shell.request_redraw();
            }
            Event::Window(window::Event::Unfocused) => s.grab = None,
            Event::Window(window::Event::RedrawRequested(now)) if s.grab.is_none() => {
                let to = if self.open { s.full } else { 0.0 };
                if s.glide.target() != to {
                    s.glide.go(to, SLIDE, *now);
                }
                let x = s.glide.at(*now);
                if x != s.x {
                    s.x = x;
                    shell.invalidate_layout();
                }
                if s.glide.is_animating(*now) {
                    shell.request_redraw();
                }
            }
            _ => {}
        }
        let lit = on_handle || s.grab.is_some();
        if std::mem::replace(&mut s.lit, lit) != lit {
            shell.request_redraw();
        }
    }
    fn mouse_interaction(&self, tree: &Tree, layout: Layout<'_>, cursor: mouse::Cursor, viewport: &Rectangle, renderer: &Renderer) -> mouse::Interaction {
        let s = tree.state.downcast_ref::<State>();
        if s.lit {
            return if s.grab.is_some_and(|g| g.moved) { mouse::Interaction::Grabbing } else { mouse::Interaction::Pointer };
        }
        let i = usize::from(cursor.is_over(layout.child(1).bounds()));
        self.parts[i].as_widget().mouse_interaction(&tree.children[i], layout.child(i), cursor, viewport, renderer)
    }
    fn draw(&self, tree: &Tree, renderer: &mut Renderer, theme: &Theme, style: &renderer::Style, layout: Layout<'_>, cursor: mouse::Cursor, viewport: &Rectangle) {
        let s = tree.state.downcast_ref::<State>();
        let Some(seen) = layout.bounds().intersection(viewport) else { return };
        let page = layout.child(1).bounds();
        let over_page = cursor.is_over(page);
        let part = |i: usize, r: &mut Renderer| {
            let c = if over_page == (i == 1) { cursor } else { mouse::Cursor::Unavailable };
            self.parts[i].as_widget().draw(&tree.children[i], r, theme, style, layout.child(i), c, &seen);
        };
        if s.x > 0.0 {
            part(0, renderer);
        }
        renderer.with_layer(seen, |r| {
            let t = tok();
            let aside = (s.x / s.full.max(1.0)).clamp(0.0, 1.0);
            let shadow = Shadow { color: Color::from_rgba(0.0, 0.0, 0.0, 0.4 * aside), offset: Vector::new(-8.0, 0.0), blur_radius: 24.0 };
            let mut p = Paint::new(r, layout.bounds(), seen);
            // Its back goes on to the edge while the page is on its way.
            let back = Rectangle { width: layout.bounds().x + layout.bounds().width - page.x, ..page };
            p.quad(back, Border { radius: self.corners, ..Border::default() }, shadow, t.panel.into());
            let h = handle(page, s.lit);
            let round = Border { radius: border::Radius { top_left: 0.0, bottom_left: 0.0, ..border::radius(14.0) }, ..Border::default() };
            p.quad(h, round, Shadow::default(), if s.lit { t.accent } else { t.badge }.into());
            p.icon(&self.chevron, h.center(), ts(13.0), if s.lit { crate::theme::on(t.accent) } else { mix(SOFT, t.text, 0.5) }, std::f32::consts::PI * aside);
            part(1, r);
        });
        if s.lit && s.grab.is_none() {
            // The handle is only painted, so its hint is too.
            renderer.with_layer(seen, |r| {
                let h = handle(page, true);
                let at = Rectangle::new(Point::new(h.x + h.width + 6.0, h.center_y() - ts(13.0)), Size::new(ts(112.0), ts(26.0)));
                let mut p = Paint::new(r, at, seen);
                p.raised(at, 8.0, tok().strip, 0.4);
                p.label(if self.open { "Hide the pages" } else { "Show the pages" }, at.center(), ts(12.0), iced::Font::with_name("Segoe UI"), tok().text, iced::widget::text::Alignment::Center);
            });
        }
    }
    fn overlay<'b>(&'b mut self, tree: &'b mut Tree, layout: Layout<'b>, renderer: &Renderer, viewport: &Rectangle, translation: Vector) -> Option<overlay::Element<'b, M, Theme, Renderer>> {
        overlay::from_children(&mut self.parts, tree, layout, renderer, viewport, translation)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced::widget::{Space, container};
    use iced_test::Simulator;

    fn screen(open: bool) -> Simulator<'static, bool> {
        let size = Size::new(900.0, 400.0);
        let part = |id| container(Space::new()).width(Length::Fill).height(Length::Fill).id(id);
        Simulator::with_size(iced::Settings::default(), size, aside(part("list"), part("page"), open, border::radius(22.0), |o| o))
    }

    fn mouse(ui: &mut Simulator<'static, bool>, e: mouse::Event) {
        if let mouse::Event::CursorMoved { position } = e {
            ui.point_at(position);
        }
        ui.simulate([Event::Mouse(e)]);
    }

    /// Takes the handle from `x` to `to` and lets go there.
    fn pull(open: bool, x: f32, to: f32) -> Vec<bool> {
        let mut ui = screen(open);
        let at = |x| mouse::Event::CursorMoved { position: Point::new(x, 30.0) };
        for e in [at(x), mouse::Event::ButtonPressed(mouse::Button::Left), at(to), mouse::Event::ButtonReleased(mouse::Button::Left)] {
            mouse(&mut ui, e);
        }
        ui.into_messages().collect()
    }

    #[test]
    fn the_handle_is_clicked_or_dragged() {
        let w = room(900.0);
        assert_eq!(pull(false, 5.0, 5.0), [true], "a click opens");
        assert_eq!(pull(true, w + 5.0, w + 6.0), [false], "and closes");
        assert_eq!(pull(false, 5.0, 150.0), [true]);
        assert_eq!(pull(false, 5.0, 30.0), [false; 0], "not far enough");
        assert_eq!(pull(true, w + 5.0, w - 100.0), [false]);
        assert_eq!(pull(false, 300.0, 600.0), [false; 0], "only the handle moves it");
    }

    #[test]
    fn the_list_is_there_only_when_the_page_is_aside() {
        for (open, x) in [(false, 0.0), (true, room(900.0))] {
            let mut ui = screen(open);
            assert_eq!(ui.find(Id::new("list")).is_ok(), open);
            assert_eq!(ui.find(Id::new("page")).unwrap().bounds().x, x);
        }
        assert_eq!(room(300.0), 236.0f32.min(240.0) * ts(1.0));
    }
}
