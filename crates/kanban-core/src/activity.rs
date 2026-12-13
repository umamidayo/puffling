//! Append-only activity log: one JSON object per line, each with the op and its inverse.
use crate::model::Author;
use crate::ops::Op;
use crate::storage::{StorageError, atomic_write};
use jiff::{SignedDuration, Timestamp};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::io::Write;
use std::path::Path;

fn none<T>() -> Option<T> {
    None
}

pub const KEEP_ENTRIES: usize = 5000;
pub const KEEP_DAYS: i64 = 90;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ActivityEntry<O = Op> {
    pub id: String,
    pub at: Timestamp,
    pub by: Author,
    /// The person's id, on a shared board.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub who: Option<String>,
    /// Which process wrote it (`Store::write_id`).
    pub write_id: String,
    pub text: String,
    #[serde(default)]
    pub card_id: Option<String>,
    /// The op's tag (`"move_card"`…) or `"undo"`.
    pub kind: String,
    pub op: O,
    #[serde(default = "none")]
    pub inverse: Option<O>,
    /// The entry this one undoes, if it's an undo.
    #[serde(default)]
    pub undoes: Option<String>,
}

pub fn append<O: Serialize>(path: &Path, entry: &ActivityEntry<O>) -> Result<(), StorageError> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut line = serde_json::to_vec(entry).map_err(std::io::Error::other)?;
    line.push(b'\n');
    std::fs::OpenOptions::new().create(true).append(true).open(path)?.write_all(&line)?;
    Ok(())
}

pub(crate) fn read_as<O: DeserializeOwned>(path: &Path) -> Result<Vec<ActivityEntry<O>>, StorageError> {
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e.into()),
    };
    // A damaged line (hand edit, crash mid-append) is skipped; the rest of the history stays usable.
    Ok(text.lines().filter_map(|l| serde_json::from_str(l).ok()).collect())
}

/// The entries after `last_id`; all of them when it's `None` or no longer in the log (trimmed).
pub fn entries_after<'a>(entries: &'a [ActivityEntry], last_id: Option<&str>) -> &'a [ActivityEntry] {
    match last_id.and_then(|id| entries.iter().position(|e| e.id == id)) {
        Some(i) => &entries[i + 1..],
        None => entries,
    }
}

/// A board's activity, oldest first. Lines that don't parse are skipped.
pub fn read(path: &Path) -> Result<Vec<ActivityEntry>, StorageError> {
    read_as(path)
}

/// Drop entries that are both older than 90 days and outside the newest 5,000. Returns how many were dropped.
pub fn trim(path: &Path, now: Timestamp) -> Result<usize, StorageError> {
    #[derive(Deserialize)]
    struct At {
        at: Timestamp,
    }
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(0),
        Err(e) => return Err(e.into()),
    };
    let lines: Vec<&str> = text.lines().collect();
    let cutoff = now - SignedDuration::from_hours(24 * KEEP_DAYS);
    let first_kept = lines.len().saturating_sub(KEEP_ENTRIES);
    let kept: Vec<&str> = lines
        .iter()
        .enumerate()
        .filter(|(i, l)| *i >= first_kept || serde_json::from_str::<At>(l).is_ok_and(|a| a.at >= cutoff))
        .map(|(_, l)| *l)
        .collect();
    let removed = lines.len() - kept.len();
    if removed > 0 {
        let mut out = kept.join("\n");
        out.push('\n');
        atomic_write(path, out.as_bytes())?;
    }
    Ok(removed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Author;
    use crate::ops::Op;
    use std::io::Write;

    fn entry_at(id: &str, at: jiff::Timestamp) -> ActivityEntry {
        ActivityEntry {
            id: id.into(), at, by: Author::User, who: None, write_id: "w".into(), text: "t".into(), card_id: None,
            kind: "remove_card".into(), op: Op::RemoveCard { card_id: "a".into() }, inverse: None, undoes: None,
        }
    }
    #[test]
    fn entries_after_unknown_id_returns_all() {
        let e: Vec<_> = ["a", "b"].iter().map(|i| sample_entry(i)).collect();
        assert_eq!(entries_after(&e, None).len(), 2);
        assert_eq!(entries_after(&e, Some("zz")).len(), 2);
    }

    #[test]
    fn entries_after_returns_tail() {
        let e: Vec<_> = ["a", "b", "c"].iter().map(|i| sample_entry(i)).collect();
        let tail = entries_after(&e, Some("b"));
        assert_eq!(tail.len(), 1);
        assert_eq!(tail[0].id, "c");
        assert!(entries_after(&e, Some("c")).is_empty());
    }

    fn sample_entry(id: &str) -> ActivityEntry {
        entry_at(id, jiff::Timestamp::now())
    }

    #[test]
    fn activity_skips_bad_lines() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("activity.jsonl");
        append(&p, &sample_entry("1")).unwrap();
        std::fs::OpenOptions::new().append(true).open(&p).unwrap().write_all(b"{garbage\n").unwrap();
        append(&p, &sample_entry("2")).unwrap();
        assert_eq!(read(&p).unwrap().iter().map(|e| &*e.id).collect::<Vec<_>>(), ["1", "2"]);
    }

    #[test]
    fn missing_log_reads_empty() {
        let d = tempfile::tempdir().unwrap();
        assert!(read(&d.path().join("activity.jsonl")).unwrap().is_empty());
    }

    #[test]
    fn trim_keeps_last_5000_or_90_days() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("activity.jsonl");
        let now = jiff::Timestamp::now();
        let old = now - jiff::SignedDuration::from_hours(24 * 100);
        let recent = now - jiff::SignedDuration::from_hours(24);
        for i in 0..6000 {
            append(&p, &entry_at(&i.to_string(), if i < 1000 { old } else { recent })).unwrap();
        }
        assert_eq!(trim(&p, now).unwrap(), 1000);
        let left = read(&p).unwrap();
        assert_eq!(left.len(), 5000);
        assert_eq!(left[0].id, "1000");

        let q = d.path().join("recent.jsonl");
        for i in 0..6000 {
            append(&q, &entry_at(&i.to_string(), recent)).unwrap();
        }
        assert_eq!(trim(&q, now).unwrap(), 0);
        assert_eq!(read(&q).unwrap().len(), 6000);
    }
}
