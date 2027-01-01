//! Says what the link under the pointer leads to, beside it and above everything else.
use super::live::Paint;
use crate::theme::{SEMIBOLD, SOFT, mix, tok, ts};
use iced::advanced::text::{self, Paragraph as _};
use iced::advanced::widget::{Operation, Tree, tree};
use iced::advanced::{Clipboard, Layout, Overlay, Shell, Widget, layout, mouse, overlay, renderer};
use iced::{Element, Event, Font, Length, Point, Rectangle, Renderer, Size, Theme, Vector, alignment};

type Paragraph = <Renderer as text::Renderer>::Paragraph;

/// An icon, and the words. Asked only when it shows.
pub type Lead<'a> = Box<dyn Fn() -> (&'static str, String) + 'a>;

const SIZE: f32 = 12.0;

pub fn measure(words: &str, size: f32) -> f32 {
    let line = text::Text {
        content: words,
        bounds: Size::INFINITE,
        size: size.into(),
        line_height: Default::default(),
        font: SEMIBOLD,
        align_x: Default::default(),
        align_y: alignment::Vertical::Top,
        shaping: text::Shaping::Advanced,
        wrapping: text::Wrapping::None,
    };
    Paragraph::with_text(line).min_width()
}

struct Label {
    link: Rectangle,
    icon: &'static str,
    words: String,
}

/// Beside `link`, a place in the window.
pub fn label<'a, M: 'a>(link: Rectangle, lead: &Lead<'_>) -> overlay::Element<'a, M, Theme, Renderer> {
    let (icon, words) = lead();
    overlay::Element::new(Box::new(Label { link, icon, words }))
}

impl<M> Overlay<M, Theme, Renderer> for Label {
    fn layout(&mut self, _: &Renderer, view: Size) -> layout::Node {
        let (high, room) = (ts(28.0), view.width - 12.0);
        let around = ts(38.0);
        let mut wide = measure(&self.words, ts(SIZE)) + around;
        if wide > room {
            // The end of a path tells more than its start.
            let all = self.words.chars().count();
            let keep = (all as f32 * (room - around) / (wide - around) * 0.95) as usize;
            self.words = format!("…{}", self.words.chars().skip(all.saturating_sub(keep)).collect::<String>());
            wide = (measure(&self.words, ts(SIZE)) + around).min(room);
        }
        let y = if self.link.y - high - 4.0 >= 0.0 { self.link.y - high - 4.0 } else { self.link.y + self.link.height + 4.0 };
        layout::Node::new(Size::new(wide, high)).move_to(Point::new(self.link.x.min(view.width - wide - 6.0).max(6.0), y))
    }
    fn draw(&self, r: &mut Renderer, _: &Theme, _: &renderer::Style, layout: Layout<'_>, _: mouse::Cursor) {
        let b = layout.bounds();
        let mut p = Paint::new(r, b, b.expand(20.0));
        p.raised(b, ts(10.0), mix(tok().card, tok().text, 0.1), 1.0);
        p.icon(&crate::icons::builtin(self.icon), Point::new(b.x + ts(16.0), b.center_y()), ts(14.0), SOFT, 0.0);
        p.label(&self.words, Point::new(b.x + ts(28.0), b.center_y()), ts(SIZE), SEMIBOLD, tok().text, text::Alignment::Left);
    }
}

/// Formatted words (`content`, made of `spans`) whose links say where they lead.
struct Told<'a, M, L> {
    content: Element<'a, M>,
    spans: Vec<iced::widget::text::Span<'a, L, Font>>,
    leads: Vec<Option<Lead<'a>>>,
    size: f32,
    font: Font,
}

/// `leads`: one for each of the spans.
pub fn told<'a, M: 'a, L: Clone + 'a>(content: impl Into<Element<'a, M>>, spans: Vec<iced::widget::text::Span<'a, L, Font>>, leads: Vec<Option<Lead<'a>>>, size: f32, font: Font) -> Element<'a, M> {
    Element::new(Told { content: content.into(), spans, leads, size, font })
}

#[derive(Default)]
struct State {
    width: f32,
    /// The span under the pointer, and where its first line is, from the corner.
    over: Option<(usize, Rectangle)>,
}

