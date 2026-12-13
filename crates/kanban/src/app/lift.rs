//! What is in the hand while dragging: where it is held, and for a card its picture, which can tilt
//! (iced can't turn a live card).
use super::{App, Message, anim};
use crate::widgets::carry::Grab;
use iced::advanced::image::{Allocation, Handle};
use iced::window::Screenshot;
use iced::{Point, Rectangle, Size, Task, Vector};
use std::time::Instant;

/// How much larger it is in the hand.
pub const GROWN: f32 = 1.03;
/// The most it tilts, degrees, and the speed for that, px a second.
const TILT: f32 = 5.0;
const FAST: f32 = 1300.0;
const CORNER: f32 = 14.0;

#[derive(Debug, Default)]
pub struct Lift {
    pub grab: Option<Grab>,
    pub picture: Option<Allocation>,
    /// Counts what was taken hold of; a picture of something earlier is of no use.
    nth: u64,
    /// Degrees, clockwise.
    pub tilt: f32,
    /// How far the pointer has gone since the last frame.
    gone: f32,
    last: Option<Instant>,
}

impl Lift {
    /// Where the pointer holds something `width` wide.
    pub fn hold(&self, width: f32) -> Vector {
        self.grab.map_or(Vector::new(width / 2.0, 18.0), |g| g.at)
    }

    pub fn moved(&mut self, by: f32) {
        self.gone += by;
    }

    /// One frame: leans into the movement, and straightens when it stops.
    pub fn step(&mut self, now: Instant) {
        let dt = self.last.replace(now).map_or(0.016, |l| now.saturating_duration_since(l).as_secs_f32()).clamp(0.001, 0.05);
        let to = (std::mem::take(&mut self.gone) / dt / FAST).clamp(-1.0, 1.0) * TILT;
        self.tilt += (to - self.tilt) * (1.0 - (-dt / 0.07).exp());
        if to == 0.0 && self.tilt.abs() < 0.1 {
            self.tilt = 0.0;
        }
    }

    pub fn is_moving(&self) -> bool {
        self.picture.is_some() && (self.gone != 0.0 || self.tilt != 0.0)
    }
}

/// The part of `shot` at `at` (in window coordinates), with round corners.
fn cut(shot: &Screenshot, at: Rectangle) -> Option<Handle> {
    let k = shot.scale_factor;
    let px = |v: f32| (v * k).round().max(0.0) as u32;
    let part = shot.crop(Rectangle { x: px(at.x), y: px(at.y), width: px(at.width), height: px(at.height) }).ok()?;
    let (w, h, r) = (part.size.width, part.size.height, CORNER * k);
    let mut rgba = part.rgba.to_vec();
    for (i, p) in rgba.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let (x, y) = ((i as u32 % w) as f32 + 0.5, (i as u32 / w) as f32 + 0.5);
        // How far into a corner's square it is.
        let (dx, dy) = ((r - x.min(w as f32 - x)).max(0.0), (r - y.min(h as f32 - y)).max(0.0));
        p[3] = ((r - dx.hypot(dy) + 0.5).clamp(0.0, 1.0) * 255.0) as u8;
    }
    Some(Handle::from_rgba(w, h, rgba))
}

impl App {
    /// Something that can be dragged was pressed. A card's picture is taken now, while it still lies in its
    /// place: a drag may follow.
    pub(super) fn grabbed(&mut self, g: Grab, card: bool) -> Task<Message> {
        self.lift = Lift { grab: Some(g), nth: self.lift.nth + 1, ..Lift::default() };
        if !card || !g.whole || !anim::on() {
            return Task::none();
        }
        let nth = self.lift.nth;
        iced::window::oldest().and_then(iced::window::screenshot).then(move |shot| match cut(&shot, g.from) {
            Some(h) => iced::widget::image::allocate(h).map(move |a| Message::Pictured(nth, a.ok())),
            None => Task::none(),
        })
    }

    pub(super) fn pictured(&mut self, nth: u64, picture: Option<Allocation>) {
        if nth == self.lift.nth {
            self.lift.picture = picture;
        }
    }

    /// The picture in the hand, when it tilts: where it goes and how far it is turned.
    pub(super) fn tilted(&self) -> Option<(Handle, Rectangle, f32)> {
        let (picture, grab) = self.lift.picture.as_ref().zip(self.lift.grab)?;
        (self.lift.tilt.abs() > 0.15).then(|| {
            let size = Size::new(grab.from.width, grab.from.height);
            let spot = Rectangle::new(Point::new(self.cursor.x - grab.at.x, self.cursor.y - grab.at.y), size);
            let more = Size::new(size.width * GROWN, size.height * GROWN);
            (picture.handle().clone(), Rectangle::new(spot.center() - Vector::new(more.width, more.height) * 0.5, more), self.lift.tilt)
        })
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::time::Duration;

    /// What the window's own screenshot would give, for pictures of a card in the hand.
    pub fn photo(ui: &mut iced_test::Simulator<'_, Message>, at: Rectangle) -> Allocation {
        let d = tempfile::tempdir().unwrap();
        assert!(ui.snapshot(&crate::theme::app_theme()).unwrap().matches_image(d.path().join("a.png")).unwrap());
        let file = std::fs::read_dir(d.path()).unwrap().next().unwrap().unwrap().path();
        let img = image::open(file).unwrap().into_rgba8();
        let size = Size::new(img.width(), img.height());
        let handle = cut(&Screenshot::new(img.into_raw(), size, 2.0), at).unwrap();
        // SAFETY: the test draws with a renderer of its own, which loads the picture when it needs it.
        unsafe { iced::advanced::image::allocate(&handle, size) }
    }

    #[test]
    fn it_leans_into_the_movement_and_straightens() {
        let (mut l, mut t) = (Lift::default(), Instant::now());
        let mut go = |l: &mut Lift, by: f32, frames: u32| {
            for _ in 0..frames {
                t += Duration::from_millis(16);
                l.moved(by);
                l.step(t);
            }
            l.tilt
        };
        let fast = go(&mut l, 200.0, 60);
        assert!(fast > 4.9 && fast <= TILT, "{fast}");
        assert!(go(&mut l, -5.0, 60) < -0.5);
        assert_eq!(go(&mut l, 0.0, 60), 0.0);
    }

    #[test]
    fn the_picture_is_the_card_with_round_corners() {
        // Twice as many pixels as the window is large, everything green but the card.
        let (w, h) = (200u32, 120u32);
        let card = |x: u32, y: u32| (20..180).contains(&x) && (20..100).contains(&y);
        let rgba: Vec<u8> = (0..h).flat_map(|y| (0..w).flat_map(move |x| if card(x, y) { [255, 0, 0, 255] } else { [0, 255, 0, 255] })).collect();
        let shot = Screenshot::new(rgba, Size::new(w, h), 2.0);
        let Some(Handle::Rgba { width, height, pixels, .. }) = cut(&shot, Rectangle::new(Point::new(10.0, 10.0), Size::new(80.0, 40.0))) else { panic!() };
        assert_eq!((width, height), (160, 80));
        assert!(pixels.chunks(4).all(|p| p[..3] == [255, 0, 0]));
        let alpha = |x: u32, y: u32| pixels[((y * width + x) * 4 + 3) as usize];
        assert_eq!((alpha(0, 0), alpha(159, 79), alpha(80, 0), alpha(0, 40), alpha(80, 40)), (0, 0, 255, 255, 255));
        assert!(cut(&shot, Rectangle::new(Point::new(60.0, 10.0), Size::new(80.0, 40.0))).is_none(), "partly outside");
    }
}
