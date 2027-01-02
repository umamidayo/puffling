//! Reading and writing a shared board's files, so that a stop at any moment loses nothing.
//!
//! The order for a change: say in `state` that files are being written, then what's known (`heard`, `confirmed`,
//! `pending`), then what's shown, then say that it's done.
use super::board::{Loaded, Waiting};
use super::{Cloud, What, io};
use crate::ids::new_id;
use crate::model::{ArchivedCard, Board, Layout};
use crate::ops::BoardCtx;
use crate::ops::docs::{doc_path, sanitize_title};
use crate::shelf::Memory;
use crate::storage::{StorageError, atomic_write, load_json, save_json};
use crate::store::StoreError;
use crate::sync::change::{Change, Stage};
use crate::sync::mirror::Mirror;
use crate::sync::referee::Numbered;
use crate::sync::space::Space;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};

/// At the end of `state` while files are being written.
const WRITING: &str = " writing";
/// After so many changes the confirmed board is written again, so that loading stays quick.
const SNAPSHOT: u64 = 100;

/// The board as the server had it at `seq`.
#[derive(Deserialize)]
struct Snapshot {
    seq: u64,
    last: Option<String>,
    space: Space,
}

#[derive(Serialize)]
struct SnapshotRef<'a> {
    seq: u64,
    last: &'a Option<String>,
    space: &'a Space,
}

fn empty(id: &str) -> Space {
    let board = Board { id: id.into(), name: String::new(), icon: None, color: None, settings: Default::default(), layout: Layout::default(), looks: Default::default(), columns: Vec::new() };
    Space::new(BoardCtx { board, archive: Vec::new(), docs_dir: PathBuf::new() }, Memory::default())
}

/// The lines of a file that only grows. One that was cut off in the middle is taken away, or the next one would be lost
/// with it.
pub(super) fn lines<T: DeserializeOwned>(path: &Path) -> Result<Vec<T>, StoreError> {
    let text = match fs::read(path) {
        Ok(t) => t,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(io(e)),
    };
    let end = text.iter().rposition(|b| *b == b'\n').map_or(0, |i| i + 1);
    if end < text.len() {
        fs::OpenOptions::new().write(true).open(path).and_then(|f| f.set_len(end as u64)).map_err(io)?;
    }
    Ok(text[..end].split(|b| *b == b'\n').filter_map(|l| serde_json::from_slice(l).ok()).collect())
}

pub(super) fn to_lines<'a, T: Serialize + 'a>(all: impl IntoIterator<Item = &'a T>) -> Result<Vec<u8>, StoreError> {
    let mut out = Vec::new();
    for one in all {
        serde_json::to_writer(&mut out, one).map_err(|e| io(e.into()))?;
        out.push(b'\n');
    }
    Ok(out)
}

/// `name`, or with " (2)", " (3)"… before its ending, as a new file in `dir`.
pub fn free_file(dir: &Path, name: &str) -> std::io::Result<PathBuf> {
    fs::create_dir_all(dir)?;
    let name = sanitize_title(name);
    let (stem, ext) = name.rsplit_once('.').unwrap_or((&name, "txt"));
    let mut n = 1;
    loop {
        let path = dir.join(if n == 1 { format!("{stem}.{ext}") } else { format!("{stem} ({n}).{ext}") });
        match fs::File::create_new(&path) {
            Ok(_) => return Ok(path),
            Err(e) if e.kind() == ErrorKind::AlreadyExists => n += 1,
            Err(e) => return Err(e),
        }
    }
}

impl Cloud {
    fn step(&self) -> Result<(), StoreError> {
        #[cfg(test)]
        if self.stop.fetch_sub(1, std::sync::atomic::Ordering::Relaxed) <= 0 {
            return Err(io(std::io::Error::other("stopped")));
        }
        Ok(())
    }

    fn write(&self, path: &Path, bytes: &[u8]) -> Result<(), StoreError> {
        self.step()?;
        Ok(atomic_write(path, bytes)?)
    }

    fn append(&self, path: &Path, bytes: &[u8]) -> Result<(), StoreError> {
        self.step()?;
        let mut f = fs::OpenOptions::new().create(true).append(true).open(path).map_err(io)?;
        f.write_all(bytes).and_then(|()| f.sync_data()).map_err(io)
    }

    fn state(&self, board: &str, state: &str) -> Result<(), StoreError> {
        self.step()?;
        fs::write(self.sync_dir(board).join("state"), state).map_err(io)
    }

