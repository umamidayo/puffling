//! The Preferences window: theme, accent, text size, animations and the data folder.
use super::{App, ColorTarget, Message, Modal};
use crate::icons;
use crate::prefs::ThemeName;
use crate::theme::{self, PALETTE, SEMIBOLD, SOFT, THEMES, tok, ts};
use iced::widget::{Space, button, checkbox, column, container, row, text};
use iced::{Alignment, Element, Fill, Task};
use std::path::PathBuf;

#[derive(Debug, Clone, Default)]
pub struct State {
    /// A picked folder waiting for "Use it anyway", and why.
    pub ask: Option<(PathBuf, &'static str)>,
    pub error: Option<String>,
}

#[derive(Debug, Clone)]
pub enum Msg {
    Theme(ThemeName),
    /// A palette name or `#rrggbb`; `None` is the theme's own accent.
    Accent(Option<String>),
    PickAccent,
    TextSize(u8),
    Animations(bool),
    ChangeFolder,
    FolderChosen(Option<PathBuf>),
    ConfirmFolder,
    CancelFolder,
    ResetFolder,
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
            Msg::ChangeFolder => {
                let dialog = rfd::AsyncFileDialog::new().set_title("Choose a folder for your boards");
                return Task::perform(dialog.pick_folder(), |f| msg(Msg::FolderChosen(f.map(|f| f.path().to_path_buf()))));
            }
            Msg::FolderChosen(None) => return Task::none(),
            Msg::FolderChosen(Some(p)) => {
                match crate::paths::folder_warning(&p) {
                    Some(why) => self.with_state(|s| s.ask = Some((p, why))),
                    None => self.change_folder(Some(p)),
                }
                return Task::none();
            }
            Msg::ConfirmFolder => {
                let mut ask = None;
                self.with_state(|s| ask = s.ask.take());
                if let Some((p, _)) = ask {
                    self.change_folder(Some(p));
                }
                return Task::none();
            }
            Msg::CancelFolder => {
                self.with_state(|s| s.ask = None);
                return Task::none();
            }
            Msg::ResetFolder => {
                self.change_folder(None);
                return Task::none();
            }
        }
        // A failed save is reported; the new look still shows for this session.
        self.save_prefs();
        self.apply_look();
        Task::none()
    }
}

impl App {
    fn with_state(&mut self, f: impl FnOnce(&mut State)) {
        if let Modal::Preferences(s) = &mut self.modal {
            f(s);
        }
    }

    fn change_folder(&mut self, folder: Option<PathBuf>) {
        let result = self.switch_data_folder(folder);
        self.with_state(|s| s.error = result.err());
    }
}

fn label<'a>(title: &'a str, note: &'a str) -> Element<'a, Message> {
    column![text(title).size(ts(13.0)), text(note).size(ts(11.0)).color(SOFT)].spacing(2).width(Fill).into()
}

pub fn view<'a>(app: &'a App, s: &'a State) -> Element<'a, Message> {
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
        let on = p.theme == name;
        // A chip, but with card corners: a pill clips the preview.
        let style = move |th: &iced::Theme, st| iced::widget::button::Style { border: iced::Border { radius: 10.0.into(), ..theme::chip(tok().accent, on)(th, st).border }, ..theme::chip(tok().accent, on)(th, st) };
        themes = themes.push(button(face).padding(6).style(style).on_press(msg(Msg::Theme(name))));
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
        folder_section(app, s),
    ]
    .spacing(14);
    container(body).padding(20).width(520).style(theme::panel).into()
}


fn folder_section<'a>(app: &'a App, s: &'a State) -> Element<'a, Message> {
    let path = text(app.store.data_dir().display().to_string()).size(ts(12.0)).font(theme::MONO).color(SOFT);
    let mut buttons = row![button(text("Change…").size(ts(12.0))).padding([4, 12]).style(theme::chip(tok().accent, false)).on_press(msg(Msg::ChangeFolder))].spacing(6);
    if app.prefs.data_folder.is_some() {
        buttons = buttons.push(button(text("Use default").size(ts(12.0))).padding([4, 12]).style(theme::chip(tok().accent, false)).on_press(msg(Msg::ResetFolder)));
    }
    let mut col = column![
        row![label("Data folder", "Boards aren't moved: Kanban shows the boards in the folder you pick. Restart Claude afterwards so it uses the new folder."), buttons]
            .spacing(12)
            .align_y(Alignment::Center),
        path,
    ]
    .spacing(6);
    if let Some((p, why)) = &s.ask {
        col = col.push(
            container(
                column![
                    text(format!("{}\n{why}", p.display())).size(ts(12.0)),
                    row![
                        button(text("Use it anyway").size(ts(12.0))).padding([4, 12]).style(theme::button_primary).on_press(msg(Msg::ConfirmFolder)),
                        button(text("Cancel").size(ts(12.0))).padding([4, 12]).style(theme::button_ghost).on_press(msg(Msg::CancelFolder)),
                    ]
                    .spacing(8),
                ]
                .spacing(8),
            )
            .padding(10)
            .style(theme::fill(theme::alpha(theme::resolve("yellow"), 0.12), 8.0)),
        );
    }
    if let Some(e) = &s.error {
        col = col.push(text(e.as_str()).size(ts(12.0)).color(theme::resolve("red")));
    }
    col.into()
}

