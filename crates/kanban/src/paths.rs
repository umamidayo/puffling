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
        None => home(),
    }
}

fn home() -> PathBuf {
    std::env::var_os("USERPROFILE").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(".")).join("Kanban")
}

/// The data folder: `env` if set, else the folder saved in the prefs if it exists, else `prefs_dir`.
/// The second value is a saved folder that wasn't found (the caller tells the user).
pub fn resolve_data_dir(env: Option<OsString>, prefs_dir: &Path) -> (PathBuf, Option<PathBuf>) {
    if let Some(dir) = env.filter(|d| !d.is_empty()) {
        return (PathBuf::from(dir), None);
    }
    match crate::prefs::Prefs::load(prefs_dir).data_folder {
        Some(f) if f.is_dir() && writable(&f).is_ok() => (f, None),
        Some(f) => (prefs_dir.to_path_buf(), Some(f)),
        None => (prefs_dir.to_path_buf(), None),
    }
}

/// Why `p` is a poor data folder (spec §6.4), if it is: synced folders and network drives.
/// shortcut: a mapped network drive letter (Z:) isn't detected, only `\\\\server` paths; GetDriveTypeW would catch it.
pub fn folder_warning(p: &Path) -> Option<&'static str> {
    let roots: Vec<PathBuf> = ["OneDrive", "OneDriveConsumer", "OneDriveCommercial"].iter().filter_map(std::env::var_os).map(PathBuf::from).collect();
    folder_warning_in(p, &roots)
}

pub fn folder_warning_in(p: &Path, onedrive_roots: &[PathBuf]) -> Option<&'static str> {
    let s = p.to_string_lossy().to_lowercase().replace('/', "\\");
    if s.starts_with("\\\\") {
        return Some("This is a network folder. Puffling can lose changes if the connection drops while it saves.");
    }
    let in_root = |r: &PathBuf| {
        let r = r.to_string_lossy().to_lowercase().replace('/', "\\");
        let r = r.trim_end_matches('\\');
        !r.is_empty() && (s == r || s.starts_with(&format!("{r}\\")))
    };
    if onedrive_roots.iter().any(in_root) {
        return Some("This folder is in OneDrive. Syncing can clash with Puffling's saves and leave conflict copies.");
    }
    if p.components().any(|c| c.as_os_str().to_string_lossy().eq_ignore_ascii_case("dropbox")) {
        return Some("This folder is in Dropbox. Syncing can clash with Puffling's saves and leave conflict copies.");
    }
    None
}

/// Creates `dir` if needed and checks a file can be written there.
pub fn writable(dir: &Path) -> std::io::Result<()> {
    let probe = dir.join(".kanban-write-test");
    std::fs::create_dir_all(dir)?;
    std::fs::write(&probe, b"")?;
    std::fs::remove_file(&probe)
}

/// Where the boards of one's team are: beside the preferences.
pub fn cloud_dir(prefs_dir: &Path) -> PathBuf {
    let mut name = prefs_dir.file_name().unwrap_or_default().to_os_string();
    name.push(" Cloud");
    prefs_dir.with_file_name(name)
}

/// Where files go that a cloud folder can't keep: to one's documents, or beside the preferences in a test run.
pub fn aside_dir(prefs_dir: &Path) -> PathBuf {
    match crate::setup::documents() {
        Ok(d) if prefs_dir == home() => d.join("Puffling"),
        _ => prefs_dir.join("Set aside"),
    }
}

pub fn data_dir() -> PathBuf {
    resolve_data_dir(env_dir(), &prefs_dir()).0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folder_warning_detects_synced_and_network() {
        let roots = [PathBuf::from("C:\\Users\\Me\\OneDrive")];
        assert!(folder_warning_in(Path::new("c:\\users\\me\\onedrive\\Kanban"), &roots).unwrap().contains("OneDrive"));
        assert!(folder_warning_in(Path::new("D:\\Dropbox\\work\\kb"), &roots).unwrap().contains("Dropbox"));
        assert!(folder_warning_in(Path::new("\\\\server\\share\\kb"), &roots).unwrap().contains("network"));
        assert_eq!(folder_warning_in(Path::new("C:\\Work\\kb"), &roots), None);
        assert_eq!(folder_warning_in(Path::new("C:\\Users\\Me\\OneDriveStuff"), &roots), None);
    }

    #[test]
    fn cloud_boards_are_beside_the_local_ones() {
        assert_eq!(cloud_dir(&home()), home().with_file_name("Kanban Cloud"));
        assert!(aside_dir(&home()).ends_with("Puffling"));
        assert_eq!(aside_dir(Path::new("C:/trial")), Path::new("C:/trial/Set aside"));
    }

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
