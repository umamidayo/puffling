//! Setting up Claude Desktop: find its config files and add `mcpServers.kanban` without touching anything else.
use kanban_core::storage::atomic_write;
use serde_json::{Map, Value, json};
use std::path::{Path, PathBuf};

const FILE: &str = "claude_desktop_config.json";

#[derive(Debug, PartialEq, thiserror::Error)]
pub enum MergeError {
    #[error("Claude Desktop's config file isn't valid JSON ({0}), so it was left alone. Add the snippet by hand.")]
    InvalidJson(String),
    #[error("Claude Desktop's config file has an unexpected shape (mcpServers isn't an object), so it was left alone.")]
    NotAnObject,
    #[error("Couldn't write Claude Desktop's config: {0}")]
    Io(String),
}

pub fn server_entry(exe: &Path) -> Value {
    json!({"command": exe, "args": ["mcp"]})
}

/// `{"mcpServers": {"kanban": …}}`, for pasting by hand.
pub fn snippet(exe: &Path) -> String {
    serde_json::to_string_pretty(&json!({"mcpServers": {"kanban": server_entry(exe)}})).unwrap_or_default()
}

/// The config with only `mcpServers.kanban` added or replaced. Key order is kept; comments and
/// custom spacing are not (JSON with comments doesn't parse, so it's refused rather than rewritten).
pub fn merge(existing: Option<&str>, exe: &Path) -> Result<String, MergeError> {
    let mut root = match existing.map(str::trim).filter(|t| !t.is_empty()) {
        None => Value::Object(Map::new()),
        Some(t) => serde_json::from_str(t).map_err(|e| MergeError::InvalidJson(e.to_string()))?,
    };
    let obj = root.as_object_mut().ok_or(MergeError::NotAnObject)?;
    let servers = obj.entry("mcpServers").or_insert_with(|| Value::Object(Map::new()));
    servers.as_object_mut().ok_or(MergeError::NotAnObject)?.insert("kanban".into(), server_entry(exe));
    let mut out = serde_json::to_string_pretty(&root).map_err(|e| MergeError::Io(e.to_string()))?;
    out.push('\n');
    Ok(out)
}

/// Config paths for each Claude Desktop install found: the standard one under `%APPDATA%\Claude`
/// and the Microsoft Store ones under `%LOCALAPPDATA%\Packages\Claude_*`.
pub fn desktop_configs(appdata: &Path, localappdata: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    if appdata.join("Claude").is_dir() {
        found.push(appdata.join("Claude").join(FILE));
    }
    if let Ok(entries) = std::fs::read_dir(localappdata.join("Packages")) {
        let mut store: Vec<PathBuf> = entries
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().starts_with("Claude_"))
            .map(|e| e.path().join("LocalCache").join("Roaming").join("Claude"))
            .filter(|p| p.is_dir())
            .map(|p| p.join(FILE))
            .collect();
        store.sort();
        found.extend(store);
    }
    found
}

