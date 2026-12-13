//! The control everything clickable is built from: content with a painted background that knows how far
//! it is pointed at, switched on, just shown or just clicked, and asks for frames only while that changes.
use super::fx;
use crate::app::anim;
use crate::icons::{self, IconHandle};
use iced::advanced::widget::{Operation, Tree, tree};
use iced::advanced::{Clipboard, Layout, Renderer as _, Shell, Widget, layout, mouse, overlay, renderer};
use iced::{Animation, Background, Border, Color, Element, Event, Font, Length, Pixels, Point, Radians, Rectangle, Renderer, Shadow, Size, Theme, Transformation, Vector, alignment, window};
use std::time::{Duration, Instant};

/// How far each change has come, 0 to 1.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Look {
    pub hover: f32,
    pub on: f32,
    /// 1 once the control has finished appearing.
    pub enter: f32,
    /// Seconds since a click that worked, while its effect lasts.
    pub click: Option<f32>,
    /// Seconds since it was pointed at or switched on, while `linger` lasts.
    pub lit: Option<f32>,
}

/// Draws for a `Live`, in window pixels.
pub struct Paint<'r> {
    r: &'r mut Renderer,
    pub bounds: Rectangle,
    clip: Rectangle,
}

impl<'r> Paint<'r> {
    pub fn new(r: &'r mut Renderer, bounds: Rectangle, clip: Rectangle) -> Paint<'r> {
        Paint { r, bounds, clip }
    }
    pub fn fill(&mut self, at: Rectangle, radius: f32, color: impl Into<Background>) {
        self.quad(at, iced::border::rounded(radius), Shadow::default(), color.into());
    }

    pub fn raised(&mut self, at: Rectangle, radius: f32, color: Color, a: f32) {
        self.quad(at, iced::border::rounded(radius), Shadow { color: Color::from_rgba(0.0, 0.0, 0.0, a), offset: Vector::new(0.0, 4.0), blur_radius: 12.0 }, color.into());
    }

    pub fn quad(&mut self, bounds: Rectangle, border: Border, shadow: Shadow, bg: Background) {
        if bounds.width > 0.0 && bounds.height > 0.0 {
            self.r.fill_quad(renderer::Quad { bounds, border, shadow, snap: false }, bg);
        }
    }

    pub fn circle(&mut self, at: Point, across: f32, color: impl Into<Background>) {
        self.fill(Rectangle::new(Point::new(at.x - across / 2.0, at.y - across / 2.0), Size::new(across, across)), across / 2.0, color);
    }

    /// An icon centred on `at`, turned by `angle` (radians).
    pub fn icon(&mut self, icon: &Option<IconHandle>, at: Point, size: f32, color: Color, angle: f32) {
        use iced::advanced::{image::Renderer as _, svg::Renderer as _};
        let bounds = Rectangle::new(Point::new(at.x - size / 2.0, at.y - size / 2.0), Size::new(size, size));
        if size < 1.0 {
            return;
        }
        match icon {
            Some(IconHandle::Svg(h)) => self.r.draw_svg(iced::advanced::svg::Svg::new(h.clone()).color(color).rotation(Radians(angle)).opacity(color.a), bounds, self.clip),
            Some(IconHandle::Image(h)) => self.r.draw_image(iced::advanced::image::Image::new(h.clone()).rotation(Radians(angle)), bounds, self.clip),
            None => {}
        }
    }

    /// A drawing that keeps its own colors.
    pub fn svg(&mut self, svg: iced::advanced::svg::Svg, at: Rectangle) {
        use iced::advanced::svg::Renderer as _;
        self.r.draw_svg(svg, at, self.clip);
    }

    /// A picture of something lifted, turned by `angle` (radians), with its shadow.
    pub fn picture(&mut self, picture: &iced::advanced::image::Handle, at: Rectangle, angle: f32) {
        use iced::advanced::image::Renderer as _;
        // The turned picture covers all of this but the shadow.
        let shadow = Shadow { color: Color::from_rgba(0.0, 0.0, 0.0, 0.55), offset: Vector::new(0.0, 14.0), blur_radius: 36.0 };
        self.quad(at.shrink(12.0), iced::border::rounded(14.0), shadow, Color::BLACK.into());
        self.r.draw_image(iced::advanced::image::Image::new(picture.clone()).rotation(Radians(angle)), at, self.clip);
    }

    pub fn label(&mut self, t: &str, at: Point, size: f32, font: Font, color: Color, align: iced::widget::text::Alignment) {
        use iced::advanced::text::{self, Renderer as _};
        let line = text::Text {
            content: t.to_string(),
            bounds: Size::new(f32::INFINITY, size * 1.4),
            size: Pixels(size),
            line_height: Default::default(),
            font,
            align_x: align,
            align_y: alignment::Vertical::Center,
            shaping: text::Shaping::Advanced,
            wrapping: text::Wrapping::None,
        };
        self.r.fill_text(line, at, color, self.clip);
    }
}

/// A fill that has risen to `t` of a shape's height, or (`across`) its width: one rounded shape with a
/// hard-stopped gradient, so it never leaves the round corners.
pub fn poured(low: Color, high: Color, t: f32, across: bool) -> Background {
    if t <= 0.0 {
        return high.into();
    }
    if t >= 1.0 {
        return low.into();
    }
    let angle = if across { std::f32::consts::FRAC_PI_2 } else { 0.0 };
    let g = iced::gradient::Linear::new(Radians(angle)).add_stop(0.0, low).add_stop(t, low).add_stop((t + 0.001).min(1.0), high).add_stop(1.0, high);
    Background::Gradient(g.into())
}

type PaintFn<'a> = Box<dyn Fn(&mut Paint<'_>, Look) + 'a>;

