//! `mcp-status.json`: which Claude apps used the server lately. Written by `kanban mcp`, read by the app.
use jiff::{SignedDuration, Timestamp};
use kanban_core::storage::{StorageError, load_json, save_json};
use serde::{Deserialize, Serialize};
use std::path::Path;

const FILE: &str = "mcp-status.json";
const KEEP: usize = 10;
pub const RECENT: SignedDuration = SignedDuration::from_mins(15);

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct McpStatus {
    #[serde(default)]
    pub clients: Vec<ClientSeen>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ClientSeen {
    pub name: String,
    pub version: String,
    pub last_seen: Timestamp,
}

/// A missing or unreadable file is "nothing seen yet".
pub fn load(dir: &Path) -> McpStatus {
    load_json(&dir.join(FILE)).unwrap_or_default()
}

/// Note that `name` made a request at `now`. Newest first, one entry per client, at most 10.
/// shortcut: two servers writing at the same moment can drop one update; it's status only, so no lock.
pub fn record(dir: &Path, name: &str, version: &str, now: Timestamp) -> Result<(), StorageError> {
    let mut s = load(dir);
    s.clients.retain(|c| c.name != name);
    s.clients.push(ClientSeen { name: name.into(), version: version.into(), last_seen: now });
    s.clients.sort_by_key(|c| std::cmp::Reverse(c.last_seen));
    s.clients.truncate(KEEP);
    save_json(&dir.join(FILE), &s)
}

/// The most recent client seen within 15 minutes of `now`.
pub fn connected_recently(s: &McpStatus, now: Timestamp) -> Option<&ClientSeen> {
    s.clients.iter().filter(|c| now.duration_since(c.last_seen) <= RECENT).max_by_key(|c| c.last_seen)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn record_replaces_same_client_and_caps() {
        let d = tempfile::tempdir().unwrap();
        let t0 = Timestamp::now();
        record(d.path(), "claude-code", "1.0", t0).unwrap();
        record(d.path(), "claude-code", "1.1", t0 + SignedDuration::from_secs(5)).unwrap();
        let s = load(d.path());
        assert_eq!(s.clients.len(), 1);
        assert_eq!(s.clients[0].version, "1.1");
        for i in 0..12 {
            record(d.path(), &format!("app{i}"), "1", t0 + SignedDuration::from_secs(10 + i)).unwrap();
        }
        let s = load(d.path());
        assert_eq!(s.clients.len(), 10);
        assert_eq!(s.clients[0].name, "app11", "newest first");
    }

    #[test]
    fn connected_recently_uses_15_minutes() {
        let d = tempfile::tempdir().unwrap();
        let now = Timestamp::now();
        assert!(connected_recently(&load(d.path()), now).is_none());
        record(d.path(), "claude-ai", "1", now - SignedDuration::from_mins(14)).unwrap();
        assert_eq!(connected_recently(&load(d.path()), now).unwrap().name, "claude-ai");
        assert!(connected_recently(&load(d.path()), now + SignedDuration::from_mins(2)).is_none());
        std::fs::write(d.path().join("mcp-status.json"), b"junk").unwrap();
        assert!(load(d.path()).clients.is_empty());
    }
}