/// Merge into `config`: back up the old file to `.bak`, then write atomically. Nothing is written
/// (not even the backup) when the merge is refused.
pub fn install(config: &Path, exe: &Path) -> Result<(), MergeError> {
    let io = |e: std::io::Error| MergeError::Io(e.to_string());
    let existing = match std::fs::read_to_string(config) {
        Ok(t) => Some(t),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(io(e)),
    };
    let merged = merge(existing.as_deref(), exe)?;
    if existing.is_some() {
        std::fs::copy(config, config.with_file_name(format!("{FILE}.bak"))).map_err(io)?;
    }
    atomic_write(config, merged.as_bytes()).map_err(|e| MergeError::Io(e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn exe() -> &'static Path {
        Path::new(r"C:\Program Files\Kanban\kanban.exe")
    }
    fn parse(s: &str) -> Value {
        serde_json::from_str(s).unwrap()
    }

    #[test]
    fn missing_file_creates_servers() {
        let v = parse(&merge(None, exe()).unwrap());
        assert_eq!(v["mcpServers"]["kanban"], json!({"command": exe(), "args": ["mcp"]}));
    }

    #[test]
    fn empty_file_creates_servers() {
        let out = merge(Some("  \n"), exe()).unwrap();
        assert!(out.ends_with('\n'));
        assert_eq!(parse(&out)["mcpServers"]["kanban"]["args"], json!(["mcp"]));
    }

    #[test]
    fn other_servers_kept() {
        let input = r#"{"theme":"dark","mcpServers":{"git":{"command":"git-mcp","args":[]}},"zeta":1}"#;
        let out = merge(Some(input), exe()).unwrap();
        let v = parse(&out);
        assert_eq!(v["mcpServers"]["git"]["command"], "git-mcp");
        let keys: Vec<&String> = v.as_object().unwrap().keys().collect();
        assert_eq!(keys, ["theme", "mcpServers", "zeta"], "key order kept");
        let servers: Vec<&String> = v["mcpServers"].as_object().unwrap().keys().collect();
        assert_eq!(servers, ["git", "kanban"]);
    }

    #[test]
    fn existing_kanban_replaced() {
        let input = r#"{"mcpServers":{"kanban":{"command":"old.exe","args":["x"],"env":{"A":"1"}}}}"#;
        let v = parse(&merge(Some(input), exe()).unwrap());
        assert_eq!(v["mcpServers"]["kanban"], json!({"command": exe(), "args": ["mcp"]}));
    }

    #[test]
    fn non_object_servers_refused() {
        assert_eq!(merge(Some(r#"{"mcpServers":[]}"#), exe()), Err(MergeError::NotAnObject));
        assert_eq!(merge(Some("[1,2]"), exe()), Err(MergeError::NotAnObject));
    }

    #[test]
    fn invalid_json_refused_untouched() {
        let d = tempfile::tempdir().unwrap();
        let cfg = d.path().join("claude_desktop_config.json");
        let bytes = b"{ // my servers\n \"mcpServers\": {} }";
        std::fs::write(&cfg, bytes).unwrap();
        assert!(matches!(install(&cfg, exe()), Err(MergeError::InvalidJson(_))));
        assert_eq!(std::fs::read(&cfg).unwrap(), bytes);
        assert!(!d.path().join("claude_desktop_config.json.bak").exists());
    }

    #[test]
    fn install_writes_backup() {
        let d = tempfile::tempdir().unwrap();
        let cfg = d.path().join("claude_desktop_config.json");
        let old = r#"{"mcpServers":{"git":{"command":"g"}}}"#;
        std::fs::write(&cfg, old).unwrap();
        install(&cfg, exe()).unwrap();
        assert_eq!(std::fs::read_to_string(d.path().join("claude_desktop_config.json.bak")).unwrap(), old);
        assert_eq!(parse(&std::fs::read_to_string(&cfg).unwrap())["mcpServers"]["kanban"]["args"], json!(["mcp"]));
        let fresh = d.path().join("new").join("claude_desktop_config.json");
        std::fs::create_dir(d.path().join("new")).unwrap();
        install(&fresh, exe()).unwrap();
        assert!(fresh.exists() && !d.path().join("new/claude_desktop_config.json.bak").exists());
    }

    #[test]
    fn finds_both_installs() {
        let (app, local) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        assert!(desktop_configs(app.path(), local.path()).is_empty());
        std::fs::create_dir(app.path().join("Claude")).unwrap();
        let store = local.path().join("Packages/Claude_abc123/LocalCache/Roaming/Claude");
        std::fs::create_dir_all(&store).unwrap();
        std::fs::create_dir_all(local.path().join("Packages/Other_1/LocalCache/Roaming/Claude")).unwrap();
        let found = desktop_configs(app.path(), local.path());
        assert_eq!(found, [app.path().join("Claude/claude_desktop_config.json"), store.join("claude_desktop_config.json")]);
        assert!(snippet(exe()).contains("\"kanban\""));
    }
}
