//! The Preferences window: the look and the data folder, notifications, and sounds.
use super::alerts::{self, event_name};
use super::{App, ColorTarget, Message, Modal, blocking};
use crate::prefs::{SoundEvent, ThemeName};
use crate::theme::{self, PALETTE, SEMIBOLD, SOFT, THEMES, tok, ts};
use crate::winnotify::{self, Note, Target};
use crate::{icons, sound};
use iced::widget::{Space, button, checkbox, column, container, pick_list, row, slider, text};
use iced::{Alignment, Element, Fill, Task};
use jiff::civil::{Time, time};
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum Tab {
    #[default]
    General,
    Notifications,
    Sounds,
}

#[derive(Debug, Clone, Default)]
pub struct State {
    /// A picked folder waiting for "Use it anyway", and why.
    pub ask: Option<(PathBuf, &'static str)>,
    /// What went wrong on the open tab.
    pub error: Option<String>,
    pub tab: Tab,
    /// A test notification went out.
    pub tested: bool,
    /// The volume slider moved since the last save.
    pub volume_unsaved: bool,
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
    Tab(Tab),
    NotifyDue(bool),
    NotifyClaude(bool),
    NotifyWip(bool),
    Quiet(bool),
    QuietFrom(Time),
    QuietTo(Time),
    TestNotification,
    Tested(Result<(), String>),
    SoundsOn(bool),
    Volume(u8),
    VolumeDone,
    SoundOn(SoundEvent, bool),
    PickSound(SoundEvent),
    SoundPicked(SoundEvent, Option<PathBuf>),
    /// The copy's name in `sounds/`, and what the user's file was called.
    SoundImported(SoundEvent, Result<(String, String), String>),
    BuiltinSound(SoundEvent),
    Preview(SoundEvent),
    Previewed(SoundEvent, Result<Option<String>, String>),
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
                self.close_modal();
                return Task::none();
            }
            Msg::Tab(t) => {
                self.with_state(|s| (s.tab, s.error, s.tested) = (t, None, false));
                return Task::none();
            }
            Msg::NotifyDue(on) => self.prefs.notify.due = on,
            Msg::NotifyClaude(on) => self.prefs.notify.claude = on,
            Msg::NotifyWip(on) => self.prefs.notify.wip = on,
            Msg::Quiet(on) => self.prefs.notify.quiet = on,
            Msg::QuietFrom(t) => self.prefs.notify.quiet_from = t,
            Msg::QuietTo(t) => self.prefs.notify.quiet_to = t,
            Msg::TestNotification => return self.test_notification(),
            Msg::Tested(r) => {
                self.with_state(|s| (s.tested, s.error) = (r.is_ok(), r.err()));
                return Task::none();
            }
            Msg::SoundsOn(on) => self.prefs.sounds.on = on,
            Msg::Volume(v) => {
                self.prefs.sounds.volume = v;
                self.with_state(|s| s.volume_unsaved = true);
                return Task::none();
            }
            Msg::VolumeDone => self.with_state(|s| s.volume_unsaved = false),
            Msg::SoundOn(e, on) => self.prefs.sounds.choice_mut(e).on = on,
            Msg::PickSound(e) => {
                let dialog = rfd::AsyncFileDialog::new().set_title("Choose a sound").add_filter("Sounds", &sound::EXTENSIONS);
                return Task::perform(dialog.pick_file(), move |f| msg(Msg::SoundPicked(e, f.map(|f| f.path().to_path_buf()))));
            }
            Msg::SoundPicked(_, None) => return Task::none(),
            Msg::SoundPicked(e, Some(path)) => {
                let dir = self.store.data_dir().to_path_buf();
                let work = move || sound::import(&path, &dir).map(|file| (file, path.file_name().unwrap_or_default().to_string_lossy().into_owned()));
                return Task::perform(blocking(work), move |r| msg(Msg::SoundImported(e, r.unwrap_or_else(|| Err("Couldn't read that file".into())))));
            }
            Msg::SoundImported(e, Ok((file, name))) => {
                self.set_sound(e, Some(file), name);
                return Task::none();
            }
            Msg::SoundImported(_, Err(why)) => {
                match &mut self.modal {
                    Modal::Preferences(s) => s.error = Some(why),
                    _ => self.error(why),
                }
                return Task::none();
            }
            Msg::BuiltinSound(e) => {
                self.set_sound(e, None, String::new());
                return Task::none();
            }
            Msg::Preview(e) => return self.play_sound(e, move |r| msg(Msg::Previewed(e, r))),
            Msg::Previewed(e, r) => {
                let error = match r {
                    Ok(None) => None,
                    Ok(Some(why)) => Some(self.broken_sound(e, &why)),
                    Err(why) => Some(format!("Couldn't play a sound: {why}")),
                };
                self.with_state(|s| s.error = error);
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

    /// Switches `e` to an uploaded sound (`None`: the built-in one); the copy it replaces is deleted once that's saved.
    fn set_sound(&mut self, e: SoundEvent, file: Option<String>, name: String) {
        let mut prefs = self.prefs.clone();
        let choice = prefs.sounds.choice_mut(e);
        choice.name = name;
        let old = std::mem::replace(&mut choice.file, file);
        let dir = self.store.data_dir();
        let saved = prefs.save(&self.prefs_dir).map_err(|e| format!("Couldn't save the choice: {e}"));
        // After a failed save, the new copy is the one nothing uses.
        let unused = if saved.is_ok() { old } else { prefs.sounds.choice(e).file.clone() };
        if let Some(f) = unused.and_then(|f| sound::file(dir, &f)) {
            let _ = std::fs::remove_file(f);
        }
        if saved.is_ok() {
            self.prefs = prefs;
            self.alerts.told.remove(&e);
            self.alerts.sound_error = None;
        }
        self.with_state(|s| s.error = saved.err());
    }

    /// Shows a notification now, whatever the checkboxes and quiet hours say.
    fn test_notification(&mut self) -> Task<Message> {
        let own_sound = alerts::pick(&[SoundEvent::Notification], &self.prefs, false);
        let note = Note {
            tag: "test".into(),
            title: "Notifications work".into(),
            body: "Click to go to Kanban".into(),
            target: self.current.clone().map(|board| Target { board, card: None }),
            quietly: false,
        };
        let show = Task::perform(blocking(move || winnotify::show(&note, own_sound.is_some())), |r| {
            msg(Msg::Tested(r.unwrap_or_else(|| Err("Couldn't show a notification".into()))))
        });
        let play = own_sound.map_or_else(Task::none, |e| self.play_sound(e, move |r| Message::Alerts(alerts::Msg::Played(e, r))));
        Task::batch([show, play])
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
    let head = row![
        text("Preferences").size(ts(16.0)).font(SEMIBOLD).width(Fill),
        button(icons::ui("x", 16.0, SOFT)).style(theme::button_ghost).padding(6).on_press(msg(Msg::Close)),
    ]
    .align_y(Alignment::Center);
    let mut tabs = row![].spacing(8);
    for (t, name) in [(Tab::General, "General"), (Tab::Notifications, "Notifications"), (Tab::Sounds, "Sounds")] {
        tabs = tabs.push(chip(name, s.tab == t, Msg::Tab(t)));
    }
    let body = match s.tab {
        Tab::General => general(app, s),
        Tab::Notifications => notifications(app, s),
        Tab::Sounds => sounds(app),
    };
    let red = |e| text(e).size(ts(12.0)).color(theme::resolve("red"));
    let body = column![head, tabs, body].push(problem(app, s).map(red)).spacing(14);
    container(body).padding(20).width(560).style(theme::panel).into()
}

/// What to show in red at the bottom of the open tab.
fn problem<'a>(app: &'a App, s: &'a State) -> Option<&'a str> {
    s.error.as_deref().or(app.alerts.sound_error.as_deref())
}

fn chip<'a>(name: &'a str, on: bool, m: Msg) -> Element<'a, Message> {
    button(text(name).size(ts(12.0))).padding([4, 12]).style(theme::chip(tok().accent, on)).on_press(msg(m)).into()
}

