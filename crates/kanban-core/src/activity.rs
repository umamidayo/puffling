//! Append-only activity log: one JSON object per line, each with the op and its inverse.
use crate::model::Author;
use crate::ops::Op;
use crate::storage::{StorageError, atomic_write};
use jiff::{SignedDuration, Timestamp};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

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
    /// What the AI app that did it calls itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ai: Option<String>,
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

/// A log that was read, to go on from there: a busy one is asked for after every change.
#[derive(Default)]
pub struct Followed {
    path: PathBuf,
    /// How far it was read, and the bytes just before that: a log that was trimmed differs there.
    at: u64,
    last: Vec<u8>,
    entries: Vec<ActivityEntry>,
}

impl Followed {
    /// Like [`read`], of only what was added since the last time.
    pub fn read(&mut self, path: &Path) -> Result<Vec<ActivityEntry>, StorageError> {
        let mut file = match std::fs::File::open(path) {
            Ok(f) => f,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(e.into()),
        };
        let from = self.at - self.last.len() as u64;
        let mut bytes = Vec::new();
        file.seek(SeekFrom::Start(from))?;
        if self.path == path {
            file.read_to_end(&mut bytes)?;
        }
        if self.path != path || !bytes.starts_with(&self.last) {
            *self = Followed { path: path.into(), ..Default::default() };
            bytes.clear();
            file.seek(SeekFrom::Start(0))?;
            file.read_to_end(&mut bytes)?;
        }
        let new = &bytes[self.last.len()..];
        // A line without its end may still be being written.
        let whole = new.iter().rposition(|b| *b == b'\n').map_or(0, |n| n + 1);
        self.entries.extend(new[..whole].split(|b| *b == b'\n').filter_map(|l| serde_json::from_slice(l).ok()));
        self.at += whole as u64;
        let read = self.last.len() + whole;
        self.last = bytes[read.saturating_sub(256)..read].to_vec();
        // The last line may lack its end for good, after an edit by hand.
        let rest = serde_json::from_slice(&bytes[read..]).ok();
        Ok(self.entries.iter().cloned().chain(rest).collect())
    }
}

/// A line of the log with only what a page edit changed, if it still has the whole page.
fn shorter(line: &str) -> Option<String> {
    if !line.contains("\"write_doc\"") {
        return None;
    }
    let mut e: ActivityEntry = serde_json::from_str(line).ok()?;
    let (op, back) = crate::ops::lines::compact(&e.op, e.inverse.as_ref())?;
    (e.op, e.inverse) = (op, Some(back));
    serde_json::to_string(&e).ok()
}

/// Shortens page edits from before only their lines were kept, and drops entries that are both older than 90 days and outside the newest 5,000. Returns how many were dropped.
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
    let mut shortened = false;
    let kept: Vec<std::borrow::Cow<str>> = kept.into_iter().map(|l| shorter(l).map_or(l.into(), |s| { shortened = true; s.into() })).collect();
    if removed > 0 || shortened {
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
            kind: "remove_card".into(), op: Op::RemoveCard { card_id: "a".into() }, inverse: None, undoes: None, ai: None,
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

    fn page(n: usize, old: &str, new: &str) -> ActivityEntry {
        let write = |t: &str| Op::WriteDoc { title: "P".into(), text: Some(t.into()) };
        ActivityEntry {
            id: format!("e{n}"), at: jiff::Timestamp::now(), by: Author::User, who: None, ai: None, write_id: "w".into(), text: "Edited doc P".into(),
            card_id: None, kind: "write_doc".into(), op: write(new), inverse: Some(write(old)), undoes: None,
        }
    }

    #[test]
    fn old_page_edits_are_shortened() {
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("activity.jsonl");
        let old: String = (0..300).map(|i| format!("row {i}\n")).collect();
        let new = old.replace("row 9\n", "row nine\n");
        append(&path, &page(0, &old, &new)).unwrap();
        let before = std::fs::metadata(&path).unwrap().len();
        trim(&path, jiff::Timestamp::now()).unwrap();
        assert!(std::fs::metadata(&path).unwrap().len() * 10 < before);
        let e = read(&path).unwrap().remove(0);
        let (Op::PatchDoc { lines, .. }, Some(Op::PatchDoc { lines: back, .. })) = (&e.op, &e.inverse) else { panic!("{e:?}") };
        assert_eq!(crate::ops::lines::patched(&old, lines), Some(new.clone()));
        assert_eq!(crate::ops::lines::patched(&new, back), Some(old));
    }

    #[test]
    fn a_followed_log_says_what_a_whole_read_says() {
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("activity.jsonl");
        let mut f = Followed::default();
        let same = |f: &mut Followed| {
            let ids = |l: Vec<ActivityEntry>| l.into_iter().map(|e| e.id).collect::<Vec<_>>();
            let (a, b) = (ids(f.read(&path).unwrap()), ids(read(&path).unwrap()));
            assert_eq!(a, b);
            a.len()
        };
        assert_eq!(same(&mut f), 0);
        for n in 0..5 {
            append(&path, &page(n, "a\n", "b\n")).unwrap();
            assert_eq!(same(&mut f), n + 1);
        }
        assert_eq!(same(&mut f), 5, "nothing new");
        // A line that's only half there, then finished.
        let whole = std::fs::read(&path).unwrap();
        let line = serde_json::to_string(&page(9, "a\n", "b\n")).unwrap();
        std::fs::write(&path, [&whole[..], &line.as_bytes()[..40]].concat()).unwrap();
        assert_eq!(same(&mut f), 5);
        std::fs::write(&path, [&whole[..], line.as_bytes()].concat()).unwrap();
        assert_eq!(same(&mut f), 6);
        // Rewritten, shorter and longer.
        std::fs::write(&path, format!("{line}\n")).unwrap();
        assert_eq!(same(&mut f), 1);
        std::fs::write(&path, whole).unwrap();
        assert_eq!(same(&mut f), 5);
        std::fs::remove_file(&path).unwrap();
        assert_eq!(same(&mut f), 0);
    }
}