pub struct Live<'a, M> {
    content: Element<'a, M>,
    paint: PaintFn<'a>,
    ink: Option<Box<dyn Fn(Look) -> Color + 'a>>,
    press: Option<M>,
    on: bool,
    ms: (u64, u64),
    enter: Option<(u64, u64)>,
    collapsed: Option<f32>,
    from_end: bool,
    keep: f32,
    linger: f32,
    sparks: Option<Box<dyn Fn(Rectangle) -> Vec<fx::Burst> + 'a>>,
    hide_on_click: bool,
    hoverable: bool,
    on_focus: bool,
    shift: Option<Box<dyn Fn(Look) -> Vector + 'a>>,
    zoom: Option<Box<dyn Fn(Look) -> f32 + 'a>>,
    veil: Color,
    push: f32,
    key: u64,
    pulse: Option<u64>,
}

pub fn live<'a, M: Clone + 'a>(content: impl Into<Element<'a, M>>, paint: impl Fn(&mut Paint<'_>, Look) + 'a) -> Live<'a, M> {
    Live {
        content: content.into(),
        paint: Box::new(paint),
        ink: None,
        press: None,
        on: false,
        ms: (120, 180),
        enter: None,
        collapsed: None,
        from_end: false,
        keep: 0.0,
        linger: 0.0,
        sparks: None,
        hide_on_click: false,
        hoverable: false, on_focus: false,
        shift: None,
        zoom: None,
        veil: Color::TRANSPARENT,
        push: 0.0,
        key: 0,
        pulse: None,
    }
}

