//! Where Kanban keeps its preferences and its data.
use std::ffi::OsString;
use std::path::{Path, PathBuf};

fn env_dir() -> Option<OsString> {
    std::env::var_os("KANBAN_DATA_DIR").filter(|d| !d.is_empty())
}

/// Where `prefs.json` lives: `KANBAN_DATA_DIR` if set (keeps test runs apart), else `%USERPROFILE%\\Kanban`.
/// Not AppData: when a Store app (like Claude) starts `kanban mcp`, Windows redirects its AppData
/// to a private copy the app never sees.
pub fn prefs_dir() -> PathBuf {
    match env_dir() {
        Some(dir) => PathBuf::from(dir),
        None => std::env::var_os("USERPROFILE").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(".")).join("Kanban"),
    }
}

/// The data folder: `env` if set, else the folder saved in the prefs if it exists, else `prefs_dir`.
/// The second value is a saved folder that wasn't found (the caller tells the user).
pub fn resolve_data_dir(env: Option<OsString>, prefs_dir: &Path) -> (PathBuf, Option<PathBuf>) {
    if let Some(dir) = env.filter(|d| !d.is_empty()) {
        return (PathBuf::from(dir), None);
    }
    match crate::prefs::Prefs::load(prefs_dir).data_folder {
        Some(f) if f.is_dir() => (f, None),
        Some(f) => (prefs_dir.to_path_buf(), Some(f)),
        None => (prefs_dir.to_path_buf(), None),
    }
}

pub fn data_dir() -> PathBuf {
    resolve_data_dir(env_dir(), &prefs_dir()).0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn data_dir_follows_prefs() {
        let p = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        let env = Some(std::ffi::OsString::from("C:\\tmp\\kb"));
        assert_eq!(resolve_data_dir(env, p.path()).0, PathBuf::from("C:\\tmp\\kb"));
        assert_eq!(resolve_data_dir(None, p.path()), (p.path().to_path_buf(), None));
        let mut prefs = crate::prefs::Prefs { data_folder: Some(other.path().to_path_buf()), ..Default::default() };
        prefs.save(p.path()).unwrap();
        assert_eq!(resolve_data_dir(None, p.path()), (other.path().to_path_buf(), None));
        let gone = other.path().join("gone");
        prefs.data_folder = Some(gone.clone());
        prefs.save(p.path()).unwrap();
        assert_eq!(resolve_data_dir(None, p.path()), (p.path().to_path_buf(), Some(gone)));
    }

    #[test]
    fn data_dir_honors_env() {
        // SAFETY: the only test in this binary that touches this variable.
        unsafe { std::env::set_var("KANBAN_DATA_DIR", "C:\\tmp\\kb") };
        assert_eq!(data_dir(), std::path::PathBuf::from("C:\\tmp\\kb"));
        unsafe { std::env::remove_var("KANBAN_DATA_DIR") };
        assert!(data_dir().ends_with("Kanban"));
        // Claude is a Store app: AppData writes by programs it starts are redirected to a private copy.
        let appdata = std::env::var_os("APPDATA").map(PathBuf::from).unwrap();
        assert!(!data_dir().starts_with(appdata), "{:?}", data_dir());
    }
}
