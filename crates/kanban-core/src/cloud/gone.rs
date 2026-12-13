//! Boards that leave this computer, and how nothing that wasn't sent is lost with them.
use super::board::Waiting;
use super::files::{free_file, lines};
use super::{ACCOUNT, Cloud, What, io};
use crate::ids::is_safe;
use crate::ops::Op;
use crate::storage::{Lock, load_json, save_json};
use crate::store::StoreError;
use crate::sync::change::Stage;
use jiff::{SignedDuration, Timestamp};
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

/// What waits for a deleted board is kept for so long, in case it comes back.
const KEEP: i64 = 30;

/// A deleted board, beside its `sync` folder.
#[derive(Serialize, Deserialize)]
pub(super) struct Gone {
    at: Timestamp,
    name: String,
    pub seq: u64,
    pub last: Option<String>,
}

/// Removes a file or a folder, if it's there.
fn remove(path: &Path) -> Result<(), StoreError> {
    let done = if path.is_dir() { fs::remove_dir_all(path) } else { fs::remove_file(path) };
    done.or_else(|e| if e.kind() == ErrorKind::NotFound { Ok(()) } else { Err(io(e)) })
}

impl Cloud {
    fn gone_dir(&self, board: &str) -> PathBuf {
        self.dir.join("gone").join(board)
    }

    pub(super) fn gone_boards(&self) -> Vec<(String, Gone)> {
        let dirs = fs::read_dir(self.dir.join("gone")).into_iter().flatten().flatten();
        let mut all: Vec<_> = dirs.filter_map(|d| Some((d.file_name().into_string().ok()?, load_json(&d.path().join("gone.json")).ok()?))).collect();
        all.retain(|(b, _)| is_safe(b) && self.gone_dir(b).join("sync").is_dir());
        all.sort_by(|a, b| a.0.cmp(&b.0));
        all
    }

    /// Takes a board away, and keeps what's needed if it comes back. Can be done again after a stop at any point.
    pub(super) fn leave(&self, board: &str, me: &str) -> Result<(), StoreError> {
        let dir = self.board_dir(board);
        if !dir.is_dir() {
            return Ok(());
        }
        let lock = Lock::acquire(&dir.join("board.lock"))?;
        if self.sync_dir(board).is_dir() {
            // Loading it afresh puts aside what was edited from outside.
            self.map().remove(board);
            let found = self.load(board, me).ok();
            self.map().remove(board);
            let gone = Gone {
                at: Timestamp::now(),
                name: found.as_ref().map(|l| l.mirror.shown.ctx.board.name.clone()).unwrap_or_default(),
                seq: found.as_ref().map_or(0, |l| l.mirror.seq),
                last: found.and_then(|l| l.last),
            };
            let to = self.gone_dir(board);
            remove(&to)?;
            fs::create_dir_all(&to).map_err(io)?;
            save_json(&to.join("gone.json"), &gone)?;
            fs::rename(self.sync_dir(board), to.join("sync")).map_err(io)?;
        }
        self.order(|order| order.retain(|b| b != board))?;
        for file in ["board.json", "board.json.bak", "archive.json", "archive.json.bak", "docs"] {
            remove(&dir.join(file))?;
        }
        drop(lock);
        // Another program may just be looking at the lock; an empty folder is in nobody's way.
        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }

    /// Brings a deleted board back as it was left. `false`: it wasn't deleted.
    pub(super) fn back(&self, board: &str, me: &str) -> Result<bool, StoreError> {
        let gone = self.gone_dir(board);
        if !gone.join("sync").is_dir() || self.sync_dir(board).is_dir() {
            return Ok(false);
        }
        fs::create_dir_all(self.board_dir(board)).map_err(io)?;
        // Without this the files are taken for ones that a stopped program didn't finish, and written.
        remove(&gone.join("sync").join("state"))?;
        fs::rename(gone.join("sync"), self.sync_dir(board)).map_err(io)?;
        remove(&gone)?;
        if self.arrived(board) && self.look(board, me, |_| ()).is_ok() {
            self.add(board)?;
        }
        Ok(true)
    }

