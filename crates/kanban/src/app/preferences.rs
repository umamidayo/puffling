//! The Preferences window: theme, accent, text size, animations and the data folder.
use super::{App, ColorTarget, Message, Modal};
use crate::icons;
use crate::prefs::ThemeName;
use crate::theme::{self, PALETTE, SEMIBOLD, SOFT, THEMES, tok, ts};
use iced::widget::{Space, button, checkbox, column, container, row, text};
use iced::{Alignment, Element, Fill, Task};

#[derive(Debug, Clone, Default)]
pub struct State {}

#[derive(Debug, Clone)]
pub enum Msg {
    Theme(ThemeName),
    /// A palette name or `#rrggbb`; `None` is the theme's own accent.
    Accent(Option<String>),
    PickAccent,
    TextSize(u8),
    Animations(bool),
    Close,
}

fn msg(m: Msg) -> Message {
    Message::Prefs(m)
}

pub const TEXT_SIZES: [(u8, &str); 3] = [(12, "Small"), (13, "Normal"), (15, "Large")];

impl App {
    pub(super) fn prefs_msg(&mut self, m: Msg) -> Task<Message> {
        match m {
            Msg::Theme(t) => self.prefs.theme = t,
            Msg::Accent(a) => self.prefs.accent = a,
            Msg::PickAccent => {
                self.open_color_picker(ColorTarget::Accent);
                return Task::none();
            }
            Msg::TextSize(n) => self.prefs.text_size = n,
            Msg::Animations(on) => {
                self.prefs.animations = on;
                self.anims.enabled = on;
            }
            Msg::Close => {
                self.modal = Modal::None;
                return Task::none();
            }
        }
        // A failed save is reported; the new look still shows for this session.
        self.save_prefs();
        self.apply_look();
        Task::none()
    }
}

fn label<'a>(title: &'a str, note: &'a str) -> Element<'a, Message> {
    column![text(title).size(ts(13.0)), text(note).size(ts(11.0)).color(SOFT)].spacing(2).width(Fill).into()
}

pub fn view<'a>(app: &'a App, _s: &'a State) -> Element<'a, Message> {
    let p = &app.prefs;
    let head = row![
        text("Preferences").size(ts(16.0)).font(SEMIBOLD).width(Fill),
        button(icons::ui("x", 16.0, SOFT)).style(theme::button_ghost).padding(6).on_press(msg(Msg::Close)),
    ]
    .align_y(Alignment::Center);

    let mut themes = row![].spacing(10);
    for (name, t) in THEMES {
        let block = |c, w: f32| container(Space::new().width(w).height(26)).style(theme::fill(c, 4.0));
        let preview = container(row![block(t.panel, 22.0), block(t.card, 22.0), block(t.accent, 10.0)].spacing(4)).padding(8).style(theme::fill(t.bg, 8.0));
        let face = column![preview, text(format!("{name:?}")).size(ts(12.0))].spacing(6).align_x(Alignment::Center);
        themes = themes.push(button(face).padding(6).style(theme::chip(tok().accent, p.theme == name)).on_press(msg(Msg::Theme(name))));
    }

    let mut accents = row![button(Space::new().width(18).height(18)).style(theme::swatch(THEMES.iter().find(|(n, _)| *n == p.theme).map_or(tok().accent, |(_, t)| t.accent), p.accent.is_none())).on_press(msg(Msg::Accent(None)))]
        .spacing(8)
        .align_y(Alignment::Center);
    for (name, c) in PALETTE {
        accents = accents.push(button(Space::new().width(18).height(18)).style(theme::swatch(c, p.accent.as_deref() == Some(name))).on_press(msg(Msg::Accent(Some(name.to_string())))));
    }
    let custom = p.accent.as_deref().filter(|a| a.starts_with('#'));
    let custom_label = if custom.is_some() { "Custom ✓" } else { "Custom…" };
    accents = accents.push(button(text(custom_label).size(ts(12.0))).style(theme::chip(tok().accent, custom.is_some())).padding([4, 10]).on_press(msg(Msg::PickAccent)));

    let mut sizes = row![].spacing(6);
    for (n, name) in TEXT_SIZES {
        sizes = sizes.push(button(text(name).size(ts(12.0))).padding([4, 12]).style(theme::chip(tok().accent, p.text_size == n)).on_press(msg(Msg::TextSize(n))));
    }

    let body = column![
        head,
        text("Theme").size(ts(13.0)),
        themes,
        label("Accent color", "Buttons, highlights and selection. The first swatch is the theme's own."),
        accents,
        row![label("Text size", ""), sizes].align_y(Alignment::Center),
        row![
            label("Animations", "Card slides, fades and glows"),
            checkbox(p.animations).on_toggle(|on| msg(Msg::Animations(on)))
        ]
        .align_y(Alignment::Center),
    ]
    .spacing(14);
    container(body).padding(20).width(520).style(theme::panel).into()
}


