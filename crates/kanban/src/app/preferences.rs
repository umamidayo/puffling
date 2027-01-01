//! The Preferences window: the look and the data folder, notifications, sounds, and connecting an AI.
use super::alerts::{self, event_name};
use super::menus::{self, MenuId};
use super::{App, Message, Modal, PickTarget, blocking, connect};
use crate::prefs::{CloudDue, SoundEvent, ThemeName};
use crate::theme::{self, PALETTE, SEMIBOLD, SOFT, THEMES, tok, ts};
use crate::winnotify::{self, Note, Target};
use crate::sound;
use crate::widgets::bars::{Bars, bars};
use crate::widgets::color_picker::{capital, swatch};
use crate::widgets::controls::{Place, action, grid, round_in, switcher, tile};
use iced::widget::{Space, button, column, container, row, text};
use iced::{Alignment, Element, Fill, Task};
use jiff::civil::{Time, time};
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum Tab {
    #[default]
    General,
    Notifications,
    Sounds,
    Ai,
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
    /// It starts with Windows.
    pub autostart: bool,
    pub ai: connect::State,
}

#[derive(Debug, Clone)]
pub enum Msg {
    Theme(ThemeName),
    /// A palette name or `#rrggbb`; `None` is the theme's own accent.
    Accent(Option<String>),
    PickAccent,
    TextSize(u8),
    Animations(bool),
    Tray(bool),
    Autostart(bool),
    Updates(bool),
    ChangeFolder,
    FolderChosen(Option<PathBuf>),
    ConfirmFolder,
    CancelFolder,
    ResetFolder,
    Close,
    Tab(Tab),
    NotifyDue(bool),
    NotifyClaude(bool),
    NotifyGiven(bool),
    CloudDue(CloudDue),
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
                self.open_picker(PickTarget::Accent);
                return Task::none();
            }
            Msg::TextSize(n) => self.prefs.text_size = n,
            Msg::Animations(on) => {
                self.prefs.animations = on;
                self.anims.enabled = on;
            }
            Msg::Tray(on) => {
                self.prefs.tray = on;
                self.save_prefs();
                return self.settle_tray();
            }
            Msg::Updates(on) => self.prefs.updates = on,
            Msg::Autostart(on) => {
                let r = crate::autostart::set(&self.registry, &connect::exe(), on);
                self.with_state(|s| (s.autostart, s.error) = (on && r.is_ok(), r.err()));
                return Task::none();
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
            Msg::NotifyGiven(on) => self.prefs.notify.given = on,
            Msg::CloudDue(c) => self.prefs.notify.cloud_due = c,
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
                let dir = self.local_folder();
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
        let dir = self.local_folder();
        let saved = prefs.save(&self.prefs_dir).map_err(|e| format!("Couldn't save the choice: {e}"));
        // After a failed save, the new copy is the one nothing uses.
        let unused = if saved.is_ok() { old } else { prefs.sounds.choice(e).file.clone() };
        if let Some(f) = unused.and_then(|f| sound::file(&dir, &f)) {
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
            body: "Click to go to Puffling".into(),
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
    let head = row![text("Preferences").size(ts(17.0)).font(SEMIBOLD).width(Fill), round_in("x", ("Close", "Esc"), SOFT, 30.0, Some(msg(Msg::Close)))].align_y(Alignment::Center);
    let place = |t: Tab, icon, name: &str| Place { icon, name: name.into(), on: s.tab == t, press: msg(Msg::Tab(t)) };
    let tabs = switcher(vec![place(Tab::General, "palette", "General"), place(Tab::Notifications, "bell", "Notifications"), place(Tab::Sounds, "volume-2", "Sounds"), place(Tab::Ai, "sparkles", "AI")]);
    let body = match s.tab {
        Tab::General => general(app, s),
        Tab::Notifications => notifications(app, s),
        Tab::Sounds => sounds(app),
        Tab::Ai => connect::view(app, &s.ai),
    };
    let red = |e| text(e).size(ts(12.0)).color(theme::resolve("red"));
    let body = column![head, tabs, body].push(problem(app, s).map(red)).spacing(16);
    container(body).padding(22).width(580).into()
}

/// Tiles per row: one when the window is narrow.
fn per_row(app: &App) -> usize {
    if app.size.width < 560.0 * ts(1.0) { 1 } else { 2 }
}

/// What to show in red at the bottom of the open tab.
fn problem<'a>(app: &'a App, s: &'a State) -> Option<&'a str> {
    s.error.as_deref().or(app.alerts.sound_error.as_deref())
}

fn icon_of(e: SoundEvent) -> &'static str {
    match e {
        SoundEvent::Moved => "move",
        SoundEvent::Done => "circle-check",
        SoundEvent::Claude => "sparkles",
        SoundEvent::Notification => "bell",
    }
}