    /// The board, out of memory if the disk is still as it was left. The caller has its lock, and puts it back.
    pub(super) fn load(&self, board: &str, me: &str) -> Result<Loaded, StoreError> {
        let sync = self.sync_dir(board);
        let state = fs::read_to_string(sync.join("state")).unwrap_or_default();
        let had = self.map().remove(board);
        let first = had.is_none();
        if let Some(l) = had.filter(|l| l.rev == state && l.mirror.who() == me) {
            return Ok(l);
        }
        let found = match load_json(&sync.join("confirmed.json")) {
            Err(StorageError::NotFound(_)) => Snapshot { seq: 0, last: None, space: empty(board) },
            other => other?,
        };
        let Snapshot { seq, last, mut space } = found;
        let news: Vec<Numbered> = lines(&sync.join("heard.jsonl"))?;
        let waiting: Vec<Waiting> = lines(&sync.join("pending.jsonl"))?;
        space.ctx.board.layout = load_json::<Board>(&self.board_dir(board).join("board.json")).map_or(Layout::default(), |b| b.layout);
        let mirror = Mirror::open(me, space, seq, Vec::new());
        let mut l = Loaded { mirror, last, lines: Default::default(), heard: Vec::new(), new: 0, snapshot: seq, whole: false, rev: state.clone() };
        let (old, newer): (Vec<_>, Vec<_>) = news.into_iter().partition(|n| n.seq <= seq);
        for n in old {
            l.heard.push(n.entry.id.clone());
            l.mirror.log.insert(n.entry.id.clone(), n);
        }
        // There's a gap only if the file was damaged; the server then sends what's missing.
        let _ = l.hear(&newer);
        l.new = 0;
        // A change whose number was written down before it was taken off the list.
        let (mut pending, seq) = (Vec::new(), l.mirror.seq);
        for mut w in waiting {
            // The program stopped after it wrote down that this came back, and before it said so here.
            if matches!(w.change.stage, Stage::Waiting | Stage::Sent) && l.mirror.log.get(&w.change.id).is_some_and(|n| n.seq > 0) {
                w.change.stage = Stage::Heard;
            }
            if !matches!(w.change.stage, Stage::Answered(n) if n <= seq) {
                l.lines.insert(w.change.id.clone(), w.line);
                pending.push(w.change);
            }
        }
        l.mirror.wait(pending);
        let ours = state.is_empty() || state.ends_with(WRITING);
        if self.arrived(board) && (first || ours) {
            self.check(board, &l.mirror.shown, ours)?;
            if ours {
                l.rev = new_id();
                self.state(board, &l.rev)?;
            }
        }
        Ok(l)
    }