impl<'a, M: Clone + 'a> Live<'a, M> {
    pub fn on_press(self, m: M) -> Self {
        self.on_press_maybe(Some(m))
    }
    pub fn on_press_maybe(mut self, m: Option<M>) -> Self {
        self.press = m;
        self
    }
    /// The state `Look::on` moves to.
    pub fn on(mut self, on: bool) -> Self {
        self.on = on;
        self
    }
    /// How long pointing and switching take.
    pub fn ms(mut self, hover: u64, on: u64) -> Self {
        self.ms = (hover, on);
        self
    }
    /// Appears after `delay` ms, over `ms`.
    pub fn enter(mut self, delay: u64, ms: u64) -> Self {
        self.enter = Some((delay, ms));
        self
    }
    /// Only `width` wide while off; `on` widens it to fit its content.
    pub fn collapsed(mut self, width: f32) -> Self {
        self.collapsed = Some(width);
        self
    }
    /// A collapsed control shows the end of its content instead of the start.
    pub fn show_end(mut self) -> Self {
        self.from_end = true;
        self
    }
    /// The content's text color.
    pub fn ink(mut self, f: impl Fn(Look) -> Color + 'a) -> Self {
        self.ink = Some(Box::new(f));
        self
    }
    /// Keeps `Look::click` for `secs` after a click that worked. `hide`: the content goes meanwhile (the painter shows something else).
    pub fn after_click(mut self, secs: f32, hide: bool) -> Self {
        self.keep = secs;
        self.hide_on_click = hide;
        self
    }
    /// Counts `Look::lit` for `secs` each time it is pointed at or switched on.
    pub fn linger(mut self, secs: f32) -> Self {
        self.linger = secs;
        self
    }
    /// Reacts to pointing although it can't be pressed itself.
    pub fn hoverable(mut self) -> Self {
        self.hoverable = true;
        self
    }
    /// `Look::on` follows whether the text box inside is being typed in.
    pub fn on_focus(mut self) -> Self {
        self.on_focus = true;
        self
    }
    /// Draws everything moved by this much. The place that takes the mouse stays put.
    pub fn shift(mut self, f: impl Fn(Look) -> Vector + 'a) -> Self {
        self.shift = Some(Box::new(f));
        self
    }
    /// Draws everything this many times as large, around its middle. The place that takes the mouse stays put.
    pub fn zoom(mut self, f: impl Fn(Look) -> f32 + 'a) -> Self {
        self.zoom = Some(Box::new(f));
        self
    }
    /// Lays the content out this far to the right, without giving it less room.
    pub fn push(mut self, by: f32) -> Self {
        self.push = by;
        self
    }
    /// Covers it with this color, which is how something fades into what is behind it.
    pub fn veil(mut self, color: Color) -> Self {
        self.veil = color;
        self
    }
    /// What it stands for. When something else takes its place, it starts afresh.
    pub fn key(mut self, id: impl std::hash::Hash) -> Self {
        self.key = super::hash(id);
        self
    }
    /// A new `value` counts as a click: `Look::click` for `secs`, and the sparks.
    pub fn pulse(mut self, value: impl std::hash::Hash, secs: f32) -> Self {
        self.pulse = Some(super::hash(value));
        self.keep = secs;
        self
    }
    /// What a click that worked throws.
    pub fn sparks(mut self, f: impl Fn(Rectangle) -> Vec<fx::Burst> + 'a) -> Self {
        self.sparks = Some(Box::new(f));
        self
    }
}

impl<M> Live<'_, M> {
    /// The bursts of a click on a control seen at `bounds`, in window coordinates.
    fn sparks_at(&self, bounds: Rectangle, cursor: mouse::Cursor) -> Vec<fx::Burst> {
        let mut all = self.sparks.as_ref().map_or_else(Vec::new, |f| f(bounds));
        for b in &mut all {
            b.from = Rectangle::new(fx::in_window(b.from.position(), cursor.land().position()), b.from.size());
        }
        all
    }
}

struct State {
    now: Instant,
    hover: Animation<bool>,
    on: Animation<bool>,
    enter: Option<Animation<bool>>,
    pressed: bool,
    /// When it was clicked and how many actions had failed by then.
    asked: Option<u32>,
    clicked: Option<Instant>,
    /// Pointed at or on, and since when.
    lit: (bool, Option<Instant>),
    pulse: Option<u64>,
    pulsed: bool,
    key: u64,
}