fn check<'a>(title: &'a str, note: &'a str, on: bool, m: fn(bool) -> Msg) -> Element<'a, Message> {
    row![label(title, note), checkbox(on).on_toggle(move |v| msg(m(v)))].spacing(12).align_y(Alignment::Center).into()
}

fn notifications<'a>(app: &'a App, s: &'a State) -> Element<'a, Message> {
    const AWAY: &str = "When Kanban isn't the active window";
    let n = &app.prefs.notify;
    let at = |t: Time, m: fn(Time) -> Msg| {
        let half_hours: Vec<Clock> = (0..48).map(|i| Clock(time(i / 2, i % 2 * 30, 0, 0))).collect();
        pick_list(half_hours, Some(Clock(t)), move |c: Clock| msg(m(c.0))).text_size(ts(13.0)).padding([5, 10])
    };
    let quiet = n.quiet.then(|| row![text("From").size(ts(13.0)), at(n.quiet_from, Msg::QuietFrom), text("to").size(ts(13.0)), at(n.quiet_to, Msg::QuietTo)].spacing(8).align_y(Alignment::Center));
    let sent = s.tested.then(|| text("Sent. If you didn't see it, check Focus assist in Windows.").size(ts(12.0)).color(SOFT));
    column![
        check("Due cards", "The day before, on the day, and once overdue", n.due, Msg::NotifyDue),
        check("Claude changed something", AWAY, n.claude, Msg::NotifyClaude),
        check("Column over its WIP limit", AWAY, n.wip, Msg::NotifyWip),
        check("Quiet hours", "Kanban stays silent, apart from sounds for your own moves", n.quiet, Msg::Quiet),
    ]
    .push(quiet)
    .push(row![chip("Send a test", false, Msg::TestNotification)].push(sent).spacing(10).align_y(Alignment::Center))
    .spacing(14)
    .into()
}

