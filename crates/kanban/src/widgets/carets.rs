//! Others' cursors and what they just wrote, over a text block that's being edited, and the links in it, which iced's
//! editor doesn't know.
use super::live::Paint;
use crate::app::anim;
use crate::app::docs::spans::{LineSpans, SpanHl, format, position_of};
use super::lead::{Lead, label};
use crate::theme::{SEMIBOLD, alpha, on, resolve, ts};
use iced::advanced::text::highlighter::Highlighter;
use iced::advanced::text::{self, Editor as _, editor::Selection};
use iced::advanced::widget::{Operation, Tree, tree};
use iced::advanced::{Clipboard, Layout, Renderer as _, Shell, Widget, layout, mouse, overlay, renderer};
use iced::widget::text::Wrapping;
use iced::widget::text_editor::Cursor;
use iced::{Animation, Border, Color, Element, Event, Font, Length, Point, Rectangle, Renderer, Shadow, Size, Theme, Vector, window};
use std::ops::Range;
use std::time::{Duration, Instant};

type Editor = <Renderer as text::Renderer>::Editor;

/// How long new words shine.
pub const SHINE: Duration = Duration::from_millis(1600);
const FLAG: f32 = 11.0;
/// So near to a cursor, the pointer brings its name back.
const NEAR: f32 = 9.0;

#[derive(Debug, Clone, PartialEq)]
pub enum Mark {
    /// `at`: in bytes.
    Caret { at: usize, name: String, color: Color, typing: bool },
    Wash { range: Range<usize>, color: Color, since: Instant },
}

/// A link in the text. `opens`: at a plain click; others need Ctrl.
pub struct Link<'a> {
    pub range: Range<usize>,
    pub opens: bool,
    pub lead: Lead<'a>,
}

struct Carets<'a, M> {
    content: Element<'a, M>,
    text: &'a str,
    spans: LineSpans,
    size: f32,
    font: Font,
    wraps: bool,
    marks: Vec<Mark>,
    links: Vec<Link<'a>>,
}

