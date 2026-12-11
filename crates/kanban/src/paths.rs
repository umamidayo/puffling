//! Where Kanban keeps its data.
use std::path::PathBuf;

/// `KANBAN_DATA_DIR` if set, else `%USERPROFILE%\\Kanban`. Not AppData: when a Store app (like Claude)
/// starts `kanban mcp`, Windows redirects its AppData writes to a private copy the app never sees.
pub fn data_dir() -> PathBuf {
    match std::env::var_os("KANBAN_DATA_DIR") {
        Some(dir) if !dir.is_empty() => PathBuf::from(dir),
        _ => {
            let home = std::env::var_os("USERPROFILE").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
            home.join("Kanban")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
