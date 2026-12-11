//! Midnight theme tokens, user color resolution and shared widget styles.
use iced::widget::{button, container, text_input};
use iced::{Background, Border, Color, Font, Radians, Shadow, Theme, Vector, font, gradient};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tokens {
    pub bg: Color,
    pub side: Color,
    pub panel: Color,
    pub card: Color,
    pub line: Color,
    pub accent: Color,
    pub text: Color,
    pub muted: Color,
}

const fn rgb(hex: u32) -> Color {
    Color::from_rgb8((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

pub const MIDNIGHT: Tokens = Tokens {
    bg: rgb(0x0f1117),
    side: rgb(0x0b0d12),
    panel: rgb(0x151925),
    card: rgb(0x1e2333),
    line: rgb(0x262c40),
    accent: rgb(0x7c6cf6),
    text: rgb(0xe6e8ee),
    muted: rgb(0x6b7186),
};

/// The quick palette (spec §5.1), by name.
pub const PALETTE: [(&str, Color); 9] = [
    ("violet", rgb(0xa78bfa)),
    ("blue", rgb(0x60a5fa)),
    ("cyan", rgb(0x22d3ee)),
    ("green", rgb(0x34d399)),
    ("yellow", rgb(0xfacc15)),
    ("orange", rgb(0xfb923c)),
    ("red", rgb(0xf87171)),
    ("pink", rgb(0xf472b6)),
    ("slate", rgb(0x94a3b8)),
];

/// Card widths for S, M, L, XL (spec §7.2).
pub const CARD_WIDTH: [f32; 4] = [220.0, 276.0, 360.0, 460.0];

/// A stored color (palette name or `#rrggbb`) as an iced color. Unknown values are muted.
pub fn resolve(color: &str) -> Color {
    if let Some((_, c)) = PALETTE.iter().find(|(n, _)| *n == color) {
        return *c;
    }
    color
        .strip_prefix('#')
        .filter(|h| h.len() == 6)
        .and_then(|h| u32::from_str_radix(h, 16).ok())
        .map_or(MIDNIGHT.muted, rgb)
}

pub fn mix(a: Color, b: Color, t: f32) -> Color {
    Color {
        r: a.r + (b.r - a.r) * t,
        g: a.g + (b.g - a.g) * t,
        b: a.b + (b.b - a.b) * t,
        a: a.a + (b.a - a.a) * t,
    }
}

pub fn alpha(c: Color, a: f32) -> Color {
    Color { a, ..c }
}

pub fn app_theme() -> Theme {
    let t = MIDNIGHT;
    Theme::custom(
        "Midnight",
        iced::theme::Palette {
            background: t.bg,
            text: t.text,
            primary: t.accent,
            success: resolve("green"),
            warning: resolve("yellow"),
            danger: resolve("red"),
        },
    )
}

fn border(color: Color, width: f32, radius: f32) -> Border {
    Border { color, width, radius: radius.into() }
}

pub fn sidebar(_: &Theme) -> container::Style {
    container::Style { background: Some(MIDNIGHT.side.into()), text_color: Some(MIDNIGHT.text), ..Default::default() }
}

pub fn main_area(_: &Theme) -> container::Style {
    container::Style { background: Some(MIDNIGHT.bg.into()), text_color: Some(MIDNIGHT.text), ..Default::default() }
}

/// A column or modal surface.
pub fn panel(_: &Theme) -> container::Style {
    container::Style {
        background: Some(MIDNIGHT.panel.into()),
        border: border(MIDNIGHT.line, 1.0, 12.0),
        text_color: Some(MIDNIGHT.text),
        ..Default::default()
    }
}

pub const SEMIBOLD: Font = Font { weight: font::Weight::Semibold, ..Font::with_name("Segoe UI") };
/// Monospace by name: the generic monospace font can draw `\\` as ₩ or ¥ on some systems.
pub const MONO: Font = Font::with_name("Consolas");
pub const MEDIUM: Font = Font { weight: font::Weight::Medium, ..Font::with_name("Segoe UI") };
/// Secondary text, a step brighter than `muted`.
pub const SOFT: Color = rgb(0x8b91a7);

/// A card face: optional tint, a priority stripe on the left edge, selected/hovered outline,
/// and `lift` from 0 (resting) to 1 (picked up: deep shadow, accent outline).
pub fn card_style(tint: Option<Color>, stripe: Option<(Color, f32)>, selected: bool, hovered: bool, lift: f32) -> container::Style {
    let t = MIDNIGHT;
    let bg = tint.map_or(t.card, |c| mix(t.card, c, 0.10));
    let bg = if selected { mix(bg, t.accent, 0.10) } else { bg };
    let rest = match (selected, hovered) {
        (true, _) => mix(t.line, t.accent, 0.7),
        (false, true) => mix(t.line, t.text, 0.18),
        _ => t.line,
    };
    let (border_color, width) = (mix(rest, t.accent, lift), 1.0 + 0.5 * lift);
    container::Style {
        // The stripe is a hard-stopped gradient: iced borders are the same on every side.
        background: Some(match stripe {
            Some((c, width)) => {
                let f = (3.0 / width.max(3.0)).min(1.0);
                Background::Gradient(
                    gradient::Linear::new(Radians(std::f32::consts::FRAC_PI_2))
                        .add_stop(0.0, c)
                        .add_stop(f, c)
                        .add_stop(f, bg)
                        .add_stop(1.0, bg)
                        .into(),
                )
            }
            None => bg.into(),
        }),
        border: border(border_color, width, 9.0),
        shadow: Shadow { color: alpha(Color::BLACK, 0.55 * lift), offset: Vector::new(0.0, 14.0 * lift), blur_radius: 30.0 * lift },
        text_color: Some(t.text),
        snap: true,
    }
}

/// Claude's violet glow over a card's style; `amount` fades from 1 to 0.
pub fn with_glow(mut s: container::Style, amount: f32) -> container::Style {
    if amount > 0.0 {
        let violet = rgb(0xa78bfa);
        s.border.color = mix(s.border.color, violet, amount);
        s.shadow = Shadow { color: alpha(violet, 0.6 * amount), offset: Vector::ZERO, blur_radius: 18.0 * amount };
    }
    s
}

/// A round status dot.
pub fn dot(color: Color) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style { background: Some(color.into()), border: border(Color::TRANSPARENT, 0.0, 999.0), ..Default::default() }
}

/// A box for a command or JSON to copy.
pub fn code_box(_: &Theme) -> container::Style {
    let t = MIDNIGHT;
    container::Style { background: Some(t.bg.into()), border: border(t.line, 1.0, 6.0), text_color: Some(t.text), ..Default::default() }
}

/// A small rounded chip in a color.
pub fn pill(color: Color) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        background: Some(alpha(color, 0.16).into()),
        border: border(Color::TRANSPARENT, 0.0, 999.0),
        text_color: Some(color),
        ..Default::default()
    }
}