impl State {
    fn look(&self, keep: f32, linger: f32) -> Look {
        let at = |a: &Animation<bool>| a.interpolate(0.0, 1.0, self.now);
        Look {
            hover: at(&self.hover),
            on: at(&self.on),
            enter: self.enter.as_ref().map_or(1.0, at),
            click: self.clicked.map(|c| self.now.saturating_duration_since(c).as_secs_f32()).filter(|s| *s < keep).map(|s| if anim::on() { s } else { s.max(0.5) }),
            lit: self.lit.1.map(|c| self.now.saturating_duration_since(c).as_secs_f32()).filter(|s| *s < linger && anim::on()),
        }
    }
    fn moving(&self) -> bool {
        self.hover.is_animating(self.now) || self.on.is_animating(self.now) || self.enter.as_ref().is_some_and(|e| e.is_animating(self.now))
    }
}

impl<'a, M: Clone + 'a> Widget<M, Theme, Renderer> for Live<'a, M> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }
    fn state(&self) -> tree::State {
        let now = Instant::now();
        tree::State::new(State {
            now,
            hover: anim::motion(false, self.ms.0),
            on: anim::motion(self.on, self.ms.1),
            enter: self.enter.filter(|_| anim::on()).map(|(delay, ms)| anim::motion(false, ms).delay(Duration::from_millis(delay)).go(true, now)),
            pressed: false,
            asked: None,
            clicked: None,
            lit: (false, None),
            pulse: self.pulse,
            pulsed: false,
            key: self.key,
        })
    }
    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }
    fn diff(&self, tree: &mut Tree) {
        if tree.state.downcast_ref::<State>().key != self.key {
            (tree.state, tree.children) = (self.state(), self.children());
            return;
        }
        let s = tree.state.downcast_mut::<State>();
        if !self.on_focus && s.on.value() != self.on {
            s.on = anim::motion(!self.on, self.ms.1).go(self.on, Instant::now());
        }
        if s.pulse != self.pulse {
            s.pulse = self.pulse;
            s.pulsed = true;
        }
        tree.diff_children(std::slice::from_ref(&self.content));
    }
    fn size(&self) -> Size<Length> {
        let s = self.content.as_widget().size();
        if self.collapsed.is_some() { Size::new(Length::Shrink, s.height) } else { s }
    }
    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &layout::Limits) -> layout::Node {
        let on = tree.state.downcast_ref::<State>().look(0.0, 0.0).on;
        let node = self.content.as_widget_mut().layout(&mut tree.children[0], renderer, limits);
        let full = node.size();
        let width = self.collapsed.map_or(full.width, |w| w.min(full.width) + (full.width - w.min(full.width)) * on);
        let x = if self.from_end { width - full.width } else { self.push };
        layout::Node::with_children(Size::new(width, full.height), vec![node.move_to(Point::new(x, 0.0))])
    }
    fn operate(&mut self, tree: &mut Tree, layout: Layout<'_>, renderer: &Renderer, op: &mut dyn Operation) {
        self.content.as_widget_mut().operate(&mut tree.children[0], layout.child(0), renderer, op);
    }
    fn update(&mut self, tree: &mut Tree, event: &Event, layout: Layout<'_>, cursor: mouse::Cursor, renderer: &Renderer, clipboard: &mut dyn Clipboard, shell: &mut Shell<'_, M>, viewport: &Rectangle) {
        let bounds = layout.bounds();
        let over = cursor.is_over(bounds);
        // Content that sticks out of a collapsed control can't be clicked.
        let inner = if self.collapsed.is_some() && !over { mouse::Cursor::Unavailable } else { cursor };
        self.content.as_widget_mut().update(&mut tree.children[0], event, layout.child(0), inner, renderer, clipboard, shell, viewport);
        let s = tree.state.downcast_mut::<State>();
        if self.on_focus {
            let mut focus = Focus(false);
            self.content.as_widget_mut().operate(&mut tree.children[0], layout.child(0), renderer, &mut focus);
            if s.on.value() != focus.0 {
                s.on = anim::motion(!focus.0, self.ms.1).go(focus.0, Instant::now());
                shell.request_redraw();
            }
        }
        if let Event::Window(window::Event::RedrawRequested(now)) = event {
            s.now = *now;
            if s.asked.take().is_some_and(|f| f == fx::failures()) && self.keep > 0.0 {
                s.clicked = Some(*now);
            }
            if std::mem::take(&mut s.pulsed) {
                s.clicked = Some(*now);
                for b in self.sparks_at(bounds, cursor) {
                    fx::burst(&b, *now);
                }
            }
            if s.clicked.is_some_and(|c| now.saturating_duration_since(c).as_secs_f32() >= self.keep) {
                s.clicked = None;
            }
        }
        let hover = over && (self.press.is_some() || self.hoverable);
        if s.hover.value() != hover && !matches!(event, Event::Keyboard(_)) {
            s.now = s.now.max(Instant::now());
            let now = s.now;
            s.hover = anim::motion(!hover, self.ms.0).go(hover, now);
            shell.request_redraw();
        }
        let lit = s.hover.value() || s.on.value();
        if lit != s.lit.0 {
            s.lit = (lit, if lit { Some(s.now.max(Instant::now())) } else { s.lit.1 });
        }
        if s.moving() || s.clicked.is_some() || s.look(0.0, self.linger).lit.is_some() {
            shell.request_redraw();
            if self.collapsed.is_some() && s.on.is_animating(s.now) {
                shell.invalidate_layout();
            }
        }
        if shell.is_event_captured() {
            return;
        }
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) if over && self.press.is_some() => {
                s.pressed = true;
                shell.capture_event();
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) if std::mem::take(&mut s.pressed) && hover => {
                if let Some(m) = &self.press {
                    shell.publish(m.clone());
                    s.asked = Some(fx::failures());
                    if self.pulse.is_none() {
                        self.sparks_at(bounds, cursor).into_iter().for_each(fx::on_success);
                    }
                    shell.request_redraw();
                    shell.capture_event();
                }
            }
            _ => {}
        }
    }
    fn mouse_interaction(&self, tree: &Tree, layout: Layout<'_>, cursor: mouse::Cursor, viewport: &Rectangle, renderer: &Renderer) -> mouse::Interaction {
        if !cursor.is_over(layout.bounds()) {
            return mouse::Interaction::default();
        }
        let inner = self.content.as_widget().mouse_interaction(&tree.children[0], layout.child(0), cursor, viewport, renderer);
        if inner == mouse::Interaction::default() && self.press.is_some() { mouse::Interaction::Pointer } else { inner }
    }
    fn draw(&self, tree: &Tree, renderer: &mut Renderer, theme: &Theme, style: &renderer::Style, layout: Layout<'_>, cursor: mouse::Cursor, viewport: &Rectangle) {
        let s = tree.state.downcast_ref::<State>();
        let look = s.look(self.keep, self.linger);
        let bounds = layout.bounds();
        if bounds.intersection(viewport).is_none() {
            return;
        }
        let by = self.shift.as_ref().map_or(Vector::ZERO, |f| f(look));
        if by != Vector::ZERO {
            renderer.with_translation(by, |r| self.draw_at(tree, r, theme, style, layout, cursor, &(*viewport - by), look));
            return self.draw_veil(renderer, bounds, viewport);
        }
        let zoom = self.zoom.as_ref().map_or(1.0, |f| f(look));
        if (zoom - 1.0).abs() > 0.001 {
            let mid = Vector::new(bounds.center_x(), bounds.center_y());
            let to = Transformation::translate(mid.x, mid.y) * Transformation::scale(zoom) * Transformation::translate(-mid.x, -mid.y);
            return renderer.with_layer(*viewport, |r| r.with_transformation(to, |r| self.draw_at(tree, r, theme, style, layout, cursor, &Rectangle::INFINITE, look)));
        }
        self.draw_at(tree, renderer, theme, style, layout, cursor, viewport, look);
        self.draw_veil(renderer, bounds, viewport);
    }
    fn overlay<'b>(&'b mut self, tree: &'b mut Tree, layout: Layout<'b>, renderer: &Renderer, viewport: &Rectangle, translation: Vector) -> Option<overlay::Element<'b, M, Theme, Renderer>> {
        self.content.as_widget_mut().overlay(&mut tree.children[0], layout.child(0), renderer, viewport, translation)
    }
}

