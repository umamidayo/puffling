//! Theme tokens (switchable at run time), text size, user color resolution and shared widget styles.
use iced::widget::{button, container, text_input};
use crate::prefs::ThemeName;
use iced::{Border, Color, Font, Shadow, Theme, Vector, font};
use std::sync::RwLock;
use std::sync::atomic::{AtomicU8, Ordering};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tokens {
    pub bg: Color,
    pub side: Color,
    /// A column's surface.
    pub panel: Color,
    pub card: Color,
    /// Thin separators; surfaces have no outlines.
    pub line: Color,
    /// Dialogs and floating panels.
    pub dialog: Color,
    /// Floating strips and buttons.
    pub strip: Color,
    /// A quiet round badge.
    pub badge: Color,
    /// A round toolbar button.
    pub tool: Color,
    /// The inside of a text box.
    pub well: Color,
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
    panel: rgb(0x171c2a),
    card: rgb(0x1c2234),
    line: rgb(0x262c40),
    dialog: rgb(0x1f2538),
    strip: rgb(0x252c41),
    badge: rgb(0x3a4463),
    tool: rgb(0x222940),
    well: rgb(0x12151f),
    accent: rgb(0x7c6cf6),
    text: rgb(0xe6e8ee),
    muted: rgb(0x6b7186),
};

/// The shipped themes (spec §5.1). Text colors are the same in all of them.
pub const THEMES: [(ThemeName, Tokens); 4] = [
    (ThemeName::Midnight, MIDNIGHT),
    (ThemeName::Nord, themed(0x2e3440, 0x272c36, 0x353c4a, 0x3c4453, 0x4c566a, 0x5e81ac)),
    (ThemeName::Forest, themed(0x0e1411, 0x0a0f0c, 0x142019, 0x1c2b22, 0x2a3d31, 0x10b981)),
    (ThemeName::Ember, themed(0x14100e, 0x0e0b09, 0x1d1714, 0x2a211c, 0x3b2f28, 0xea580c)),
];

/// The other themes' surfaces are steps between their own colors, in Midnight's order.
const fn themed(bg: u32, side: u32, panel: u32, card: u32, line: u32, accent: u32) -> Tokens {
    let (bg, side, panel, card, line) = (rgb(bg), rgb(side), rgb(panel), rgb(card), rgb(line));
    Tokens {
        bg,
        side,
        panel,
        card,
        line,
        dialog: mix(card, line, 0.3),
        strip: mix(card, line, 0.7),
        badge: mix(line, MIDNIGHT.text, 0.14),
        tool: mix(card, line, 0.5),
        well: mix(side, bg, 0.5),
        accent: rgb(accent),
        ..MIDNIGHT
    }
}

// Style functions run at draw time with no app at hand, so the active theme is process-wide.
static ACTIVE: RwLock<Tokens> = RwLock::new(MIDNIGHT);
static TEXT_SIZE: AtomicU8 = AtomicU8::new(13);

/// Tests that switch the theme hold this, since tests share the process.
#[cfg(test)]
pub static TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Makes `theme` (with `accent` in place of its own, if given) and `text_size` the active look.
pub fn apply(theme: ThemeName, accent: Option<Color>, text_size: u8) {
    let base = THEMES.iter().find(|(n, _)| *n == theme).map_or(MIDNIGHT, |(_, t)| *t);
    *ACTIVE.write().unwrap_or_else(|e| e.into_inner()) = Tokens { accent: accent.unwrap_or(base.accent), ..base };
    TEXT_SIZE.store(text_size.clamp(10, 20), Ordering::Relaxed);
}

/// The active theme's tokens.
pub fn tok() -> Tokens {
    *ACTIVE.read().unwrap_or_else(|e| e.into_inner())
}

/// A text size designed at the normal 13 px, at the chosen text size.
pub fn ts(base: f32) -> f32 {
    base * f32::from(TEXT_SIZE.load(Ordering::Relaxed)) / 13.0
}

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
        .map_or(tok().muted, rgb)
}