/// A column: a faint wash of its color over the panel. `dim` while it is being dragged.
pub fn column_style(color: Color, dim: bool) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        background: Some(alpha(mix(MIDNIGHT.panel, color, 0.06), if dim { 0.4 } else { 1.0 }).into()),
        border: Border {
            color: if dim { alpha(MIDNIGHT.accent, 0.5) } else { MIDNIGHT.line },
            width: if dim { 1.5 } else { 1.0 },
            radius: iced::border::Radius::new(12.0).bottom(6.0),
        },
        text_color: Some(MIDNIGHT.text),
        ..Default::default()
    }
}

/// Where a dragged item will land.
pub fn slot(_: &Theme) -> container::Style {
    container::Style {
        background: Some(alpha(MIDNIGHT.accent, 0.07).into()),
        border: border(alpha(MIDNIGHT.accent, 0.6), 1.5, 9.0),
        ..Default::default()
    }
}

/// Where a dragged card came from.
pub fn placeholder(_: &Theme) -> container::Style {
    container::Style { border: border(alpha(MIDNIGHT.accent, 0.25), 1.0, 9.0), ..Default::default() }
}

/// The floating copy of a dragged column header or board row.
pub fn lifted(_: &Theme) -> container::Style {
    container::Style {
        background: Some(MIDNIGHT.card.into()),
        border: border(MIDNIGHT.accent, 1.5, 10.0),
        shadow: Shadow { color: alpha(Color::BLACK, 0.55), offset: Vector::new(0.0, 14.0), blur_radius: 30.0 },
        text_color: Some(MIDNIGHT.text),
        snap: true,
    }
}

/// A solid filled shape (dots, bars, the column accent).
pub fn fill(color: Color, radius: f32) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style { background: Some(color.into()), border: border(Color::TRANSPARENT, 0.0, radius), ..Default::default() }
}

/// The column count pill, colored by WIP state.
pub fn count_pill(bg: Color, fg: Color) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style { background: Some(bg.into()), border: border(Color::TRANSPARENT, 0.0, 999.0), text_color: Some(fg), ..Default::default() }
}

pub fn toast(error: bool) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        background: Some(mix(MIDNIGHT.panel, MIDNIGHT.card, 0.5).into()),
        border: border(if error { resolve("red") } else { MIDNIGHT.line }, 1.0, 10.0),
        shadow: Shadow { color: alpha(Color::BLACK, 0.45), offset: Vector::new(0.0, 8.0), blur_radius: 24.0 },
        text_color: Some(MIDNIGHT.text),
        snap: true,
    }
}

/// A sidebar row: highlighted when it is the open board, faintly when hovered.
pub fn side_row(selected: bool, hovered: bool) -> impl Fn(&Theme) -> container::Style {
    move |_| {
        let t = MIDNIGHT;
        let bg = match (selected, hovered) {
            (true, _) => Some(mix(t.side, t.accent, 0.18).into()),
            (false, true) => Some(mix(t.side, t.text, 0.05).into()),
            _ => None,
        };
        container::Style { background: bg, text_color: Some(if selected { t.text } else { SOFT }), border: border(Color::TRANSPARENT, 0.0, 8.0), ..Default::default() }
    }
}

