//! App preferences, saved at `<prefs dir>/prefs.json` (see `paths::prefs_dir`), never in the data folder.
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