pub const fn mix(a: Color, b: Color, t: f32) -> Color {
    Color {
        r: a.r + (b.r - a.r) * t,
        g: a.g + (b.g - a.g) * t,
        b: a.b + (b.b - a.b) * t,
        a: a.a + (b.a - a.a) * t,
    }
}

pub const fn alpha(c: Color, a: f32) -> Color {
    Color { a, ..c }
}

/// The accent as a quiet fill: the current tab, the open board.
pub fn accent_soft() -> Color {
    mix(tok().bg, tok().accent, 0.25)
}

/// A ticked row's fill.
pub fn ticked() -> Color {
    mix(tok().bg, tok().accent, 0.32)
}

/// The accent, light enough to read as text.
pub fn accent_light() -> Color {
    mix(tok().accent, Color::WHITE, 0.35)
}

/// An icon or text drawn on a fill of `c`.
pub fn on(c: Color) -> Color {
    if 0.299 * c.r + 0.587 * c.g + 0.114 * c.b > 0.62 { rgb(0x151823) } else { Color::WHITE }
}

const NO_BORDER: Border = Border { color: Color::TRANSPARENT, width: 0.0, radius: iced::border::Radius { top_left: 0.0, top_right: 0.0, bottom_right: 0.0, bottom_left: 0.0 } };

fn round(radius: f32) -> Border {
    Border { radius: radius.into(), ..NO_BORDER }
}

fn shadow(a: f32, y: f32, blur: f32) -> Shadow {
    Shadow { color: alpha(Color::BLACK, a), offset: Vector::new(0.0, y), blur_radius: blur }
}

pub fn app_theme() -> Theme {
    let t = tok();
    Theme::custom(
        "Kanban",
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
    container::Style { background: Some(tok().side.into()), text_color: Some(tok().text), ..Default::default() }
}

pub fn main_area(_: &Theme) -> container::Style {
    container::Style { background: Some(tok().bg.into()), text_color: Some(tok().text), ..Default::default() }
}

pub const SEMIBOLD: Font = Font { weight: font::Weight::Semibold, ..Font::with_name("Segoe UI") };
/// Monospace by name: the generic monospace font can draw `\\` as ₩ or ¥ on some systems.
pub const MONO: Font = Font::with_name("Consolas");
pub const MEDIUM: Font = Font { weight: font::Weight::Medium, ..Font::with_name("Segoe UI") };
/// Secondary text, a step brighter than `muted`.
pub const SOFT: Color = rgb(0x989eb3);

/// A card face: a wash of its color over the base. `hover` and `lift` (0 to 1) deepen the wash and the shadow.
pub fn card_style(wash: Option<Color>, selected: bool, hover: f32, lift: f32) -> container::Style {
    let t = tok();
    let bg = wash.map_or(mix(t.card, t.text, 0.03 * hover), |c| mix(t.card, c, 0.17 + 0.08 * hover));
    let up = hover.max(lift);
    container::Style {
        background: Some(bg.into()),
        border: if selected { border(t.accent, 1.5, 14.0) } else { round(14.0) },
        shadow: shadow(0.28 + 0.14 * up + 0.16 * lift, 3.0 + 4.0 * up + 9.0 * lift, 8.0 + 8.0 * up + 16.0 * lift),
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
    move |_| container::Style { background: Some(color.into()), border: round(999.0), ..Default::default() }
}

/// A box for a command or JSON to copy.
pub fn code_box(_: &Theme) -> container::Style {
    let t = tok();
    container::Style { background: Some(t.bg.into()), border: round(12.0), text_color: Some(t.text), ..Default::default() }
}

/// A column's surface, washed with `glow` (0 to 1) of its color. `dim` while it is being dragged.
pub fn column_style(color: Color, glow: f32, dim: bool) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        background: Some(alpha(mix(tok().panel, color, 0.24 * glow), if dim { 0.4 } else { 1.0 }).into()),
        border: round(20.0),
        text_color: Some(tok().text),
        ..Default::default()
    }
}