    /// Starts over with a board that can't be read. What waits stays.
    pub(super) fn forget_confirmed(&self, board: &str) -> Result<(), StoreError> {
        let _lock = self.lock(board)?;
        self.map().remove(board);
        ["confirmed.json", "confirmed.json.bak", "heard.jsonl", "heard.jsonl.bak"].iter().try_for_each(|f| remove(&self.sync_dir(board).join(f)))
    }

    /// Lets go of boards that were deleted long ago.
    pub(super) fn forget_gone(&self, now: Timestamp) -> Result<(), StoreError> {
        let since = now - SignedDuration::from_hours(24 * KEEP);
        for (board, gone) in self.gone_boards().into_iter().filter(|(_, g)| g.at < since) {
            if let Some(to) = self.forget(&[board])? {
                self.tell(None, What::Unsent { name: gone.name, to })?;
            }
        }
        Ok(())
    }

    /// Removes deleted boards for good. What they still had to send is in the file this gives.
    pub(super) fn forget(&self, boards: &[String]) -> Result<Option<PathBuf>, StoreError> {
        let mut text = String::new();
        for (board, gone) in self.gone_boards().into_iter().filter(|(b, _)| boards.contains(b)) {
            let waits: Vec<Waiting> = lines(&self.gone_dir(&board).join("sync").join("pending.jsonl"))?;
            let unsent: Vec<Waiting> = waits.into_iter().filter(|w| matches!(w.change.stage, Stage::Waiting | Stage::Sent)).collect();
            if !unsent.is_empty() {
                text += &format!("\n## {}\n", gone.name);
            }
            for w in unsent {
                text += &format!("\n- {}\n", w.line.text);
                words(&w.change.op, &mut text);
            }
        }
        let file = if text.is_empty() {
            None
        } else {
            let day = jiff::ZonedDateTime::now().date();
            let path = free_file(&self.aside, &format!("Puffling, not sent {day}.md")).map_err(io)?;
            fs::write(&path, format!("# Not sent\n\nThese changes never reached your team's server.\n{text}")).map_err(io)?;
            Some(path)
        };
        boards.iter().try_for_each(|b| remove(&self.gone_dir(b)))?;
        Ok(file)
    }

    /// Takes the whole folder away.
    pub(super) fn leave_all(&self, me: &str) -> Result<Option<PathBuf>, StoreError> {
        let dirs = fs::read_dir(self.dir.join("boards")).into_iter().flatten().flatten();
        for board in dirs.filter_map(|d| d.file_name().into_string().ok()) {
            self.leave(&board, me)?;
        }
        let gone: Vec<String> = self.gone_boards().into_iter().map(|(b, _)| b).collect();
        let unsent = self.forget(&gone)?;
        // The account goes last: without it, this would be a local folder with someone else's boards.
        for name in ["boards", "gone", "boards.json", "boards.json.bak", "activity.jsonl"] {
            remove(&self.dir.join(name))?;
        }
        remove(&self.dir.join(format!("{ACCOUNT}.bak")))?;
        remove(&self.dir.join(ACCOUNT))?;
        // Locks may still be held, also by whoever is calling.
        let _ = fs::remove_dir_all(&self.dir);
        Ok(unsent)
    }
}

/// The texts in a change that its line in Activity doesn't have.
fn words(op: &Op, out: &mut String) {
    let mut say = |text: &str| {
        if !text.trim().is_empty() {
            out.push('\n');
            text.lines().for_each(|l| out.push_str(&format!("  > {l}\n")));
        }
    };
    match op {
        Op::WriteDoc { text: Some(t), .. } => say(t),
        Op::AddComment { comment, .. } => say(&comment.text),
        Op::UpdateCard { patch, .. } => {
            say(patch.description.as_deref().unwrap_or_default());
            let items: Vec<String> = patch.checklist.iter().flatten().map(|i| format!("- {}", i.text)).collect();
            say(&items.join("\n"));
        }
        Op::AddCard { card, .. } => {
            say(&card.description);
            card.comments.iter().for_each(|c| say(&c.text));
        }
        Op::Batch { ops } => ops.iter().for_each(|o| words(o, out)),
        _ => {}
    }
}