/// `content`: a text editor that shows `text`, 4 px in from its sides, and 2 px from above if it `wraps`.
pub fn carets<'a, M: 'a>(content: impl Into<Element<'a, M>>, text: &'a str, spans: LineSpans, size: f32, font: Font, wraps: bool, marks: Vec<Mark>, links: Vec<Link<'a>>) -> Element<'a, M> {
    Element::new(Carets { content: content.into(), text, spans, size, font, wraps, marks, links })
}

/// Where a mark is, from the block's corner.
enum Place {
    Caret { at: Point, name: f32 },
    Wash(Vec<Rectangle>),
}

struct State {
    /// The same text laid out once more, as iced doesn't tell where a place in its editor is.
    twin: Option<(String, LineSpans, f32, f32, Editor)>,
    places: Vec<Place>,
    /// Where each link is, and the one under the pointer.
    links: Vec<Vec<Rectangle>>,
    over: Option<usize>,
    /// The names, by whose they are.
    flags: Vec<(String, Animation<bool>)>,
    hover: Option<usize>,
    begun: Instant,
    now: Instant,
}

impl State {
    fn link_at(&self, layout: Layout<'_>, cursor: mouse::Cursor) -> Option<usize> {
        let p = cursor.position_in(layout.bounds())?;
        // A click at the very edge goes beside the link.
        self.links.iter().position(|all| all.iter().any(|r| r.contains(p) && p.x > r.x + 3.0 && p.x < r.x + r.width - 3.0))
    }
}

fn floor(text: &str, mut at: usize) -> usize {
    at = at.min(text.len());
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    at
}

impl<M> Carets<'_, M> {
    fn line(&self) -> f32 {
        self.size * 1.3
    }

    fn places(&self, s: &mut State, width: f32) -> Vec<Place> {
        if self.marks.is_empty() && self.links.is_empty() {
            s.twin = None;
            s.links.clear();
            return Vec::new();
        }
        let inset = Vector::new(4.0, if self.wraps { 2.0 } else { 0.0 });
        let place = |at: usize| position_of(self.text, floor(self.text, at));
        let same = s.links.len() == self.links.len();
        if !same || !s.twin.as_ref().is_some_and(|t| t.0 == self.text && t.1 == self.spans && (t.2, t.3) == (width, self.size)) {
            let mut e = Editor::with_text(self.text);
            let mut spans = SpanHl::new(&self.spans);
            let wrap = if self.wraps { Wrapping::default() } else { Wrapping::None };
            e.update(Size::new(width - 8.0, f32::INFINITY), self.font, self.size.into(), Default::default(), wrap, &mut spans);
            e.highlight(self.font, &mut spans, |h| format(h, &Theme::Dark));
            s.links = self.links.iter().map(|l| {
                e.move_to(Cursor { position: place(l.range.end), selection: Some(place(l.range.start)) });
                match e.selection() {
                    Selection::Range(all) => all.into_iter().map(|r| r + inset).collect(),
                    Selection::Caret(_) => Vec::new(),
                }
            }).collect();
            s.twin = Some((self.text.into(), self.spans.clone(), width, self.size, e));
        }
        let Some((.., twin)) = &mut s.twin else { return Vec::new() };
        self.marks.iter().map(|m| match m {
            Mark::Caret { at, name, .. } => {
                twin.perform(text::editor::Action::Move(text::editor::Motion::DocumentStart));
                twin.move_to(Cursor { position: place(*at), selection: None });
                let at = match twin.selection() {
                    Selection::Caret(p) => p + inset,
                    Selection::Range(_) => Point::ORIGIN,
                };
                Place::Caret { at, name: super::lead::measure(name, ts(FLAG)) }
            }
            Mark::Wash { range, .. } => {
                twin.move_to(Cursor { position: place(range.end), selection: Some(place(range.start)) });
                let all = match twin.selection() {
                    Selection::Range(all) => all.into_iter().map(|r| r + inset).collect(),
                    Selection::Caret(_) => Vec::new(),
                };
                Place::Wash(all)
            }
        }).collect()
    }

    /// Whether something moves, so that another frame is needed.
    fn busy(&self, s: &State, now: Instant) -> bool {
        let moves = self.marks.iter().any(|m| match m {
            Mark::Caret { typing, .. } => *typing,
            Mark::Wash { since, .. } => now.saturating_duration_since(*since) < SHINE,
        });
        anim::on() && (moves || s.flags.iter().any(|f| f.1.is_animating(now)))
    }

    fn settle_flags(&self, s: &mut State, now: Instant) {
        let carets = self.marks.iter().enumerate().filter_map(|(i, m)| if let Mark::Caret { name, typing, .. } = m { Some((i, name, *typing)) } else { None });
        let old = std::mem::take(&mut s.flags);
        for (i, name, typing) in carets {
            let shown = typing || s.hover == Some(i);
            let flag = old.iter().find(|f| f.0 == *name).map_or_else(|| anim::motion(shown, 250), |f| f.1.clone());
            s.flags.push((name.clone(), if flag.value() == shown { flag } else { flag.go(shown, now) }));
        }
    }
}