/// Where a dragged item will land.
pub fn slot(_: &Theme) -> container::Style {
    container::Style {
        background: Some(alpha(tok().accent, 0.16).into()),
        border: round(14.0),
        ..Default::default()
    }
}

/// Where a dragged card came from.
pub fn placeholder(_: &Theme) -> container::Style {
    container::Style { background: Some(alpha(tok().accent, 0.07).into()), border: round(14.0), ..Default::default() }
}

/// The floating copy of a dragged column header or board row.
pub fn lifted(_: &Theme) -> container::Style {
    container::Style {
        background: Some(tok().card.into()),
        border: round(16.0),
        shadow: shadow(0.55, 14.0, 30.0),
        text_color: Some(tok().text),
        snap: true,
    }
}

/// A solid filled shape (dots, bars, the column accent).
pub fn fill(color: Color, radius: f32) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style { background: Some(color.into()), border: round(radius), ..Default::default() }
}

/// The column count pill, colored by WIP state.
pub fn count_pill(bg: Color, fg: Color) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style { background: Some(bg.into()), border: round(999.0), text_color: Some(fg), ..Default::default() }
}

pub fn toast(error: bool) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        background: Some(if error { mix(tok().dialog, resolve("red"), 0.25) } else { tok().strip }.into()),
        border: round(14.0),
        shadow: shadow(0.45, 8.0, 24.0),
        text_color: Some(tok().text),
        snap: true,
    }
}

/// A sidebar row: highlighted when it is the open board, faintly when hovered.
pub fn side_row(selected: bool, hovered: bool) -> impl Fn(&Theme) -> container::Style {
    move |_| {
        let t = tok();
        let bg = match (selected, hovered) {
            (true, _) => Some(accent_soft().into()),
            (false, true) => Some(mix(t.side, t.text, 0.05).into()),
            _ => None,
        };
        container::Style { background: bg, text_color: Some(if selected { t.text } else { SOFT }), border: round(14.0), ..Default::default() }
    }
}

/// One of a choose-one set: a soft tile, filled with its color when chosen.
pub fn choice(color: Color, on: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let t = tok();
        let hover = matches!(status, button::Status::Hovered | button::Status::Pressed);
        let bg = if on { mix(t.bg, color, 0.42) } else if hover { mix(t.strip, t.text, 0.07) } else { t.strip };
        button::Style { background: Some(bg.into()), text_color: if on { Color::WHITE } else if hover { t.text } else { SOFT }, border: round(12.0), ..Default::default() }
    }
}

/// A round color swatch button, ringed when chosen.
pub fn swatch(color: Color, on: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| button::Style {
        background: Some(color.into()),
        border: border(
            if on { tok().text } else if status == button::Status::Hovered { alpha(tok().text, 0.5) } else { Color::TRANSPARENT },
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
            (button::Status::Hovered | button::Status::Pressed, false) => Some(mix(tok().side, tok().text, 0.08).into()),
            _ => None,
        };
        button::Style { background: bg, text_color: tok().text, ..Default::default() }
    }
}

/// The dimmed backdrop behind a dialog.
pub fn scrim(_: &Theme) -> container::Style {
    container::Style { background: Some(alpha(Color::BLACK, 0.6).into()), ..Default::default() }
}

/// A dialog surface.
pub fn dialog(_: &Theme) -> container::Style {
    container::Style {
        background: Some(tok().dialog.into()),
        border: round(24.0),
        shadow: shadow(0.6, 20.0, 50.0),
        text_color: Some(tok().text),
        snap: true,
    }
}