fn color_of(e: SoundEvent) -> iced::Color {
    theme::resolve(match e {
        SoundEvent::Moved => "blue",
        SoundEvent::Done => "green",
        SoundEvent::Claude => "violet",
        SoundEvent::Notification => "yellow",
    })
}

/// Half past and on the hour, all day.
pub fn half_hours() -> impl Iterator<Item = Time> {
    (0..48).map(|i| time(i / 2, i % 2 * 30, 0, 0))
}

pub fn clock(t: Time) -> String {
    format!("{:02}:{:02}", t.hour(), t.minute())
}

fn notifications<'a>(app: &'a App, s: &'a State) -> Element<'a, Message> {
    const AWAY: &str = "when Puffling isn't in front";
    let n = &app.prefs.notify;
    let team = app.cloud.is_some();
    let mut tiles = vec![
        tile("calendar", if team { "Due cards on this computer" } else { "Due cards" }, "the day before, the day and once overdue", n.due, theme::resolve("yellow"), msg(Msg::NotifyDue(!n.due))),
        tile("sparkles", "AI changed something", AWAY, n.claude, theme::resolve("violet"), msg(Msg::NotifyClaude(!n.claude))),
        tile("gauge", "Column over its limit", AWAY, n.wip, theme::resolve("red"), msg(Msg::NotifyWip(!n.wip))),
        tile("moon", "Quiet hours", "silent, apart from your own moves", n.quiet, theme::resolve("blue"), msg(Msg::Quiet(!n.quiet))),
    ];
    if team {
        tiles.insert(1, tile("user-plus", "When someone gives me a card", AWAY, n.given, theme::resolve("green"), msg(Msg::NotifyGiven(!n.given))));
    }
    let cloud = team.then(|| {
        let which = menus::dropdown(app, MenuId::CloudDue, n.cloud_due.name().into(), n.cloud_due.icon(), theme::resolve("cyan"), ts(170.0));
        row![text("Due cards in Cloud").size(ts(13.0)), which].spacing(10).align_y(Alignment::Center)
    });
    let at = |t: Time, id| menus::dropdown(app, id, clock(t), "clock", theme::resolve("blue"), ts(130.0));
    let quiet = n.quiet.then(|| row![text("From").size(ts(13.0)), at(n.quiet_from, MenuId::QuietFrom), text("to").size(ts(13.0)), at(n.quiet_to, MenuId::QuietTo)].spacing(10).align_y(Alignment::Center));
    let sent = s.tested.then(|| text("Sent. If you didn't see it, check Focus assist in Windows.").size(ts(12.0)).color(SOFT));
    column![grid(tiles, per_row(app), 10.0)]
        .push(cloud)
        .push(quiet)
        .push(row![action("bell-ring", "Send a test").on_press(msg(Msg::TestNotification))].push(sent).spacing(10).align_y(Alignment::Center))
        .spacing(14)
        .into()
}

