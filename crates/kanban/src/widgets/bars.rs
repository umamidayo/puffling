//! A slider made of bars: a sound's shape to jump around in, or rising bars for the volume.
use crate::app::anim;
use crate::theme::{SOFT, alpha, mix, tok};
use iced::keyboard::{self, Key, key::Named};
use iced::widget::canvas::{self, Action, Frame, Geometry, Path};
use iced::{Animation, Element, Event, Length, Point, Rectangle, Renderer, Size, Theme, mouse, window};
use std::time::Instant;

pub struct Bars<M> {
    /// 0 to 1 each.
    pub heights: Vec<f32>,
    /// 0 to 1.
    pub value: f32,
    /// They stand on the ground instead of being centered.
    pub standing: bool,
    /// The slider moved; not given, it can't be.
    pub set: Option<Box<dyn Fn(f32) -> M>>,
    /// It was let go.
    pub done: M,
}

/// An arrow key moves it this much.
const STEP: f32 = 0.05;

pub fn bars<'a, M: Clone + 'a>(b: Bars<M>, height: f32) -> Element<'a, M> {
    canvas::Canvas::new(b).width(Length::Fill).height(height).into()
}

pub struct State {
    dragging: bool,
    /// Clicked last, so the arrow keys move it.
    keys: bool,
    /// An arrow key is down.
    stepping: bool,
    swell: Animation<bool>,
    now: Instant,
}

impl Default for State {
    fn default() -> Self {
        State { dragging: false, keys: false, stepping: false, swell: anim::motion(false, 120), now: Instant::now() }
    }
}

impl State {
    fn swell(&mut self, on: bool) {
        self.now = Instant::now();
        self.swell = anim::motion(!on, 120).go(on, self.now);
    }
}

impl<M: Clone> canvas::Program<M> for Bars<M> {
    type State = State;

    fn update(&self, s: &mut State, event: &Event, bounds: Rectangle, cursor: mouse::Cursor) -> Option<Action<M>> {
        let set = self.set.as_ref()?;
        let to = |x: f32| set(((x - bounds.x) / bounds.width.max(1.0)).clamp(0.0, 1.0));
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                s.keys = cursor.is_over(bounds);
                let p = cursor.position_over(bounds)?;
                s.dragging = true;
                s.swell(true);
                Some(Action::publish(to(p.x)).and_capture())
            }
            Event::Mouse(mouse::Event::CursorMoved { position }) if s.dragging => Some(Action::publish(to(position.x)).and_capture()),
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) if std::mem::take(&mut s.dragging) => {
                s.swell(false);
                Some(Action::publish(self.done.clone()).and_capture())
            }
            Event::Keyboard(keyboard::Event::KeyPressed { key: Key::Named(k), .. }) if s.keys => {
                let by = match k {
                    Named::ArrowRight | Named::ArrowUp => STEP,
                    Named::ArrowLeft | Named::ArrowDown => -STEP,
                    _ => return None,
                };
                s.stepping = true;
                Some(Action::publish(set((self.value + by).clamp(0.0, 1.0))).and_capture())
            }
            Event::Keyboard(keyboard::Event::KeyReleased { key: Key::Named(Named::ArrowRight | Named::ArrowUp | Named::ArrowLeft | Named::ArrowDown), .. }) if std::mem::take(&mut s.stepping) => {
                Some(Action::publish(self.done.clone()).and_capture())
            }
            Event::Window(window::Event::RedrawRequested(now)) => {
                s.now = *now;
                s.swell.is_animating(*now).then(Action::request_redraw)
            }
            _ => None,
        }
    }

    fn draw(&self, s: &State, renderer: &Renderer, _: &Theme, bounds: Rectangle, cursor: mouse::Cursor) -> Vec<Geometry> {
        let t = tok();
        let mut f = Frame::new(renderer, bounds.size());
        let n = self.heights.len() as f32;
        let gap = if self.standing { 4.0 } else { (bounds.width / n * 0.3).min(2.0) };
        let wide = ((bounds.width - gap * (n - 1.0)) / n).max(1.0);
        let lit = if self.set.is_some() && (s.dragging || cursor.is_over(bounds)) { 0.15 } else { 0.0 };
        let (off, on) = (mix(mix(t.panel, SOFT, 0.35), t.text, lit), mix(t.accent, t.text, lit));
        let swell = s.swell.interpolate(0.0, 1.0, s.now);
        for (i, h) in self.heights.iter().enumerate() {
            let i = i as f32;
            // The volume's bar is full at its end, a sound's as soon as it plays.
            let played = if self.standing { (i + 1.0) / n <= self.value + 0.001 } else { i / n < self.value };
            let away = (i - if self.standing { self.value * n - 1.0 } else { self.value * (n - 1.0) }).abs();
            let grow = 1.0 + 0.22 * swell * (1.0 - away / 3.0).max(0.0);
            let full = bounds.height / 1.22;
            let h = (h * full * grow).max(wide.min(4.0));
            let y = if self.standing { bounds.height - h } else { (bounds.height - h) / 2.0 };
            let x = i * (wide + gap);
            f.fill(&Path::rounded_rectangle(Point::new(x, y), Size::new(wide, h), (wide / 2.0).min(3.0).into()), if played { on } else { alpha(off, if self.set.is_some() { 1.0 } else { 0.6 }) });
        }
        vec![f.into_geometry()]
    }

    fn mouse_interaction(&self, s: &State, bounds: Rectangle, cursor: mouse::Cursor) -> mouse::Interaction {
        if self.set.is_some() && (s.dragging || cursor.is_over(bounds)) { mouse::Interaction::Pointer } else { mouse::Interaction::default() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced_test::Simulator;

    #[derive(Debug, Clone, PartialEq)]
    enum Msg {
        Set(f32),
        Done,
    }

    fn screen(value: f32) -> Simulator<'static, Msg> {
        let b = Bars { heights: vec![0.5; 20], value, standing: false, set: Some(Box::new(Msg::Set)), done: Msg::Done };
        Simulator::with_size(iced::Settings::default(), Size::new(200.0, 40.0), bars(b, 40.0))
    }

    #[test]
    fn it_follows_the_mouse_past_its_ends_and_says_when_it_is_let_go() {
        let mut ui = screen(0.0);
        ui.point_at(Point::new(50.0, 20.0));
        ui.simulate([Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))]);
        for x in [100.0, 900.0] {
            ui.simulate([Event::Mouse(mouse::Event::CursorMoved { position: Point::new(x, 20.0) })]);
        }
        ui.simulate([Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))]);
        assert_eq!(ui.into_messages().collect::<Vec<_>>(), [Msg::Set(0.25), Msg::Set(0.5), Msg::Set(1.0), Msg::Done]);
    }

    #[test]
    fn arrow_keys_work_once_it_was_clicked() {
        let mut ui = screen(0.5);
        ui.tap_key(Named::ArrowRight);
        assert_eq!(ui.into_messages().count(), 0);
        let mut ui = screen(0.5);
        ui.point_at(Point::new(100.0, 20.0));
        let _ = ui.simulate(iced_test::simulator::click());
        ui.tap_key(Named::ArrowLeft);
        let all: Vec<_> = ui.into_messages().collect();
        assert_eq!(all[2..], [Msg::Set(0.45), Msg::Done]);
    }
}