/// A text-only button in the accent color (toast "Undo").
pub fn button_link(_: &Theme, status: button::Status) -> button::Style {
    let c = mix(tok().accent, Color::WHITE, if status == button::Status::Hovered { 0.45 } else { 0.3 });
    button::Style { background: None, text_color: c, ..Default::default() }
}

pub fn button_ghost(_: &Theme, status: button::Status) -> button::Style {
    let t = tok();
    let bg = match status {
        button::Status::Hovered | button::Status::Pressed => Some(mix(t.panel, t.text, 0.09).into()),
        _ => None,
    };
    let text_color = if status == button::Status::Disabled { alpha(t.muted, 0.6) } else { t.text };
    button::Style { background: bg, text_color, border: round(12.0), ..Default::default() }
}
/// The text itself; `controls::well` draws the box.
pub fn text_input_style(_: &Theme, _: text_input::Status) -> text_input::Style {
    let t = tok();
    text_input::Style { background: Color::TRANSPARENT.into(), border: NO_BORDER, icon: t.muted, placeholder: t.muted, value: t.text, selection: alpha(t.accent, 0.4) }
}

#[cfg(test)]
mod tests {
    /// One test: the active theme is process-wide.
    #[test]
    fn apply_switches_tokens_and_text_scale() {
        use crate::prefs::ThemeName;
        let _g = super::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let red = super::rgb(0xff0000);
        super::apply(ThemeName::Nord, None, 13);
        assert_eq!(super::tok().bg, super::rgb(0x2e3440));
        assert_eq!(super::tok().accent, super::rgb(0x5e81ac));
        super::apply(ThemeName::Nord, Some(red), 13);
        assert_eq!(super::tok().accent, red);
        assert_eq!(super::tok().bg, super::rgb(0x2e3440));
        super::apply(ThemeName::Midnight, None, 15);
        assert_eq!((super::ts(13.0), super::ts(26.0)), (15.0, 30.0));
        super::apply(ThemeName::Midnight, None, 12);
        assert_eq!(super::ts(13.0), 12.0);
        super::apply(ThemeName::Midnight, None, 13);
        assert_eq!(super::tok(), super::MIDNIGHT);
        assert_eq!(super::ts(12.0), 12.0);
    }
    use super::*;

    #[test]
    fn resolve_palette_and_hex() {
        assert_eq!(resolve("violet"), iced::Color::from_rgb8(0xa7, 0x8b, 0xfa));
        assert_eq!(resolve("#102030"), iced::Color::from_rgb8(0x10, 0x20, 0x30));
        assert_eq!(resolve("nope"), tok().muted);
    }

    fn contrast(a: Color, b: Color) -> f32 {
        let lum = |c: Color| {
            let f = |v: f32| if v <= 0.03928 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
            0.2126 * f(c.r) + 0.7152 * f(c.g) + 0.0722 * f(c.b) + 0.05
        };
        (lum(a) / lum(b)).max(lum(b) / lum(a))
    }

    #[test]
    fn text_is_readable_on_every_surface_of_every_theme() {
        for (name, t) in THEMES {
            for (what, surface) in [("bg", t.bg), ("column", t.panel), ("card", t.card), ("dialog", t.dialog), ("strip", t.strip), ("well", t.well)] {
                assert!(contrast(t.text, surface) >= 6.0, "{name:?} {what}: {}", contrast(t.text, surface));
                assert!(contrast(SOFT, surface) >= 3.0, "{name:?} {what} soft: {}", contrast(SOFT, surface));
            }
            for c in PALETTE {
                assert!(contrast(t.text, mix(t.card, c.1, 0.25)) >= 4.5, "{name:?} washed {}", c.0);
            }
        }
    }

    #[test]
    fn mix_halfway() {
        let m = mix(iced::Color::BLACK, iced::Color::WHITE, 0.5);
        assert!((m.r - 0.5).abs() < 1e-6 && (m.g - 0.5).abs() < 1e-6);
    }
}