impl<M> Widget<M, Theme, Renderer> for Carets<'_, M> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }
    fn state(&self) -> tree::State {
        let now = Instant::now();
        tree::State::new(State { twin: None, places: Vec::new(), links: Vec::new(), over: None, flags: Vec::new(), hover: None, begun: now, now })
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
        // Here and not in `diff`, which a new block never gets.
        let s = tree.state.downcast_mut::<State>();
        s.now = Instant::now();
        self.settle_flags(s, s.now);
        s.places = self.places(s, node.size().width);
        node
    }
    fn operate(&mut self, tree: &mut Tree, layout: Layout<'_>, renderer: &Renderer, op: &mut dyn Operation) {
        self.content.as_widget_mut().operate(&mut tree.children[0], layout, renderer, op);
    }
    fn update(&mut self, tree: &mut Tree, event: &Event, layout: Layout<'_>, cursor: mouse::Cursor, renderer: &Renderer, clipboard: &mut dyn Clipboard, shell: &mut Shell<'_, M>, viewport: &Rectangle) {
        self.content.as_widget_mut().update(&mut tree.children[0], event, layout, cursor, renderer, clipboard, shell, viewport);
        let s = tree.state.downcast_mut::<State>();
        if matches!(event, Event::Mouse(_)) && !(self.links.is_empty() && s.over.is_none()) {
            let over = s.link_at(layout, cursor);
            if over != s.over {
                s.over = over;
                shell.request_redraw();
            }
        }
        if self.marks.is_empty() {
            return;
        }
        match event {
            Event::Window(window::Event::RedrawRequested(now)) => {
                s.now = *now;
                if self.busy(s, *now) {
                    shell.request_redraw();
                }
            }
            Event::Mouse(mouse::Event::CursorMoved { .. } | mouse::Event::CursorLeft) => {
                let corner = layout.position() - Point::ORIGIN;
                let line = Size::new(2.0, self.line());
                let near = |p: &Place| matches!(p, Place::Caret { at, .. } if cursor.is_over(Rectangle::new(*at + corner, line).expand(NEAR)));
                let hover = s.places.iter().position(near);
                if hover != s.hover {
                    s.hover = hover;
                    self.settle_flags(s, Instant::now());
                    shell.request_redraw();
                }
            }
            _ => {}
        }
    }
    fn mouse_interaction(&self, tree: &Tree, layout: Layout<'_>, cursor: mouse::Cursor, viewport: &Rectangle, renderer: &Renderer) -> mouse::Interaction {
        // Under a menu or window the pointer isn't here.
        let over = tree.state.downcast_ref::<State>().link_at(layout, cursor);
        if over.and_then(|i| self.links.get(i)).is_some_and(|l| l.opens) {
            return mouse::Interaction::Pointer;
        }
        self.content.as_widget().mouse_interaction(&tree.children[0], layout, cursor, viewport, renderer)
    }
    fn draw(&self, tree: &Tree, renderer: &mut Renderer, theme: &Theme, style: &renderer::Style, layout: Layout<'_>, cursor: mouse::Cursor, viewport: &Rectangle) {
        self.content.as_widget().draw(&tree.children[0], renderer, theme, style, layout, cursor, viewport);
        let s = tree.state.downcast_ref::<State>();
        let (b, line) = (layout.bounds(), self.line());
        let corner = b.position() - Point::ORIGIN;
        let over = s.over.filter(|_| cursor.position().is_some()).and_then(|i| s.links.get(i));
        if let Some(all) = over {
            let mut p = Paint::new(renderer, b, *viewport);
            for r in all {
                p.fill(Rectangle::new(Point::new(r.x + corner.x, r.y + corner.y + r.height - 2.0), Size::new(r.width, 1.0)), 0.0, resolve("blue"));
            }
        }
        let mut flags = s.flags.iter();
        for (m, place) in self.marks.iter().zip(&s.places) {
            match (m, place) {
                (Mark::Wash { color, since, .. }, Place::Wash(all)) => {
                    let left = 1.0 - s.now.saturating_duration_since(*since).as_secs_f32() / SHINE.as_secs_f32();
                    // Without animations nothing would take it away again.
                    if left > 0.0 && anim::on() {
                        let mut p = Paint::new(renderer, b, *viewport);
                        all.iter().for_each(|r| p.fill(*r + corner, 5.0, alpha(*color, 0.35 * left)));
                    }
                }
                (Mark::Caret { name, color, typing, .. }, Place::Caret { at, name: wide }) => {
                    let at = *at + corner;
                    let shown = flags.next().map_or(0.0, |f| f.1.interpolate(0.0, 1.0, s.now));
                    // Over the words of its own and the next block.
                    let Some(clip) = viewport.intersection(&Rectangle::new(Point::new(viewport.x, at.y - 40.0), Size::new(viewport.width, line + 80.0))) else { continue };
                    renderer.with_layer(clip, |r| {
                        let mut p = Paint::new(r, b, clip);
                        p.fill(Rectangle::new(Point::new(at.x - 1.0, at.y), Size::new(2.0, line)), 1.0, *color);
                        p.circle(Point::new(at.x, at.y), 6.0, *color);
                        if shown > 0.0 {
                            let (pad, high, dots) = (ts(7.0), ts(19.0), if *typing { ts(21.0) } else { 0.0 });
                            let wide = wide + pad * 2.0 + dots;
                            let (flag, side) = flag_at(at, line, Size::new(wide, high), viewport);
                            let (x, r) = (flag.x, ts(9.0));
                            let sharp = if x < at.x - 2.0 { r } else { 0.0 };
                            let radius = iced::border::Radius { top_left: if side == Side::Below { sharp } else { r }, top_right: r, bottom_right: r, bottom_left: if side == Side::Above { sharp } else { r } };
                            p.quad(flag, Border { radius, ..Border::default() }, Shadow::default(), alpha(*color, shown).into());
                            let ink = alpha(on(*color), shown);
                            p.label(name, Point::new(x + pad, flag.center_y()), ts(FLAG), SEMIBOLD, ink, iced::widget::text::Alignment::Left);
                            if *typing {
                                let t = s.now.saturating_duration_since(s.begun).as_secs_f32();
                                for i in 0..3 {
                                    let hop = if anim::on() { hop(t - i as f32 * 0.12) } else { 0.0 };
                                    let x = x + wide - pad - ts(2.0) - ts(6.5) * (2 - i) as f32;
                                    p.circle(Point::new(x, flag.center_y() + ts(1.0) - ts(3.0) * hop), ts(4.0), ink);
                                }
                            }
                        }
                    });
                }
                _ => {}
            }
        }
    }
    fn overlay<'b>(&'b mut self, tree: &'b mut Tree, layout: Layout<'b>, renderer: &Renderer, viewport: &Rectangle, translation: Vector) -> Option<overlay::Element<'b, M, Theme, Renderer>> {
        let s = tree.state.downcast_ref::<State>();
        if let Some((link, all)) = s.over.and_then(|i| Some((self.links.get(i)?, s.links.get(i)?.first()?))) {
            return Some(label(*all + (layout.position() - Point::ORIGIN) + translation, &link.lead));
        }
        self.content.as_widget_mut().overlay(&mut tree.children[0], layout, renderer, viewport, translation)
    }
}

