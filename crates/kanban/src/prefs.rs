//! App preferences, saved at `<prefs dir>/prefs.json` (see `paths::prefs_dir`), never in the data folder.
use jiff::civil::{Time, time};
use kanban_core::storage::{StorageError, load_json, save_json};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

const RECENT_MAX: usize = 8;

/// How much Claude may do over MCP (spec §8.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    ReadOnly,
    #[default]
    Edit,
    Full,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct McpPrefs {
    pub level: Level,
    /// Boards Claude can't see. New boards are visible.
    pub hidden_boards: Vec<String>,
}

/// The shipped themes (spec §5.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemeName {
    #[default]
    Midnight,
    Nord,
    Forest,
    Ember,
}

/// What can make a sound (spec §7.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SoundEvent {
    /// You moved a card.
    Moved,
    /// You moved a card into the last column.
    Done,
    /// Claude changed something.
    Claude,
    /// A Windows notification arrived.
    Notification,
}

impl SoundEvent {
    pub const ALL: [SoundEvent; 4] = [SoundEvent::Moved, SoundEvent::Done, SoundEvent::Claude, SoundEvent::Notification];
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SoundChoice {
    pub on: bool,
    /// The uploaded file in the data folder's `sounds/`; `None` is the built-in sound.
    pub file: Option<String>,
    /// What the user's file was called.
    pub name: String,
}

impl Default for SoundChoice {
    fn default() -> Self {
        SoundChoice { on: true, file: None, name: String::new() }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SoundPrefs {
    pub on: bool,
    /// 0 to 100.
    pub volume: u8,
    pub moved: SoundChoice,
    pub done: SoundChoice,
    pub claude: SoundChoice,
    pub notification: SoundChoice,
}

impl Default for SoundPrefs {
    fn default() -> Self {
        let c = SoundChoice::default;
        SoundPrefs { on: true, volume: 50, moved: c(), done: c(), claude: c(), notification: c() }
    }
}

impl SoundPrefs {
    pub fn choice(&self, e: SoundEvent) -> &SoundChoice {
        match e {
            SoundEvent::Moved => &self.moved,
            SoundEvent::Done => &self.done,
            SoundEvent::Claude => &self.claude,
            SoundEvent::Notification => &self.notification,
        }
    }

    pub fn choice_mut(&mut self, e: SoundEvent) -> &mut SoundChoice {
        match e {
            SoundEvent::Moved => &mut self.moved,
            SoundEvent::Done => &mut self.done,
            SoundEvent::Claude => &mut self.claude,
            SoundEvent::Notification => &mut self.notification,
        }
    }
}

/// Which of the team's due cards are told of.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CloudDue {
    #[default]
    Mine,
    All,
    Off,
}

impl CloudDue {
    pub const ALL: [CloudDue; 3] = [CloudDue::Mine, CloudDue::All, CloudDue::Off];

    pub fn name(self) -> &'static str {
        match self {
            CloudDue::Mine => "Given to me",
            CloudDue::All => "All",
            CloudDue::Off => "None",
        }
    }
    pub fn icon(self) -> &'static str {
        match self {
            CloudDue::Mine => "user",
            CloudDue::All => "users",
            CloudDue::Off => "ban",
        }
    }
}

/// Which Windows notifications to show, and when not to.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct NotifyPrefs {
    /// Cards on this computer.
    pub due: bool,
    pub cloud_due: CloudDue,
    /// Someone gives one a card.
    pub given: bool,
    pub claude: bool,
    pub wip: bool,
    pub quiet: bool,
    pub quiet_from: Time,
    pub quiet_to: Time,
}

impl Default for NotifyPrefs {
    fn default() -> Self {
        NotifyPrefs { due: true, cloud_due: CloudDue::Mine, given: true, claude: true, wip: true, quiet: false, quiet_from: time(22, 0, 0, 0), quiet_to: time(8, 0, 0, 0) }
    }
}

impl NotifyPrefs {
    /// Whether `now` is within quiet hours, which may cross midnight.
    pub fn is_quiet(&self, now: Time) -> bool {
        let (from, to) = (self.quiet_from, self.quiet_to);
        self.quiet && if from <= to { from <= now && now < to } else { now >= from || now < to }
    }
}

/// Where a panel beside the board is. Its width is kept while it is folded.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PanelPrefs {
    pub right: bool,
    pub width: f32,
    pub folded: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    pub recent_colors: Vec<String>,
    pub animations: bool,
    pub mcp: McpPrefs,
    pub theme: ThemeName,
    /// `#rrggbb`; `None` uses the theme's accent.
    pub accent: Option<String>,
    /// 12, 13 or 15.
    pub text_size: u8,
    /// Where boards live; `None` is the prefs folder itself.
    pub data_folder: Option<PathBuf>,
    pub sounds: SoundPrefs,
    pub notify: NotifyPrefs,
    pub boards_panel: PanelPrefs,
    pub activity_panel: PanelPrefs,
    /// Docs fold the boards list, unless it was opened there.
    pub boards_open_in_docs: bool,
    /// An icon beside the clock; closing the window only hides it.
    pub tray: bool,
    /// The welcome was seen.
    pub welcomed: bool,
    /// Cloud was showing last.
    pub cloud: bool,
    /// Looks for new versions.
    pub updates: bool,
    /// Where the project of a board is on this computer, by the board's id.
    pub projects: std::collections::BTreeMap<String, PathBuf>,
    /// After how many days a board's last column archives its cards, by the board's id.
    pub tidy: std::collections::BTreeMap<String, u16>,
    /// The doc folders that are closed, by the board's id.
    pub shut: std::collections::BTreeMap<String, std::collections::BTreeSet<String>>,
}