fn sounds(app: &App) -> Element<'_, Message> {
    let p = &app.prefs.sounds;
    let volume = Bars {
        heights: (1..=20).map(|i| 0.18 + 0.82 * i as f32 / 20.0).collect(),
        value: f32::from(p.volume) / 100.0,
        standing: true,
        set: Some(Box::new(|v| msg(Msg::Volume((v * 20.0).round() as u8 * 5)))),
        done: msg(Msg::VolumeDone),
    };
    let mut col = column![
        tile("volume-2", "Sounds", "short sounds when something happens", p.on, tok().accent, msg(Msg::SoundsOn(!p.on))),
        row![label("Volume", ""), container(bars(volume, 44.0)).width(ts(240.0)), text(format!("{}%", p.volume)).size(ts(12.0)).color(SOFT).width(36)].spacing(10).align_y(Alignment::Center),
    ]
    .spacing(14);
    for e in SoundEvent::ALL {
        let c = p.choice(e);
        let plays = if c.file.is_some() { c.name.as_str() } else { "built-in" };
        let builtin = c.file.is_some().then(|| round_in("rotate-ccw", "Use the built-in sound", SOFT, 32.0, Some(msg(Msg::BuiltinSound(e)))));
        col = col.push(
            row![
                container(tile(icon_of(e), event_name(e), plays, c.on, color_of(e), msg(Msg::SoundOn(e, !c.on)))).width(Fill),
                round_in("play", "Hear it", tok().text, 34.0, Some(msg(Msg::Preview(e)))),
                action("folder-open", "Choose file").on_press(msg(Msg::PickSound(e))),
            ]
            .push(builtin)
            .spacing(8)
            .align_y(Alignment::Center),
        );
    }
    col.into()
}

fn general<'a>(app: &'a App, s: &'a State) -> Element<'a, Message> {
    let p = &app.prefs;
    let mut themes = row![].spacing(8);
    for (name, t) in THEMES {
        let block = |c, w: f32| container(Space::new().width(w).height(26)).style(theme::fill(c, 4.0));
        let preview = container(row![block(t.panel, 22.0), block(t.card, 22.0), block(t.accent, 10.0)].spacing(4)).padding(8).style(theme::fill(t.bg, 8.0));
        let face = column![preview, text(format!("{name:?}")).size(ts(12.0))].spacing(6).align_x(Alignment::Center);
        let on = p.theme == name;
        themes = themes.push(button(face).padding(7).style(theme::choice(tok().accent, on)).on_press(msg(Msg::Theme(name))));
    }

    let own = THEMES.iter().find(|(n, _)| *n == p.theme).map_or(tok().accent, |(_, t)| t.accent);
    let mut accents = row![swatch(own, p.accent.is_none(), "The theme's own", msg(Msg::Accent(None)))]
        .spacing(8)
        .align_y(Alignment::Center);
    for (name, c) in PALETTE {
        accents = accents.push(swatch(c, p.accent.as_deref() == Some(name), capital(name), msg(Msg::Accent(Some(name.to_string())))));
    }
    let custom = p.accent.as_deref().filter(|a| a.starts_with('#'));
    let custom_label = if custom.is_some() { "Custom ✓" } else { "Custom…" };
    accents = accents.push(button(text(custom_label).size(ts(12.0))).style(theme::choice(tok().accent, custom.is_some())).padding([8, 12]).on_press(msg(Msg::PickAccent)));

    let mut sizes = row![].spacing(6);
    for (n, name) in TEXT_SIZES {
        sizes = sizes.push(button(text(name).size(ts(12.0))).padding([8, 14]).style(theme::choice(tok().accent, p.text_size == n)).on_press(msg(Msg::TextSize(n))));
    }

    column![
        text("Theme").size(ts(13.0)),
        themes.wrap(),
        label("Accent color", "Buttons, highlights and selection. The first swatch is the theme's own."),
        accents.wrap(),
        row![label("Text size", ""), sizes].align_y(Alignment::Center),
        tile("sparkles", "Animations", "slides, sparks and fades", p.animations, theme::resolve("pink"), msg(Msg::Animations(!p.animations))),
        grid(
            vec![
                tile("moon-star", "Stay in the tray", "closing the window hides it", p.tray, theme::resolve("violet"), msg(Msg::Tray(!p.tray))),
                tile("rocket", "Start with Windows", if p.tray { "quietly, in the tray" } else { "opens the window" }, s.autostart, theme::resolve("orange"), msg(Msg::Autostart(!s.autostart))),
            ],
            per_row(app),
            10.0,
        ),
        folder_section(app, s),
        tile("download", "Look for new versions", "asks GitHub, sends nothing about you", p.updates, theme::resolve("green"), msg(Msg::Updates(!p.updates))),
        row![
            label("Version", app.updates.said.as_deref().unwrap_or(concat!("Puffling ", env!("CARGO_PKG_VERSION")))),
            action("refresh-cw", "Look now").on_press(Message::Update(super::update::Msg::Look(true))),
        ]
        .spacing(12)
        .align_y(Alignment::Center),
        action("bird", "Show the welcome again").on_press(Message::Welcome(super::welcome::Msg::Open)),
    ]
    .spacing(14)
    .into()
}