fn sounds(app: &App) -> Element<'_, Message> {
    let p = &app.prefs.sounds;
    let volume = slider(0..=100u8, p.volume, |v| msg(Msg::Volume(v))).step(5u8).on_release(msg(Msg::VolumeDone)).width(180);
    let mut col = column![
        check("Sounds", "Short sounds when something happens", p.on, Msg::SoundsOn),
        row![label("Volume", ""), volume, text(format!("{}%", p.volume)).size(ts(12.0)).color(SOFT).width(36)].spacing(10).align_y(Alignment::Center),
    ]
    .spacing(14);
    for e in SoundEvent::ALL {
        let c = p.choice(e);
        let plays = if c.file.is_some() { c.name.as_str() } else { "Built-in" };
        let plays = text(plays).size(ts(11.0)).color(SOFT).wrapping(text::Wrapping::None);
        let name = column![text(event_name(e)).size(ts(13.0)), container(plays).width(Fill).clip(true)].spacing(2).width(Fill);
        let builtin = c.file.is_some().then(|| chip("Use built-in", false, Msg::BuiltinSound(e)));
        col = col.push(
            row![
                checkbox(c.on).on_toggle(move |v| msg(Msg::SoundOn(e, v))),
                name,
                button(icons::ui("play", 14.0, tok().text)).padding(6).style(theme::button_ghost).on_press(msg(Msg::Preview(e))),
                chip("Choose file…", false, Msg::PickSound(e)),
            ]
            .push(builtin)
            .spacing(10)
            .align_y(Alignment::Center),
        );
    }
    col.into()
}

/// A time of day in the quiet-hours menus.
#[derive(Clone, PartialEq)]
struct Clock(Time);

impl std::fmt::Display for Clock {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:02}:{:02}", self.0.hour(), self.0.minute())
    }
}

fn general<'a>(app: &'a App, s: &'a State) -> Element<'a, Message> {
    let p = &app.prefs;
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

    column![
        text("Theme").size(ts(13.0)),
        themes,
        label("Accent color", "Buttons, highlights and selection. The first swatch is the theme's own."),
        accents.wrap(),
        row![label("Text size", ""), sizes].align_y(Alignment::Center),
        row![
            label("Animations", "Card slides, fades and glows"),
            checkbox(p.animations).on_toggle(|on| msg(Msg::Animations(on)))
        ]
        .align_y(Alignment::Center),
        folder_section(app, s),
    ]
    .spacing(14)
    .into()
}

fn folder_section<'a>(app: &'a App, s: &'a State) -> Element<'a, Message> {
    let path = text(app.store.data_dir().display().to_string()).size(ts(12.0)).font(theme::MONO).color(SOFT).wrapping(text::Wrapping::WordOrGlyph);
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
    col.into()
}

#[cfg(test)]
mod tests {
    use super::{Msg, Tab, problem};
    use crate::app::tests::test_app;
    use crate::app::{App, ColorTarget, Message, Modal};
    use crate::prefs::{NotifyPrefs, Prefs, SoundEvent, ThemeName};
    use crate::theme::{self, MIDNIGHT, THEMES};
    use kanban_core::model::Author;
    use kanban_core::presets::Preset;
    use kanban_core::store::Store;
    use jiff::civil::time;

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

    /// Opens Preferences and returns the lock every change there needs.
    fn opened() -> (std::sync::MutexGuard<'static, ()>, tempfile::TempDir, App) {
        let g = lock();
        let (d, mut app) = test_app();
        let _ = app.update(Message::OpenPrefs);
        (g, d, app)
    }
    fn send(app: &mut App, m: Msg) {
        let _ = app.update(Message::Prefs(m));
    }
    fn error(app: &App) -> Option<&str> {
        let Modal::Preferences(s) = &app.modal else { panic!("Preferences closed") };
        s.error.as_deref()
    }

    #[test]
    fn notification_choices_save() {
        let (_g, d, mut app) = opened();
        let (from, to) = (time(21, 30, 0, 0), time(7, 0, 0, 0));
        for m in [Msg::NotifyDue(false), Msg::NotifyClaude(false), Msg::NotifyWip(false), Msg::Quiet(true), Msg::QuietFrom(from), Msg::QuietTo(to)] {
            send(&mut app, m);
        }
        let want = NotifyPrefs { due: false, claude: false, wip: false, quiet: true, quiet_from: from, quiet_to: to };
        assert_eq!(Prefs::load(d.path()).notify, want);
        send(&mut app, Msg::SoundsOn(false));
        send(&mut app, Msg::SoundOn(SoundEvent::Done, false));
        let p = Prefs::load(d.path()).sounds;
        assert!(!p.on && !p.done.on && p.moved.on);
    }