#[derive(Debug, PartialEq)]
enum Side {
    Above,
    Below,
    Beside,
}

/// Where a name goes so that all of it is in `view`: beside the cursor if there's only room for one line, as in short code.
fn flag_at(at: Point, line: f32, size: Size, view: &Rectangle) -> (Rectangle, Side) {
    let (y, side) = if at.y - size.height >= view.y {
        (at.y - size.height + 1.0, Side::Above)
    } else if at.y + line + size.height - 1.0 <= view.y + view.height {
        (at.y + line - 1.0, Side::Below)
    } else {
        (at.y + (line - size.height) / 2.0, Side::Beside)
    };
    let x = if side == Side::Beside { at.x + 6.0 } else { at.x - 1.0 };
    (Rectangle::new(Point::new(x.min(view.x + view.width - size.width).max(view.x), y), size), side)
}

/// How high a dot is, 0 to 1, after `t` seconds of hopping.
fn hop(t: f32) -> f32 {
    let t = t.rem_euclid(0.9) / 0.9;
    if t < 0.5 { (t * 2.0 * std::f32::consts::PI).sin().max(0.0) } else { 0.0 }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::docs::spans::line_spans;
    use iced::widget::{container, text_editor};
    use kanban_core::markdown::{Span, Style};

    const TEXT: &str = "The server puts everyone's changes in order, and each computer keeps a full copy.\nA second line";

    fn mark(at: usize, typing: bool) -> Mark {
        Mark::Caret { at, name: "Sam".into(), color: Color::WHITE, typing }
    }

    /// Lays the block out 300 px wide, and gives the marks' places and how high it is.
    fn places(spans: &[Span], marks: Vec<Mark>) -> (Vec<Place>, f32) {
        let content = text_editor::Content::with_text(TEXT);
        let spans = line_spans(TEXT, spans);
        let body = Font::with_name("Segoe UI");
        let editor = text_editor(&content).highlight_with::<SpanHl>(spans.clone(), format).font(body).size(14.0).padding([2, 4]);
        let mut c: Carets<'_, ()> = Carets { content: editor.into(), text: TEXT, spans, size: 14.0, font: body, wraps: true, marks, links: Vec::new() };
        let mut tree = Tree::new(&c as &dyn Widget<(), Theme, Renderer>);
        let renderer = iced_test::futures::futures::executor::block_on(<Renderer as iced::advanced::renderer::Headless>::new(body, 14.0.into(), None)).unwrap();
        let limits = layout::Limits::new(Size::ZERO, Size::new(300.0, 1000.0));
        let node = c.layout(&mut tree, &renderer, &limits);
        let s = tree.state.downcast_mut::<State>();
        assert_eq!(s.flags.len(), c.marks.iter().filter(|m| matches!(m, Mark::Caret { .. })).count(), "a new block has its names too");
        (std::mem::take(&mut s.places), node.size().height)
    }

    #[test]
    fn a_name_is_never_cut_off() {
        let size = Size::new(60.0, 19.0);
        let view = |h: f32| Rectangle::new(Point::new(10.0, 100.0), Size::new(300.0, h));
        for (y, high, side) in [(140.0, 200.0, Side::Above), (102.0, 200.0, Side::Below), (102.0, 26.0, Side::Beside)] {
            for x in [10.0, 150.0, 309.0] {
                let (flag, s) = flag_at(Point::new(x, y), 18.0, size, &view(high));
                assert_eq!(s, side);
                assert!(flag.is_within(&view(high)), "{flag:?} at {x}, {y}");
            }
        }
    }

    fn caret(p: &Place) -> Point {
        if let Place::Caret { at, .. } = p { *at } else { panic!() }
    }

    #[test]
    fn it_is_where_the_editor_has_it() {
        let second = TEXT.find('\n').unwrap() + 1;
        let at = [0, 4, 70, second, TEXT.len()];
        let (p, high) = places(&[], at.map(|a| mark(a, false)).into());
        let p: Vec<Point> = p.iter().map(caret).collect();
        assert_eq!(p[0], Point::new(4.0, 2.0));
        assert!(p[1].x > p[0].x && p[1].y == p[0].y);
        assert!(p[2].y > p[0].y, "the first line wraps: {p:?}");
        assert!(p[3].x == 4.0 && p[3].y > p[2].y && p[4].y == p[3].y && p[4].x > 60.0, "{p:?}");
        // Both have the same lines, or the last one would be elsewhere.
        assert!((p[4].y + 14.0 * 1.3 + 2.0 - high).abs() < 1.0, "{p:?} in {high}");
        // Bold words are wider.
        let bold = Span { range: 0..10, style: Style::Bold };
        let (wide, _) = places(&[bold], vec![mark(10, false)]);
        let (thin, _) = places(&[], vec![mark(10, false)]);
        assert!(caret(&wide[0]).x > caret(&thin[0]).x + 1.0);
        // A place that isn't there any more, or is within a letter, is no reason to fall over.
        places(&[], vec![mark(5000, false), Mark::Wash { range: 3..9000, color: Color::WHITE, since: Instant::now() }]);
    }

    #[test]
    fn only_a_link_that_opens_at_a_click_has_the_hand() {
        let content = text_editor::Content::with_text(TEXT);
        let body = Font::with_name("Segoe UI");
        let hands = |opens: bool| {
            let editor = text_editor(&content).font(body).size(14.0).padding([2, 4]).on_action(|_| ());
            let links = vec![Link { range: 4..10, opens, lead: Box::new(|| ("", String::new())) }];
            let mut c: Carets<'_, ()> = Carets { content: editor.into(), text: TEXT, spans: vec![], size: 14.0, font: body, wraps: true, marks: vec![], links };
            let mut tree = Tree::new(&c as &dyn Widget<(), Theme, Renderer>);
            let renderer = iced_test::futures::futures::executor::block_on(<Renderer as iced::advanced::renderer::Headless>::new(body, 14.0.into(), None)).unwrap();
            let node = c.layout(&mut tree, &renderer, &layout::Limits::new(Size::ZERO, Size::new(300.0, 1000.0)));
            (0..300).filter(|x| {
                let at = mouse::Cursor::Available(Point::new(*x as f32, 10.0));
                let look = c.mouse_interaction(&tree, Layout::new(&node), at, &Rectangle::INFINITE, &renderer);
                assert!(matches!(look, mouse::Interaction::Pointer | mouse::Interaction::Text));
                look == mouse::Interaction::Pointer
            }).collect::<Vec<_>>()
        };
        let on = hands(true);
        // "server", after "The ".
        assert!((15..40).contains(&on[0]) && (20..50).contains(&on.len()), "{on:?}");
        assert!(hands(false).is_empty());
    }

    #[test]
    fn new_words_shine_where_they_are() {
        let wash = |range| Mark::Wash { range, color: Color::WHITE, since: Instant::now() };
        // After a cursor, as its place is worked out with the same text.
        let (p, _) = places(&[], vec![wash(0..3), mark(5, false), wash(0..TEXT.len())]);
        let Place::Wash(first) = &p[0] else { panic!() };
        assert!(first.len() == 1 && first[0].x == 4.0 && first[0].width > 10.0, "{first:?}");
        assert!(caret(&p[1]).x > 10.0);
        let Place::Wash(all) = &p[2] else { panic!() };
        assert!(all.len() >= 3);
    }

    #[test]
    fn nobody_typing_draws_nothing() {
        let t0 = Instant::now();
        let later = t0 + Duration::from_secs(10);
        let busy = |marks: Vec<Mark>, now| {
            let c: Carets<'_, ()> = Carets { content: container("").into(), text: TEXT, spans: vec![], size: 14.0, font: SEMIBOLD, wraps: true, marks, links: Vec::new() };
            let mut s = State { twin: None, places: vec![], links: vec![], over: None, flags: vec![], hover: None, begun: t0, now: t0 };
            c.settle_flags(&mut s, t0);
            c.busy(&s, now)
        };
        assert!(!busy(vec![mark(0, false), mark(5, false)], t0));
        assert!(busy(vec![mark(0, true)], later));
        let wash = || vec![Mark::Wash { range: 0..3, color: Color::WHITE, since: t0 }];
        assert!(busy(wash(), t0) && !busy(wash(), t0 + SHINE));
        anim::set_on(false);
        assert!(!busy(vec![mark(0, true)], t0) && !busy(wash(), t0));
        anim::set_on(true);
    }

    #[test]
    fn a_name_stays_for_a_moment_after_the_last_key() {
        let t0 = Instant::now();
        let with = |typing| Carets::<'_, ()> { content: container("").into(), text: TEXT, spans: vec![], size: 14.0, font: SEMIBOLD, wraps: true, marks: vec![mark(0, typing)], links: Vec::new() };
        let mut s = State { twin: None, places: vec![], links: vec![], over: None, flags: vec![], hover: None, begun: t0, now: t0 };
        with(true).settle_flags(&mut s, t0);
        with(false).settle_flags(&mut s, t0);
        assert!(with(false).busy(&s, t0 + Duration::from_millis(100)));
        assert!(!with(false).busy(&s, t0 + Duration::from_millis(300)));
        // It comes back under the pointer.
        s.hover = Some(0);
        with(false).settle_flags(&mut s, t0 + Duration::from_secs(1));
        assert!(s.flags[0].1.value());
    }
}