impl<M, L: Clone> Told<'_, M, L> {
    fn find(&self, width: f32, at: Point) -> Option<(usize, Rectangle)> {
        // Laid out again, as iced keeps its own to itself; only for the words under the pointer.
        let all = Paragraph::with_spans(text::Text {
            content: &self.spans[..],
            bounds: Size::new(width, f32::INFINITY),
            size: self.size.into(),
            line_height: Default::default(),
            font: self.font,
            align_x: Default::default(),
            align_y: alignment::Vertical::Top,
            shaping: text::Shaping::Advanced,
            wrapping: text::Wrapping::WordOrGlyph,
        });
        let i = all.hit_span(at).filter(|i| self.leads.get(*i).is_some_and(Option::is_some))?;
        let lines = all.span_bounds(i);
        // Beside the words, the nearest letter counts as hit.
        lines.iter().any(|r| r.contains(at)).then(|| (i, lines[0]))
    }
}

impl<M, L: Clone> Widget<M, Theme, Renderer> for Told<'_, M, L> {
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
        tree.state.downcast_mut::<State>().width = limits.max().width;
        self.content.as_widget_mut().layout(&mut tree.children[0], renderer, limits)
    }
    fn operate(&mut self, tree: &mut Tree, layout: Layout<'_>, renderer: &Renderer, op: &mut dyn Operation) {
        self.content.as_widget_mut().operate(&mut tree.children[0], layout, renderer, op);
    }
    fn update(&mut self, tree: &mut Tree, event: &Event, layout: Layout<'_>, cursor: mouse::Cursor, renderer: &Renderer, clipboard: &mut dyn Clipboard, shell: &mut Shell<'_, M>, viewport: &Rectangle) {
        self.content.as_widget_mut().update(&mut tree.children[0], event, layout, cursor, renderer, clipboard, shell, viewport);
        if matches!(event, Event::Mouse(_)) {
            let s = tree.state.downcast_mut::<State>();
            let over = cursor.position_in(layout.bounds()).filter(|_| cursor.is_over(*viewport)).and_then(|p| self.find(s.width, p));
            if over != s.over {
                s.over = over;
                shell.request_redraw();
            }
        }
    }
    fn mouse_interaction(&self, tree: &Tree, layout: Layout<'_>, cursor: mouse::Cursor, viewport: &Rectangle, renderer: &Renderer) -> mouse::Interaction {
        self.content.as_widget().mouse_interaction(&tree.children[0], layout, cursor, viewport, renderer)
    }
    fn draw(&self, tree: &Tree, renderer: &mut Renderer, theme: &Theme, style: &renderer::Style, layout: Layout<'_>, cursor: mouse::Cursor, viewport: &Rectangle) {
        self.content.as_widget().draw(&tree.children[0], renderer, theme, style, layout, cursor, viewport);
    }
    fn overlay<'b>(&'b mut self, tree: &'b mut Tree, layout: Layout<'b>, _: &Renderer, _: &Rectangle, translation: Vector) -> Option<overlay::Element<'b, M, Theme, Renderer>> {
        let (i, at) = tree.state.downcast_ref::<State>().over?;
        let lead = self.leads.get(i)?.as_ref()?;
        Some(label(at + (layout.position() - Point::ORIGIN) + translation, lead))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced::widget::{rich_text, span};

    #[test]
    fn only_links_lead_somewhere() {
        let font = Font::with_name("Segoe UI");
        let spans = vec![span("See "), span("the guide").link(1), span(" now")];
        let lead: Lead<'_> = Box::new(|| ("file-text", String::new()));
        let t: Told<'_, (), i32> = Told { content: rich_text(spans.clone()).into(), spans, leads: vec![None, Some(lead), None], size: 14.0, font };
        let hit = |x: f32, y: f32| t.find(400.0, Point::new(x, y)).map(|h| h.0);
        assert_eq!((hit(5.0, 8.0), hit(50.0, 8.0), hit(390.0, 8.0), hit(50.0, 90.0)), (None, Some(1), None, None));
    }

    #[test]
    fn a_long_path_stays_in_the_window_with_its_end() {
        let mut l = Label { link: Rectangle::new(Point::new(380.0, 3.0), Size::new(10.0, 18.0)), icon: "", words: format!("C:\\{}end.rs", "folder\\".repeat(40)) };
        let renderer = iced_test::futures::futures::executor::block_on(<Renderer as iced::advanced::renderer::Headless>::new(Font::DEFAULT, 14.0.into(), None)).unwrap();
        let n = Overlay::<(), Theme, Renderer>::layout(&mut l, &renderer, Size::new(400.0, 300.0));
        assert!(n.bounds().is_within(&Rectangle::with_size(Size::new(400.0, 300.0))) && n.bounds().y > 20.0);
        assert!(l.words.starts_with('…') && l.words.ends_with("end.rs"));
    }
}