#[cfg(test)]
mod tests {
    use super::Msg;
    use crate::app::tests::test_app;
    use crate::app::{ColorTarget, Message, Modal};
    use crate::prefs::{Prefs, ThemeName};
    use crate::theme::{self, MIDNIGHT, THEMES};

    fn lock() -> std::sync::MutexGuard<'static, ()> {
        theme::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn reset() {
        theme::apply(ThemeName::Midnight, None, 13);
    }

    #[test]
    fn theme_choice_saves_and_applies() {
        let _g = lock();
        let (d, mut app) = test_app();
        let _ = app.update(Message::OpenPrefs);
        let _ = app.update(Message::Prefs(Msg::Theme(ThemeName::Nord)));
        assert_eq!(Prefs::load(d.path()).theme, ThemeName::Nord);
        assert_eq!(theme::tok(), THEMES[1].1);
        reset();
    }

    #[test]
    fn accent_default_clears_override() {
        let _g = lock();
        let (d, mut app) = test_app();
        let _ = app.update(Message::OpenPrefs);
        let _ = app.update(Message::Prefs(Msg::Accent(Some("#ff0000".into()))));
        assert_eq!(theme::tok().accent, theme::resolve("#ff0000"));
        let _ = app.update(Message::Prefs(Msg::Accent(None)));
        assert_eq!(Prefs::load(d.path()).accent, None);
        assert_eq!(theme::tok().accent, MIDNIGHT.accent);
        reset();
    }

    #[test]
    fn text_size_saves_and_scales() {
        let _g = lock();
        let (d, mut app) = test_app();
        let _ = app.update(Message::OpenPrefs);
        let _ = app.update(Message::Prefs(Msg::TextSize(15)));
        assert_eq!(Prefs::load(d.path()).text_size, 15);
        assert_eq!(theme::ts(13.0), 15.0);
        reset();
    }

    #[test]
    fn animations_toggle_reaches_anims() {
        let (d, mut app) = test_app();
        let _ = app.update(Message::OpenPrefs);
        let _ = app.update(Message::Prefs(Msg::Animations(false)));
        assert!(!Prefs::load(d.path()).animations);
        assert!(!app.anims.enabled);
    }

    #[test]
    fn custom_accent_from_picker_saves_hex() {
        let _g = lock();
        let (d, mut app) = test_app();
        let _ = app.update(Message::OpenPrefs);
        let _ = app.update(Message::Prefs(Msg::PickAccent));
        assert!(matches!(app.modal, Modal::ColorPicker { target: ColorTarget::Accent, .. }));
        let _ = app.update(Message::Color(crate::widgets::color_picker::Msg::Hex("ABCDEF".into())));
        let _ = app.update(Message::Color(crate::widgets::color_picker::Msg::Apply));
        assert_eq!(Prefs::load(d.path()).accent.as_deref(), Some("#abcdef"));
        assert_eq!(theme::tok().accent, theme::resolve("#abcdef"));
        assert!(matches!(app.modal, Modal::Preferences(_)), "back to Preferences");
        reset();
    }
}