impl Default for Prefs {
    fn default() -> Self {
        Prefs {
            recent_colors: Vec::new(),
            animations: true,
            mcp: McpPrefs::default(),
            theme: ThemeName::Midnight,
            accent: None,
            text_size: 13,
            data_folder: None,
            sounds: SoundPrefs::default(),
            notify: NotifyPrefs::default(),
            boards_panel: PanelPrefs { right: false, width: 200.0, folded: false },
            activity_panel: PanelPrefs { right: true, width: 340.0, folded: false },
            boards_open_in_docs: false,
            tray: false,
            welcomed: false,
            cloud: false,
            updates: true,
            projects: Default::default(),
            shut: Default::default(),
            tidy: Default::default(),
        }
    }
}

impl Prefs {
    /// Missing or unreadable prefs give the defaults.
    pub fn load(dir: &Path) -> Prefs {
        Self::try_load(dir).unwrap_or_default()
    }

    /// Defaults only when there's no prefs file yet; any other failure is an error, because
    /// Claude's access level and hidden boards must not silently fall back to defaults.
    pub fn try_load(dir: &Path) -> Result<Prefs, StorageError> {
        match load_json(&dir.join("prefs.json")) {
            Err(StorageError::NotFound(_)) => Ok(Prefs::default()),
            other => other,
        }
    }

    pub fn save(&self, dir: &Path) -> Result<(), StorageError> {
        save_json(&dir.join("prefs.json"), self)
    }

    /// Newest first, no repeats, at most 8.
    pub fn push_recent(&mut self, hex: &str) {
        self.recent_colors.retain(|c| c != hex);
        self.recent_colors.insert(0, hex.to_string());
        self.recent_colors.truncate(RECENT_MAX);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn old_prefs_load_with_defaults() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("prefs.json"), r#"{"recent_colors":[],"animations":true,"mcp":{"level":"read_only","hidden_boards":["b1"]}}"#).unwrap();
        let p = super::Prefs::try_load(d.path()).unwrap();
        assert_eq!(p.theme, super::ThemeName::Midnight);
        assert_eq!((p.accent, p.text_size, p.data_folder), (None, 13, None));
        assert_eq!(p.mcp.hidden_boards, ["b1"]);
        assert_eq!(p.mcp.level, super::Level::ReadOnly);
    }

    use super::*;

    #[test]
    fn prefs_missing_or_bad_is_default() {
        let d = tempfile::tempdir().unwrap();
        let p = Prefs::load(d.path());
        assert!(p.animations && p.recent_colors.is_empty());
        std::fs::write(d.path().join("prefs.json"), b"garbage").unwrap();
        assert!(Prefs::load(d.path()).animations);
    }

    #[test]
    fn prefs_round_trip() {
        let d = tempfile::tempdir().unwrap();
        let mut p = Prefs::load(d.path());
        p.push_recent("#123456");
        p.save(d.path()).unwrap();
        assert_eq!(Prefs::load(d.path()).recent_colors, ["#123456"]);
    }

    #[test]
    fn old_prefs_get_sounds_and_notifications() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("prefs.json"), r#"{"animations":false,"sounds":{"volume":20}}"#).unwrap();
        let p = Prefs::try_load(d.path()).unwrap();
        assert!(!p.animations && p.sounds.on && p.sounds.claude.on && p.notify.due && !p.notify.quiet);
        assert_eq!(p.sounds.volume, 20);
        assert_eq!(Prefs::default().sounds.volume, 50);
    }

    #[test]
    fn quiet_hours_cross_midnight() {
        use jiff::civil::time;
        let mut n = NotifyPrefs { quiet: true, ..Default::default() }; // 22:00–08:00
        assert!(n.is_quiet(time(23, 0, 0, 0)) && n.is_quiet(time(0, 0, 0, 0)) && n.is_quiet(time(7, 59, 0, 0)));
        assert!(!n.is_quiet(time(8, 0, 0, 0)) && !n.is_quiet(time(21, 59, 0, 0)));
        (n.quiet_from, n.quiet_to) = (time(12, 0, 0, 0), time(13, 0, 0, 0));
        assert!(n.is_quiet(time(12, 30, 0, 0)) && !n.is_quiet(time(23, 0, 0, 0)));
        n.quiet_to = n.quiet_from; // an empty range is never quiet
        assert!(!n.is_quiet(time(12, 0, 0, 0)));
        n = NotifyPrefs::default();
        assert!(!n.is_quiet(time(23, 0, 0, 0)), "off");
    }

    #[test]
    fn recents_dedupe_and_cap() {
        let mut p = Prefs::default();
        for i in 0..10 {
            p.push_recent(&format!("#00000{i}"));
        }
        p.push_recent("#000003");
        assert_eq!(p.recent_colors.len(), 8);
        assert_eq!(p.recent_colors[0], "#000003");
        assert_eq!(p.recent_colors.iter().filter(|c| *c == "#000003").count(), 1);
    }
}