/// A choice chip: filled in its color when chosen.
pub fn chip(color: Color, on: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let hover = matches!(status, button::Status::Hovered | button::Status::Pressed);
        let bg = if on { alpha(color, 0.22) } else if hover { mix(MIDNIGHT.panel, MIDNIGHT.text, 0.06) } else { MIDNIGHT.bg };
        button::Style {
            background: Some(bg.into()),
            text_color: if on { color } else { SOFT },
            border: border(if on { alpha(color, 0.7) } else { MIDNIGHT.line }, 1.0, 999.0),
            ..Default::default()
        }
    }
}

/// A round color swatch button, ringed when chosen.
pub fn swatch(color: Color, on: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| button::Style {
        background: Some(color.into()),
        border: border(
            if on { MIDNIGHT.text } else if status == button::Status::Hovered { alpha(MIDNIGHT.text, 0.5) } else { Color::TRANSPARENT },
            2.0,
            999.0,
        ),
        ..Default::default()
    }
}

/// A title bar button; the close button turns red on hover.
pub fn window_button(close: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let bg = match (status, close) {
            (button::Status::Hovered | button::Status::Pressed, true) => Some(Color::from_rgb8(0xc4, 0x2b, 0x1c).into()),
            (button::Status::Hovered | button::Status::Pressed, false) => Some(mix(MIDNIGHT.side, MIDNIGHT.text, 0.08).into()),
            _ => None,
        };
        button::Style { background: bg, text_color: MIDNIGHT.text, ..Default::default() }
    }
}

/// The dimmed backdrop behind a dialog.
pub fn scrim(_: &Theme) -> container::Style {
    container::Style { background: Some(alpha(Color::BLACK, 0.55).into()), ..Default::default() }
}

/// A dialog surface.
pub fn dialog(_: &Theme) -> container::Style {
    container::Style {
        background: Some(MIDNIGHT.panel.into()),
        border: border(MIDNIGHT.line, 1.0, 14.0),
        shadow: Shadow { color: alpha(Color::BLACK, 0.6), offset: Vector::new(0.0, 20.0), blur_radius: 50.0 },
        text_color: Some(MIDNIGHT.text),
        snap: true,
    }
}

/// A text-only button in the accent color (toast "Undo").
pub fn button_link(_: &Theme, status: button::Status) -> button::Style {
    let c = mix(MIDNIGHT.accent, Color::WHITE, if status == button::Status::Hovered { 0.45 } else { 0.3 });
    button::Style { background: None, text_color: c, ..Default::default() }
}

pub fn button_primary(_: &Theme, status: button::Status) -> button::Style {
    let t = MIDNIGHT;
    let bg = match status {
        button::Status::Hovered => mix(t.accent, Color::WHITE, 0.1),
        button::Status::Pressed => mix(t.accent, Color::BLACK, 0.1),
        button::Status::Disabled => alpha(t.accent, 0.4),
        button::Status::Active => t.accent,
    };
    button::Style { background: Some(bg.into()), text_color: Color::WHITE, border: border(Color::TRANSPARENT, 0.0, 8.0), ..Default::default() }
}

pub fn button_ghost(_: &Theme, status: button::Status) -> button::Style {
    let t = MIDNIGHT;
    let bg = match status {
        button::Status::Hovered | button::Status::Pressed => Some(mix(t.panel, t.text, 0.06).into()),
        _ => None,
    };
    let text_color = if status == button::Status::Disabled { alpha(t.muted, 0.6) } else { t.text };
    button::Style { background: bg, text_color, border: border(Color::TRANSPARENT, 0.0, 8.0), ..Default::default() }
}

pub fn text_input_style(_: &Theme, status: text_input::Status) -> text_input::Style {
    let t = MIDNIGHT;
    let line = if matches!(status, text_input::Status::Focused { .. }) { t.accent } else { t.line };
    text_input::Style {
        background: t.bg.into(),
        border: border(line, 1.0, 7.0),
        icon: t.muted,
        placeholder: t.muted,
        value: t.text,
        selection: alpha(t.accent, 0.4),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_palette_and_hex() {
        assert_eq!(resolve("violet"), iced::Color::from_rgb8(0xa7, 0x8b, 0xfa));
        assert_eq!(resolve("#102030"), iced::Color::from_rgb8(0x10, 0x20, 0x30));
        assert_eq!(resolve("nope"), MIDNIGHT.muted);
    }

    #[test]
    fn mix_halfway() {
        let m = mix(iced::Color::BLACK, iced::Color::WHITE, 0.5);
        assert!((m.r - 0.5).abs() < 1e-6 && (m.g - 0.5).abs() < 1e-6);
    }
}
