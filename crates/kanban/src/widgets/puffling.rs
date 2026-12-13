//! The app's icon: a card with a shy Puffling behind it, who leans out when pointed at.
use super::live::{Paint, live};
use super::fx::Burst;
use crate::theme::resolve;
use iced::advanced::svg::{self, Handle};
use iced::widget::Space;
use iced::{Color, Element};
use std::f32::consts::PI;

/// How long its feathers wiggle, seconds.
const WIGGLE: f32 = 0.75;
const BEFORE_WIGGLE: f32 = 0.1;

/// The turn of its right feather in degrees, `s` seconds after it began to lean out: to and fro twice, less each time.
fn wiggle(s: f32) -> f32 {
    let t = ((s - BEFORE_WIGGLE) / WIGGLE).clamp(0.0, 1.0);
    30.0 * (1.0 - t) * (t * 4.0 * PI).sin()
}

/// `out`: how far it leans out, 0 to 1 and a bit. `feather`: the turn of its right feather; the left one mirrors it.
/// Drawn afresh for every step: a finished picture gets ragged edges when it is turned.
fn draw(p: &mut Paint<'_>, out: f32, feather: f32) {
    let drawing = format!(
        include_str!("../../assets/puffling.svg"),
        behind = -14.0 * (1.0 - out),
        lean = 9.0 * out,
        left = -feather,
        right = feather,
        // At rest the card is in the middle.
        aside = 2.0 - 9.0 * out,
        tilt = -3.0 * out,
        paw_x = 45.0 + 2.0 * out,
        paw = 5.3 * out,
    );
    p.svg(svg::Svg::new(Handle::from_memory(drawing.into_bytes())), p.bounds);
}

/// `size` px across. `tile`: on the icon's dark square. It stays out while `out`, and throws sparks when `cheer` changes.
pub fn puffling<'a, M: Clone + 'a>(size: f32, tile: bool, out: bool, cheer: bool) -> Element<'a, M> {
    live(Space::new().width(size).height(size), move |p, l| {
        if tile {
            p.fill(p.bounds, size / 4.0, Color::from_rgb8(0x1f, 0x25, 0x38));
        }
        let since = l.lit.unwrap_or(f32::INFINITY);
        // A little too far, and back.
        let over = 0.07 * (((since - 0.14) / 0.26).clamp(0.0, 1.0) * PI).sin();
        let at = l.hover.max(l.on);
        draw(p, at * (1.0 + over), wiggle(since) * at);
    })
    .hoverable()
    .ms(260, 260)
    .linger(BEFORE_WIGGLE + WIGGLE)
    .on(out)
    .pulse(cheer, 0.0)
    .sparks(move |b| vec![Burst { from: b, colors: ["violet", "green", "yellow", "pink"].map(resolve).to_vec(), count: 46, size: (5.0, 10.0), life: (0.6, 1.0), reach: 110.0 }])
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced::Size;

    #[test]
    fn feathers_wiggle_and_come_to_rest() {
        assert_eq!(wiggle(0.0), 0.0);
        assert!(wiggle(0.2) > 20.0 && wiggle(0.38) < -15.0, "to one side, then the other");
        assert!(wiggle(WIGGLE + BEFORE_WIGGLE).abs() < 1e-3 && wiggle(f32::INFINITY).abs() < 1e-3);
    }

    /// Leaning out step by step, large on the tile and small as in the title bar.
    #[test]
    #[ignore = "writes pictures for a person to look at"]
    fn pictures() {
        let dir = std::path::PathBuf::from(std::env::var_os("FIT_DIR").expect("set FIT_DIR"));
        let steps = [(0.0, 0.0), (0.4, 12.0), (1.07, 26.0), (1.0, -19.0), (1.0, 0.0)];
        let strip = |size: f32| {
            iced::widget::Row::with_children(steps.map(|(out, feather)| -> Element<'_, ()> {
                live(Space::new().width(size).height(size), move |p, _| {
                    p.fill(p.bounds, size / 4.0, Color::from_rgb8(0x1f, 0x25, 0x38));
                    draw(p, out, feather);
                })
                .into()
            }))
            .spacing(10)
        };
        let all = iced::widget::column![strip(180.0), strip(32.0)].spacing(20).padding(10);
        let pic = iced_test::Simulator::with_size(iced::Settings::default(), Size::new(970.0, 260.0), all).snapshot(&crate::theme::app_theme()).unwrap();
        assert!(pic.matches_image(dir.join("puffling.png")).unwrap());
    }
}