    /// Makes the files what's shown. `ours`: the program stopped while it wrote them, so a difference is its own.
    /// shortcut: an edit from outside at the moment of a crash is lost; compare with both versions once that happens.
    fn check(&self, board: &str, shown: &Space, ours: bool) -> Result<(), StoreError> {
        let dir = self.board_dir(board);
        let (docs, b, a) = (dir.join("docs"), dir.join("board.json"), dir.join("archive.json"));
        let keep = |path: &Path, name: &str| if ours || !path.exists() { Ok(()) } else { self.put_aside(path, board, name) };
        if load_json::<Vec<ArchivedCard>>(&a).unwrap_or_default() != shown.ctx.archive {
            keep(&a, &format!("{} (archive).json", shown.ctx.board.name))?;
            save_json(&a, &shown.ctx.archive)?;
        }
        if load_json::<Board>(&b).ok().as_ref() != Some(&shown.ctx.board) {
            keep(&b, &format!("{} (board).json", shown.ctx.board.name))?;
            save_json(&b, &shown.ctx.board)?;
        }
        let mut fine = HashSet::new();
        for path in fs::read_dir(&docs).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("md"))) {
            let title = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
            if shown.shelf.pages.get(&title).is_some_and(|t| fs::read(&path).is_ok_and(|now| now == t.as_bytes())) {
                fine.insert(title);
                continue;
            }
            keep(&path, &format!("{title}.md"))?;
            fs::remove_file(&path).map_err(io)?;
        }
        for (title, text) in shown.shelf.pages.iter().filter(|(t, _)| !fine.contains(*t)) {
            atomic_write(&doc_path(&docs, title), text.as_bytes())?;
        }
        Ok(())
    }

    /// Keeps a copy of a file that isn't as this program left it and that it's about to write over or remove.
    fn put_aside(&self, path: &Path, board: &str, name: &str) -> Result<(), StoreError> {
        let to = free_file(&self.aside, name).map_err(io)?;
        fs::copy(path, &to).map_err(io)?;
        self.tell(Some(board), What::MovedAside { name: name.into(), to })
    }

    /// Writes what differs from before: `shown`, and the changes that `waited`.
    pub(super) fn save(&self, board: &str, l: &mut Loaded, shown: &Space, waited: &[(String, Stage)]) -> Result<(), StoreError> {
        let sync = self.sync_dir(board);
        let waits = l.waits();
        if waits == waited && l.new == 0 && !l.whole && l.mirror.shown == *shown {
            return Ok(());
        }
        let rev = new_id();
        self.state(board, &format!("{rev}{WRITING}"))?;
        // Normally changes come onto the board before they leave the list of those that wait, so a stop in between loses
        // none. With a whole new board it's the other way round: changes can go back to that list.
        if l.whole {
            self.save_waiting(board, l, &waits, waited)?;
        }
        let log = &l.mirror.log;
        let heard = |from: usize| to_lines(l.heard[from..].iter().filter_map(|id| log.get(id)));
        if l.whole {
            self.write(&sync.join("heard.jsonl"), &heard(0)?)?;
        } else if l.new > 0 {
            self.append(&sync.join("heard.jsonl"), &heard(l.heard.len() - l.new)?)?;
        }
        let whole = std::mem::take(&mut l.whole);
        if whole || l.mirror.seq >= l.snapshot + SNAPSHOT {
            let snapshot = SnapshotRef { seq: l.mirror.seq, last: &l.last, space: &l.mirror.confirmed };
            self.write(&sync.join("confirmed.json"), &serde_json::to_vec(&snapshot).map_err(|e| io(e.into()))?)?;
            l.snapshot = l.mirror.seq;
        }
        l.new = 0;
        if !whole {
            self.save_waiting(board, l, &waits, waited)?;
        }
        self.show(board, shown, &l.mirror.shown)?;
        self.state(board, &rev)?;
        l.rev = rev;
        Ok(())
    }

    fn save_waiting(&self, board: &str, l: &mut Loaded, waits: &[(String, Stage)], waited: &[(String, Stage)]) -> Result<(), StoreError> {
        if waits == waited {
            return Ok(());
        }
        l.lines.retain(|id, _| waits.iter().any(|(w, _)| w == id));
        let wait = |c: &Change| Waiting { change: c.clone(), line: l.lines.get(&c.id).cloned().unwrap_or_default() };
        let path = self.sync_dir(board).join("pending.jsonl");
        if waits.len() == waited.len() + 1 && waits.starts_with(waited) {
            return self.append(&path, &to_lines(l.mirror.pending.last().map(wait).as_ref())?);
        }
        self.write(&path, &to_lines(&l.mirror.pending.iter().map(wait).collect::<Vec<_>>())?)
    }

    fn show(&self, board: &str, old: &Space, new: &Space) -> Result<(), StoreError> {
        let dir = self.board_dir(board);
        // Archive first, as in a local folder: a card is in both files rather than in neither.
        if old.ctx.archive != new.ctx.archive {
            let path = dir.join("archive.json");
            if path.exists() && load_json::<Vec<ArchivedCard>>(&path).ok().as_ref() != Some(&old.ctx.archive) {
                self.put_aside(&path, board, &format!("{} (archive).json", old.ctx.board.name))?;
            }
            self.step()?;
            save_json(&path, &new.ctx.archive)?;
        }
        if old.ctx.board != new.ctx.board {
            let path = dir.join("board.json");
            if path.exists() && load_json::<Board>(&path).ok().as_ref() != Some(&old.ctx.board) {
                self.put_aside(&path, board, &format!("{} (board).json", old.ctx.board.name))?;
            }
            self.step()?;
            save_json(&path, &new.ctx.board)?;
        }
        let docs = dir.join("docs");
        // Old names go before new ones come: on Windows “plan” and “Plan” are one file.
        for (title, text) in old.shelf.pages.iter().filter(|(t, _)| !new.shelf.pages.contains_key(*t)) {
            let path = doc_path(&docs, title);
            self.keep_edited(&path, board, title, Some(text))?;
            self.step()?;
            fs::remove_file(&path).or_else(|e| if e.kind() == ErrorKind::NotFound { Ok(()) } else { Err(io(e)) })?;
        }
        for (title, text) in &new.shelf.pages {
            let was = old.shelf.pages.get(title);
            if was != Some(text) {
                let path = doc_path(&docs, title);
                self.keep_edited(&path, board, title, was)?;
                self.write(&path, text.as_bytes())?;
            }
        }
        Ok(())
    }

    fn keep_edited(&self, path: &Path, board: &str, title: &str, was: Option<&String>) -> Result<(), StoreError> {
        match fs::read(path) {
            Ok(now) if was.is_none_or(|t| t.as_bytes() != now) => self.put_aside(path, board, &format!("{title}.md")),
            _ => Ok(()),
        }
    }
}