fn folder_section<'a>(app: &'a App, s: &'a State) -> Element<'a, Message> {
    let path = text(app.local_folder().display().to_string()).size(ts(12.0)).font(theme::MONO).color(SOFT).wrapping(text::Wrapping::WordOrGlyph);
    let mut buttons = row![action("folder-open", "Change").on_press(msg(Msg::ChangeFolder))].spacing(6);
    if app.prefs.data_folder.is_some() {
        buttons = buttons.push(action("rotate-ccw", "Use default").on_press(msg(Msg::ResetFolder)));
    }
    let mut col = column![
        row![label("Data folder", "Boards aren't moved: Puffling shows the boards in the folder you pick. Restart your AI app afterwards so it uses the new folder."), buttons]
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
                        action("check", "Use it anyway").main().on_press(msg(Msg::ConfirmFolder)),
                        action("x", "Cancel").on_press(msg(Msg::CancelFolder)),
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
    use crate::app::{App, Message, Modal, PickTarget};
    use crate::prefs::{CloudDue, NotifyPrefs, Prefs, SoundEvent, ThemeName};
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
    fn tray_and_starting_with_windows_are_kept() {
        let (d, mut app) = test_app();
        app.registry = format!("Software\\PufflingTest-{}", kanban_core::ids::new_id());
        let _ = app.update(Message::OpenPrefs);
        let _ = app.update(Message::Prefs(Msg::Tray(true)));
        assert!(Prefs::load(d.path()).tray && app.tray.menu.is_some());
        let _ = app.update(Message::Prefs(Msg::Autostart(true)));
        let _ = app.view();
        let _ = app.update(Message::OpenPrefs);
        assert!(matches!(&app.modal, Modal::Preferences(s) if s.autostart), "Windows has it");
        let _ = app.update(Message::Prefs(Msg::Autostart(false)));
        let _ = app.update(Message::Prefs(Msg::Tray(false)));
        assert!(!crate::autostart::listed(&app.registry) && app.tray.menu.is_none());
        use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RegDeleteTreeW};
        // SAFETY: the string outlives the call.
        unsafe {
            let _ = RegDeleteTreeW(HKEY_CURRENT_USER, &windows::core::HSTRING::from(&app.registry));
        }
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
        assert!(matches!(app.modal, Modal::Picker { target: PickTarget::Accent, .. }));
        let _ = app.update(Message::Color(crate::widgets::color_picker::Msg::Hex("ABCDEF".into())));
        let _ = app.update(Message::Color(crate::widgets::color_picker::Msg::Commit));
        assert_eq!(Prefs::load(d.path()).accent.as_deref(), Some("#abcdef"));
        assert_eq!(theme::tok().accent, theme::resolve("#abcdef"));
        let _ = app.update(Message::Key(crate::app::keys::Action::Escape));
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
        for m in [Msg::NotifyDue(false), Msg::NotifyClaude(false), Msg::NotifyGiven(false), Msg::CloudDue(CloudDue::All), Msg::NotifyWip(false), Msg::Quiet(true), Msg::QuietFrom(from), Msg::QuietTo(to)] {
            send(&mut app, m);
        }
        let want = NotifyPrefs { due: false, cloud_due: CloudDue::All, given: false, claude: false, wip: false, quiet: true, quiet_from: from, quiet_to: to };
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