    #[test]
    fn uploaded_sound_is_saved_and_replaced() {
        let (_g, d, mut app) = opened();
        let add = |app: &mut App, file: &str, name: &str| {
            std::fs::create_dir_all(d.path().join("sounds")).unwrap();
            std::fs::write(d.path().join("sounds").join(file), "x").unwrap();
            send(app, Msg::SoundImported(SoundEvent::Claude, Ok((file.into(), name.into()))));
        };
        add(&mut app, "id1.wav", "Ding.wav");
        let c = Prefs::load(d.path()).sounds.claude;
        assert_eq!((c.file.as_deref(), c.name.as_str()), (Some("id1.wav"), "Ding.wav"));
        add(&mut app, "id2.mp3", "Dong.mp3");
        assert!(!d.path().join("sounds/id1.wav").exists() && d.path().join("sounds/id2.mp3").exists());
        assert_eq!(app.prefs.sounds.moved, Default::default());
        send(&mut app, Msg::BuiltinSound(SoundEvent::Claude));
        assert!(!d.path().join("sounds/id2.mp3").exists());
        assert_eq!(Prefs::load(d.path()).sounds.claude, Default::default());
    }

    #[test]
    fn old_sound_stays_if_the_choice_cant_be_saved() {
        let (_g, d, mut app) = opened();
        std::fs::create_dir_all(d.path().join("sounds")).unwrap();
        std::fs::write(d.path().join("sounds/id1.wav"), "x").unwrap();
        send(&mut app, Msg::SoundImported(SoundEvent::Claude, Ok(("id1.wav".into(), "Ding.wav".into()))));
        app.prefs_dir = d.path().join("boards.json"); // a file: nothing can be saved in it
        send(&mut app, Msg::BuiltinSound(SoundEvent::Claude));
        assert!(d.path().join("sounds/id1.wav").exists());
        assert_eq!(app.prefs.sounds.claude.file.as_deref(), Some("id1.wav"));
        assert!(error(&app).is_some());
    }

    #[test]
    fn refused_sound_changes_nothing() {
        let (_g, _d, mut app) = opened();
        let before = app.prefs.sounds.clone();
        send(&mut app, Msg::SoundImported(SoundEvent::Claude, Err("too big".into())));
        assert_eq!(error(&app), Some("too big"));
        assert_eq!(app.prefs.sounds, before);
        send(&mut app, Msg::Tab(Tab::General));
        assert_eq!(error(&app), None);
        // With Preferences closed by now, it's still said.
        send(&mut app, Msg::Close);
        send(&mut app, Msg::SoundImported(SoundEvent::Claude, Err("too big".into())));
        assert_eq!(app.toasts.items.last().unwrap().text, "too big");
    }

    #[test]
    fn volume_saves_when_released() {
        let (_g, d, mut app) = opened();
        send(&mut app, Msg::Volume(80));
        assert_eq!((app.prefs.sounds.volume, Prefs::load(d.path()).sounds.volume), (80, 50));
        send(&mut app, Msg::VolumeDone);
        assert_eq!(Prefs::load(d.path()).sounds.volume, 80);
        send(&mut app, Msg::Volume(10));
        let _ = app.update(Message::CloseModal);
        assert_eq!(Prefs::load(d.path()).sounds.volume, 10);
    }

    #[test]
    fn broken_sound_note_shows_until_closed() {
        let (_g, _d, mut app) = opened();
        app.alerts.sound_error = Some("broken".into());
        // On every tab: closing clears it, so it must have been seen.
        for t in [Tab::General, Tab::Notifications, Tab::Sounds] {
            send(&mut app, Msg::Tab(t));
            let Modal::Preferences(s) = &app.modal else { panic!() };
            assert_eq!(problem(&app, s), Some("broken"));
        }
        send(&mut app, Msg::Close);
        assert_eq!(app.alerts.sound_error, None);
        app.alerts.sound_error = Some("broken".into());
        let _ = app.update(Message::OpenPrefs);
        let _ = app.update(Message::CloseModal);
        assert_eq!(app.alerts.sound_error, None);
    }

    #[test]
    fn test_and_preview_report_problems() {
        let (_g, _d, mut app) = opened();
        send(&mut app, Msg::Tested(Err("turned off".into())));
        assert_eq!(error(&app), Some("turned off"));
        send(&mut app, Msg::Previewed(SoundEvent::Moved, Err("no device".into())));
        assert!(error(&app).unwrap().contains("no device"));
        send(&mut app, Msg::Previewed(SoundEvent::Moved, Ok(None)));
        assert_eq!(error(&app), None);
    }
}
