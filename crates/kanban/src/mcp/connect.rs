//! Setting up AI apps: find their config files and add this app to `mcpServers` without touching anything else.
use kanban_core::storage::atomic_write;
use serde_json::{Map, Value, json};
use std::path::{Path, PathBuf};

/// What AI apps know this one by.
pub const NAME: &str = "puffling";
/// What it was called before it was Puffling.
const OLD_NAME: &str = "kanban";

/// The apps that can be set up with one click. They all keep their servers in the same shape.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Client {
    #[default]
    Claude,
    ClaudeCode,
    Cursor,
    /// GitHub Copilot, in VS Code and in the terminal.
    VsCode,
}

/// The folders apps keep their configs in.
#[derive(Debug, Clone, Default)]
pub struct Dirs {
    /// `%APPDATA%`
    pub roaming: PathBuf,
    /// `%LOCALAPPDATA%`
    pub local: PathBuf,
    /// `%USERPROFILE%`
    pub home: PathBuf,
}

impl Dirs {
    pub fn real() -> Dirs {
        let var = |k| std::env::var_os(k).map(PathBuf::from).unwrap_or_default();
        Dirs { roaming: var("APPDATA"), local: var("LOCALAPPDATA"), home: var("USERPROFILE") }
    }
}

impl Client {
    pub fn name(self) -> &'static str {
        match self {
            Client::Claude => "Claude Desktop",
            Client::ClaudeCode => "Claude Code",
            Client::Cursor => "Cursor",
            Client::VsCode => "VS Code",
        }
    }

    pub fn file(self) -> &'static str {
        match self {
            Client::Claude => "claude_desktop_config.json",
            // shortcut: not where CLAUDE_CONFIG_DIR points, read that if someone who sets it asks.
            Client::ClaudeCode => ".claude.json",
            Client::Cursor => ".cursor\\mcp.json",
            Client::VsCode => ".copilot\\mcp-config.json",
        }
    }

    /// The config file of each install found; none when the app isn't there.
    pub fn configs(self, d: &Dirs) -> Vec<PathBuf> {
        let found = match self {
            Client::Claude => return claude_configs(&d.roaming, &d.local),
            Client::ClaudeCode => d.home.join(self.file()).is_file() || d.home.join(".claude").is_dir(),
            Client::Cursor => d.home.join(".cursor").is_dir(),
            Client::VsCode => d.roaming.join("Code").is_dir() || d.home.join(".copilot").is_dir(),
        };
        found.then(|| d.home.join(self.file())).into_iter().collect()
    }

    fn entry(self, exe: &Path) -> Value {
        match self {
            // https://code.visualstudio.com/docs/agents/reference/mcp-configuration
            Client::VsCode => json!({"type": "stdio", "command": exe, "args": ["mcp"], "tools": ["*"]}),
            Client::ClaudeCode => json!({"type": "stdio", "command": exe, "args": ["mcp"]}),
            _ => json!({"command": exe, "args": ["mcp"]}),
        }
    }

    /// `{"mcpServers": {"puffling": …}}`, for pasting by hand.
    pub fn snippet(self, exe: &Path) -> String {
        serde_json::to_string_pretty(&json!({"mcpServers": {NAME: self.entry(exe)}})).unwrap_or_default()
    }
}

#[derive(Debug, PartialEq, thiserror::Error)]
pub enum MergeError {
    #[error("Its config file isn't valid JSON ({0}), so it was left alone. Add the snippet by hand.")]
    InvalidJson(String),
    #[error("Its config file has an unexpected shape (mcpServers isn't an object), so it was left alone.")]
    NotAnObject,
    #[error("Couldn't write its config file: {0}")]
    Io(String),
}

/// The config with only `mcpServers.puffling` added or replaced (and this app's entry under its old name gone). Key order is kept; comments and
/// custom spacing are not (JSON with comments doesn't parse, so it's refused rather than rewritten).
fn merge(existing: Option<&str>, client: Client, exe: &Path) -> Result<String, MergeError> {
    let mut root = match existing.map(str::trim).filter(|t| !t.is_empty()) {
        None => Value::Object(Map::new()),
        Some(t) => serde_json::from_str(t).map_err(|e| MergeError::InvalidJson(e.to_string()))?,
    };
    let obj = root.as_object_mut().ok_or(MergeError::NotAnObject)?;
    let servers = obj.entry("mcpServers").or_insert_with(|| Value::Object(Map::new()));
    let servers = servers.as_object_mut().ok_or(MergeError::NotAnObject)?;
    if servers.get(OLD_NAME).is_some_and(|s| s["args"] == json!(["mcp"]) && s["command"].as_str().is_some_and(|c| c.to_lowercase().ends_with("kanban.exe"))) {
        servers.shift_remove(OLD_NAME);
    }
    servers.insert(NAME.into(), client.entry(exe));
    let mut out = serde_json::to_string_pretty(&root).map_err(|e| MergeError::Io(e.to_string()))?;
    out.push('\n');
    Ok(out)
}