impl<M> Live<'_, M> {
    fn draw_veil(&self, renderer: &mut Renderer, bounds: Rectangle, viewport: &Rectangle) {
        if self.veil.a > 0.0 {
            // Wide enough to hide a card's shadow too; the board under a panel has none.
            let (over, round) = if self.push != 0.0 { (bounds, 0.0) } else { (bounds.expand(9.0), 14.0) };
            renderer.with_layer(*viewport, |r| r.fill_quad(renderer::Quad { bounds: over, border: iced::border::rounded(round), ..Default::default() }, self.veil));
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_at(&self, tree: &Tree, renderer: &mut Renderer, theme: &Theme, style: &renderer::Style, layout: Layout<'_>, cursor: mouse::Cursor, viewport: &Rectangle, look: Look) {
        let bounds = layout.bounds();
        let Some(clip) = bounds.intersection(viewport) else { return };
        (self.paint)(&mut Paint { r: renderer, bounds, clip: *viewport }, look);
        if (self.hide_on_click && look.click.is_some()) || look.enter < 0.05 {
            return;
        }
        let style = self.ink.as_ref().map_or(*style, |ink| renderer::Style { text_color: ink(look) });
        let content = |r: &mut Renderer, viewport: &Rectangle| self.content.as_widget().draw(&tree.children[0], r, theme, &style, layout.child(0), cursor, viewport);
        if self.collapsed.is_some() && look.on < 1.0 {
            renderer.with_layer(clip, |r| content(r, &clip));
        } else {
            content(renderer, viewport);
        }
    }
}

impl<'a, M: Clone + 'a> From<Live<'a, M>> for Element<'a, M> {
    fn from(l: Live<'a, M>) -> Self {
        Element::new(l)
    }
}

/// Finds out whether a text box has the keyboard.
struct Focus(bool);

impl Operation for Focus {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
        operate(self);
    }
    fn focusable(&mut self, _: Option<&iced::widget::Id>, _: Rectangle, state: &mut dyn iced::advanced::widget::operation::Focusable) {
        self.0 |= state.is_focused();
    }
}

