//! Watches the data folder so changes from `kanban mcp` (or anything else) reach the open app.
use iced::Subscription;
use iced::futures::{SinkExt, StreamExt};
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum DiskEvent {
    /// Something in `boards/<id>/` changed.
    Board(String),
    Boards,
    Status,
    Prefs,
    /// Who's in the team.
    Team,
    /// The watcher missed events: treat everything as changed.
    All,
}

/// What a changed path means. Temp files, locks and backups are the store's own plumbing.
pub fn classify_path(data_dir: &Path, path: &Path) -> Option<DiskEvent> {
    let rel = path.strip_prefix(data_dir).ok()?;
    let name = rel.file_name()?.to_str()?;
    if [".tmp", ".lock", ".bak"].iter().any(|ext| name.ends_with(ext)) {
        return None;
    }
    let parts: Vec<&str> = rel.components().filter_map(|c| match c {
        Component::Normal(s) => s.to_str(),
        _ => None,
    }).collect();
    match parts.as_slice() {
        ["boards.json"] => Some(DiskEvent::Boards),
        ["mcp-status.json"] => Some(DiskEvent::Status),
        ["prefs.json"] => Some(DiskEvent::Prefs),
        ["cloud.json"] => Some(DiskEvent::Team),
        // Fetched thumbnails change nothing on a page.
        ["boards", _, "attachments", ".thumbs", ..] => None,
        // What's behind a shared board; what people see of it is beside that.
        ["boards", _, "sync", ..] => None,
        ["boards", id, _, ..] => Some(DiskEvent::Board(id.to_string())),
        _ => None,
    }
}

/// Changes under `dir`, collected for `wait` and deduplicated per batch. Event-driven: no polling.
pub fn subscription(dir: PathBuf, wait: Duration) -> Subscription<Vec<DiskEvent>> {
    Subscription::run_with((dir, wait), |(dir, wait)| {
        let (dir, wait) = (dir.clone(), *wait);
        iced::stream::channel(16, async move |mut out| {
            let (tx, mut rx) = iced::futures::channel::mpsc::unbounded();
            let debouncer = notify_debouncer_mini::new_debouncer(wait, move |r| {
                let _ = tx.unbounded_send(r);
            });
            let Ok(mut debouncer) = debouncer else { return };
            if debouncer.watcher().watch(&dir, notify::RecursiveMode::Recursive).is_err() {
                return;
            }
            while let Some(batch) = rx.next().await {
                let events = match batch {
                    Ok(notify_debouncer_mini::DebouncedEventBatch::Events(events)) => events,
                    Ok(_) => {
                        if out.send(vec![DiskEvent::All]).await.is_err() {
                            break;
                        }
                        continue;
                    }
                    Err(_) => continue,
                };
                let mut found: Vec<DiskEvent> = Vec::new();
                for e in events {
                    if let Some(d) = classify_path(&dir, &e.path)
                        && !found.contains(&d)
                    {
                        found.push(d);
                    }
                }
                if !found.is_empty() && out.send(found).await.is_err() {
                    break;
                }
            }
            drop(debouncer);
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn classify_paths() {
        let d = Path::new("C:/data");
        assert_eq!(classify_path(d, &d.join("boards/b1/board.json")), Some(DiskEvent::Board("b1".into())));
        assert_eq!(classify_path(d, &d.join("boards/b1/docs/x.md")), Some(DiskEvent::Board("b1".into())));
        assert_eq!(classify_path(d, &d.join("boards/b1/attachments/a.png")), Some(DiskEvent::Board("b1".into())));
        assert_eq!(classify_path(d, &d.join("boards/b1/attachments/.thumbs/x.jpg")), None);
        assert_eq!(classify_path(d, &d.join("boards/b1/board.json.tmp")), None);
        assert_eq!(classify_path(d, &d.join("boards/b1/sync/heard.jsonl")), None);
        assert_eq!(classify_path(d, &d.join("boards/b1/board.lock")), None);
        assert_eq!(classify_path(d, &d.join("boards/b1/board.json.bak")), None);
        assert_eq!(classify_path(d, &d.join("boards.json")), Some(DiskEvent::Boards));
        assert_eq!(classify_path(d, &d.join("mcp-status.json")), Some(DiskEvent::Status));
        assert_eq!(classify_path(d, &d.join("prefs.json")), Some(DiskEvent::Prefs));
        assert_eq!(classify_path(d, &d.join("icons/x.png")), None);
        assert_eq!(classify_path(d, Path::new("D:/elsewhere/boards.json")), None);
    }
}