/// Config paths for each Claude Desktop install found: the standard one under `%APPDATA%\Claude`, and the Microsoft Store ones
/// under `%LOCALAPPDATA%\Packages\Claude_*` and, in newer versions, `%LOCALAPPDATA%\Claude-Data\claude_*`.
fn claude_configs(appdata: &Path, localappdata: &Path) -> Vec<PathBuf> {
    let (mut found, file) = (Vec::new(), Client::Claude.file());
    if appdata.join("Claude").is_dir() {
        found.push(appdata.join("Claude").join(file));
    }
    for (folder, inside) in [("Packages", "LocalCache/Roaming/Claude"), ("Claude-Data", "")] {
        let Ok(entries) = std::fs::read_dir(localappdata.join(folder)) else { continue };
        let mut store: Vec<PathBuf> = entries
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().to_lowercase().starts_with("claude_"))
            .map(|e| e.path().join(inside))
            .filter(|p| p.is_dir())
            .map(|p| p.join(file))
            .collect();
        store.sort();
        found.extend(store);
    }
    found
}

/// Merge into `config`: back up the old file to `.bak`, then write atomically. Nothing is written
/// (not even the backup) when the merge is refused.
pub fn install(config: &Path, client: Client, exe: &Path) -> Result<(), MergeError> {
    let io = |e: std::io::Error| MergeError::Io(e.to_string());
    let existing = match std::fs::read_to_string(config) {
        Ok(t) => Some(t),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(io(e)),
    };
    let merged = merge(existing.as_deref(), client, exe)?;
    if existing.is_some() {
        std::fs::copy(config, config.with_extension("json.bak")).map_err(io)?;
    } else if let Some(dir) = config.parent() {
        std::fs::create_dir_all(dir).map_err(io)?;
    }
    atomic_write(config, merged.as_bytes()).map_err(|e| MergeError::Io(e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn exe() -> &'static Path {
        Path::new(r"C:\Apps\Puffling\Puffling.exe")
    }
    fn parse(s: &str) -> Value {
        serde_json::from_str(s).unwrap()
    }

    #[test]
    fn missing_file_creates_servers() {
        let v = parse(&merge(None, Client::Claude, exe()).unwrap());
        assert_eq!(v["mcpServers"]["puffling"], json!({"command": exe(), "args": ["mcp"]}));
    }

    #[test]
    fn empty_file_creates_servers() {
        let out = merge(Some("  \n"), Client::Claude, exe()).unwrap();
        assert!(out.ends_with('\n'));
        assert_eq!(parse(&out)["mcpServers"]["puffling"]["args"], json!(["mcp"]));
    }

    #[test]
    fn other_servers_kept() {
        let input = r#"{"theme":"dark","mcpServers":{"git":{"command":"git-mcp","args":[]}},"zeta":1}"#;
        let out = merge(Some(input), Client::Claude, exe()).unwrap();
        let v = parse(&out);
        assert_eq!(v["mcpServers"]["git"]["command"], "git-mcp");
        let keys: Vec<&String> = v.as_object().unwrap().keys().collect();
        assert_eq!(keys, ["theme", "mcpServers", "zeta"], "key order kept");
        let servers: Vec<&String> = v["mcpServers"].as_object().unwrap().keys().collect();
        assert_eq!(servers, ["git", "puffling"]);
    }

    #[test]
    fn an_earlier_entry_is_replaced() {
        let input = r#"{"mcpServers":{"puffling":{"command":"old.exe","args":["x"],"env":{"A":"1"}},"kanban":{"command":"C:\\x\\kanban.exe","args":["mcp"]}}}"#;
        let v = parse(&merge(Some(input), Client::Claude, exe()).unwrap());
        assert_eq!(v["mcpServers"]["puffling"], json!({"command": exe(), "args": ["mcp"]}));
        assert!(v["mcpServers"].get("kanban").is_none(), "the same app under its old name goes");
        let theirs = r#"{"mcpServers":{"kanban":{"command":"npx","args":["some-other-kanban"]}}}"#;
        let v = parse(&merge(Some(theirs), Client::Claude, exe()).unwrap());
        assert_eq!(v["mcpServers"]["kanban"]["command"], "npx", "someone else's stays");
    }

    #[test]
    fn non_object_servers_refused() {
        assert_eq!(merge(Some(r#"{"mcpServers":[]}"#), Client::Claude, exe()), Err(MergeError::NotAnObject));
        assert_eq!(merge(Some("[1,2]"), Client::Claude, exe()), Err(MergeError::NotAnObject));
    }

    #[test]
    fn invalid_json_refused_untouched() {
        let d = tempfile::tempdir().unwrap();
        let cfg = d.path().join("claude_desktop_config.json");
        let bytes = b"{ // my servers\n \"mcpServers\": {} }";
        std::fs::write(&cfg, bytes).unwrap();
        assert!(matches!(install(&cfg, Client::Claude, exe()), Err(MergeError::InvalidJson(_))));
        assert_eq!(std::fs::read(&cfg).unwrap(), bytes);
        assert!(!d.path().join("claude_desktop_config.json.bak").exists());
    }

    #[test]
    fn install_writes_backup() {
        let d = tempfile::tempdir().unwrap();
        let cfg = d.path().join("claude_desktop_config.json");
        let old = r#"{"mcpServers":{"git":{"command":"g"}}}"#;
        std::fs::write(&cfg, old).unwrap();
        install(&cfg, Client::Claude, exe()).unwrap();
        assert_eq!(std::fs::read_to_string(d.path().join("claude_desktop_config.json.bak")).unwrap(), old);
        assert_eq!(parse(&std::fs::read_to_string(&cfg).unwrap())["mcpServers"]["puffling"]["args"], json!(["mcp"]));
        let fresh = d.path().join("new").join("claude_desktop_config.json");
        std::fs::create_dir(d.path().join("new")).unwrap();
        install(&fresh, Client::Claude, exe()).unwrap();
        assert!(fresh.exists() && !d.path().join("new/claude_desktop_config.json.bak").exists());
    }

    #[test]
    fn finds_both_installs() {
        let (app, local) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        assert!(claude_configs(app.path(), local.path()).is_empty());
        std::fs::create_dir(app.path().join("Claude")).unwrap();
        let store = local.path().join("Packages/Claude_abc123/LocalCache/Roaming/Claude");
        std::fs::create_dir_all(&store).unwrap();
        std::fs::create_dir_all(local.path().join("Packages/Other_1/LocalCache/Roaming/Claude")).unwrap();
        let newer = local.path().join("Claude-Data/claude_abc123");
        std::fs::create_dir_all(&newer).unwrap();
        let found = claude_configs(app.path(), local.path());
        assert_eq!(found, [app.path().join("Claude/claude_desktop_config.json"), store.join("claude_desktop_config.json"), newer.join("claude_desktop_config.json")]);
    }

    #[test]
    fn the_others_are_set_up_in_their_own_files() {
        let d = tempfile::tempdir().unwrap();
        let dirs = Dirs { roaming: d.path().join("roam"), local: d.path().join("local"), home: d.path().join("home") };
        assert!([Client::Claude, Client::ClaudeCode, Client::Cursor, Client::VsCode].iter().all(|c| c.configs(&dirs).is_empty()), "nothing installed");
        std::fs::create_dir_all(dirs.home.join(".cursor")).unwrap();
        std::fs::create_dir_all(dirs.home.join(".claude")).unwrap();
        std::fs::create_dir_all(dirs.roaming.join("Code")).unwrap();
        for (c, file) in [(Client::ClaudeCode, ".claude.json"), (Client::Cursor, ".cursor/mcp.json"), (Client::VsCode, ".copilot/mcp-config.json")] {
            let found = c.configs(&dirs);
            assert_eq!(found, [dirs.home.join(file)]);
            install(&found[0], c, exe()).unwrap();
            let v = parse(&std::fs::read_to_string(&found[0]).unwrap());
            assert_eq!(v, parse(&c.snippet(exe())), "{}", c.name());
            assert_eq!(v["mcpServers"]["puffling"].get("tools").is_some(), c == Client::VsCode);
        }
    }
}