/// A built-in icon for `Paint::icon`.
pub fn glyph(name: &str) -> Option<IconHandle> {
    icons::builtin(name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced::widget::{column, space};
    use iced_test::simulator;
    use std::cell::Cell;

    fn frame(at: Instant) -> [Event; 1] {
        [Event::Window(window::Event::RedrawRequested(at))]
    }

    #[test]
    fn a_click_is_answered_at_once_and_shown_after() {
        anim::set_on(true);
        let seen = Cell::new(None);
        let ui = |fail: bool| {
            let body = live(space().width(40).height(40), |_, l| seen.set(l.click)).on_press(1u8).after_click(0.9, false);
            let mut ui = simulator::<u8, Theme, Renderer>(column![body]);
            ui.point_at(Point::new(10.0, 10.0));
            let _ = ui.simulate(iced_test::simulator::click());
            if fail {
                fx::failed();
            }
            let t = Instant::now() + Duration::from_millis(5);
            let _ = ui.simulate(frame(t));
            let _ = ui.simulate(frame(t + Duration::from_millis(200)));
            let _ = ui.snapshot(&Theme::Dark);
            let during = seen.take();
            let _ = ui.simulate(frame(t + Duration::from_millis(950)));
            let _ = ui.snapshot(&Theme::Dark);
            (ui.into_messages().count(), during.is_some(), seen.take())
        };
        assert_eq!(ui(false), (1, true, None));
        assert_eq!(ui(true), (1, false, None), "no tick when the action failed");
    }

    #[test]
    fn a_disabled_control_ignores_clicks() {
        let mut ui = simulator::<u8, Theme, Renderer>(column![live(space().width(40).height(40), |_, _| {})]);
        ui.point_at(Point::new(10.0, 10.0));
        let _ = ui.simulate(iced_test::simulator::click());
        assert_eq!(ui.into_messages().count(), 0);
    }
}