#[cfg(test)]
mod tests {
    use super::Msg;
    use crate::app::tests::test_app;
    use crate::app::{ColorTarget, Message, Modal};
    use crate::prefs::{Prefs, ThemeName};
    use crate::theme::{self, MIDNIGHT, THEMES};
    use kanban_core::model::Author;
    use kanban_core::presets::Preset;
    use kanban_core::store::Store;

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
        // Holds the lock: every Preferences change re-applies the (default) look.
        let _g = lock();
        let (d, mut app) = test_app();
        let _ = app.update(Message::OpenPrefs);
        let _ = app.update(Message::Prefs(Msg::Animations(false)));
        assert!(!Prefs::load(d.path()).animations);
        assert!(!app.anims.enabled);
    }

    #[test]
    fn switching_folder_shows_its_boards_and_saves_pref() {
        let (d, mut app) = test_app();
        let other = tempfile::tempdir().unwrap();
        Store::open(other.path().to_path_buf(), Author::User).unwrap().create_board("Elsewhere", Preset::Software).unwrap();
        app.switch_data_folder(Some(other.path().to_path_buf())).unwrap();
        assert!(app.boards.iter().any(|(_, n)| n == "Elsewhere"), "{:?}", app.boards);
        assert_eq!(app.store.data_dir(), other.path());
        assert_eq!(app.prefs_dir, d.path());
        assert_eq!(Prefs::load(d.path()).data_folder.as_deref(), Some(other.path()));
        // Back to the default.
        app.switch_data_folder(None).unwrap();
        assert_eq!(app.store.data_dir(), d.path());
        assert_eq!(Prefs::load(d.path()).data_folder, None);
    }

    #[test]
    fn choosing_current_folder_is_a_no_op() {
        let (d, mut app) = test_app();
        let toasts = app.toasts.items.len();
        app.switch_data_folder(Some(d.path().to_path_buf())).unwrap();
        app.switch_data_folder(None).unwrap();
        assert_eq!(app.toasts.items.len(), toasts);
        assert_eq!(Prefs::load(d.path()).data_folder, None);
    }

    #[test]
    fn unwritable_folder_is_refused() {
        let (d, mut app) = test_app();
        let file = d.path().join("a-file");
        std::fs::write(&file, "x").unwrap();
        assert!(app.switch_data_folder(Some(file.join("sub"))).is_err());
        assert_eq!(app.store.data_dir(), d.path());
        assert_eq!(Prefs::load(d.path()).data_folder, None);
    }

    #[test]
    fn missing_data_folder_falls_back_with_notice() {
        let d = tempfile::tempdir().unwrap();
        let gone = d.path().join("gone");
        Prefs { data_folder: Some(gone.clone()), ..Default::default() }.save(d.path()).unwrap();
        let (app, _) = crate::app::App::start(None, d.path().to_path_buf());
        assert_eq!(app.store.data_dir(), d.path());
        let last = &app.toasts.items.last().unwrap().text;
        assert!(last.contains(&gone.display().to_string()), "{last}");
        // The choice is kept, so the drive coming back restores it.
        assert_eq!(Prefs::load(d.path()).data_folder, Some(gone));
    }

    #[test]
    fn use_default_clears_missing_folder() {
        let d = tempfile::tempdir().unwrap();
        Prefs { data_folder: Some(d.path().join("gone")), ..Default::default() }.save(d.path()).unwrap();
        let (mut app, _) = crate::app::App::start(None, d.path().to_path_buf());
        app.switch_data_folder(None).unwrap();
        assert_eq!(Prefs::load(d.path()).data_folder, None);
        assert_eq!(app.prefs.data_folder, None);
    }

    #[test]
    fn unwritable_saved_folder_falls_back_with_notice() {
        let d = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        // A folder named like the write probe makes writing it fail.
        std::fs::create_dir(other.path().join(".kanban-write-test")).unwrap();
        Prefs { data_folder: Some(other.path().to_path_buf()), ..Default::default() }.save(d.path()).unwrap();
        let (app, _) = crate::app::App::start(None, d.path().to_path_buf());
        assert_eq!(app.store.data_dir(), d.path());
        let last = &app.toasts.items.last().unwrap().text;
        assert!(last.contains(&other.path().display().to_string()), "{last}");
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
