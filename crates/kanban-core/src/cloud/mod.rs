//! A folder with shared boards: what's shown is in the same files as in any data folder, and beside them is what the
//! server said and what still waits for it. No network in here.
mod board;
mod files;
mod gone;
mod session;
mod settle;
mod share;
mod tell;
#[cfg(test)]
mod tests;

use crate::activity::{ActivityEntry, KEEP_DAYS, KEEP_ENTRIES};
use crate::ids::new_id;
use crate::model::{Author, Layout};
use crate::ops::Op;
use crate::storage::{Lock, StorageError, load_json, save_json};
use crate::store::{BoardsIndex, StoreError};
use crate::sync::change::Shelved;
use crate::sync::fit::Refusal;
use crate::sync::mirror::{Made, Seen};
use crate::sync::wire::{MAX_CHANGE, Team};
use board::{Line, Loaded};
use jiff::{SignedDuration, Timestamp};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, Weak};
pub use files::free_file;
pub use session::{End, Heard, Session, address};
pub use settle::{Settle, Waits};
pub use share::{blank, keep, share};
pub use tell::{Notice, What};

/// Having this file makes a data folder a cloud folder.
pub const ACCOUNT: &str = "cloud.json";
pub const NOTICES: &str = "notices.jsonl";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Account {
    /// Such as `https://puffling.example`.
    pub address: String,
    pub me: String,
    pub team: Team,
    /// Why nothing can be changed here for now.
    pub stopped: Option<Stopped>,
    /// After a new link was used: the boards that were here before, until it's clear whether they're the same team's.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub before: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stopped {
    AppTooOld,
    ServerTooOld,
    /// The server doesn't know this computer: it was set up anew, or went back to an old backup.
    UnknownKey,
}

impl Stopped {
    pub fn words(self) -> &'static str {
        match self {
            Stopped::AppTooOld => "Puffling needs an update before cloud boards can be changed",
            Stopped::ServerTooOld => "Your team's server needs an update before cloud boards can be changed",
            Stopped::UnknownKey => "Your team's server doesn't know this computer any more. Ask for a new link",
        }
    }
}

type InMemory = Mutex<HashMap<String, Loaded>>;

/// What a folder's boards are in memory, shared by all of this program that use it. Otherwise each would read the
/// whole history again after every change that another one made.
fn shared(dir: &Path) -> Arc<InMemory> {
    static ALL: Mutex<Vec<(PathBuf, Weak<InMemory>)>> = Mutex::new(Vec::new());
    let mut all = ALL.lock().unwrap_or_else(|e| e.into_inner());
    all.retain(|(_, m)| m.strong_count() > 0);
    if let Some(m) = all.iter().find(|(d, _)| d == dir).and_then(|(_, m)| m.upgrade()) {
        return m;
    }
    let m = Arc::default();
    all.push((dir.into(), Arc::downgrade(&m)));
    m
}

pub(crate) struct Cloud {
    dir: PathBuf,
    aside: PathBuf,
    /// shortcut: holds every board that was used, with its pages and history; let go of the oldest once that's too much.
    loaded: Arc<InMemory>,
    /// For tests: how many more writes there are before the program "stops".
    #[cfg(test)]
    pub stop: std::sync::atomic::AtomicIsize,
}

fn no(why: impl Into<String>) -> StoreError {
    StoreError::Refused(why.into())
}

fn io(e: std::io::Error) -> StoreError {
    StorageError::from(e).into()
}

fn has_files(op: &Op) -> bool {
    match op {
        Op::AddFile { .. } | Op::RemoveFile { .. } | Op::RestoreFile { .. } => true,
        Op::Batch { ops } => ops.iter().any(has_files),
        _ => false,
    }
}

impl Cloud {
    pub fn new(dir: PathBuf, aside: PathBuf) -> Cloud {
        // In this crate's tests, two of them stand for two programs.
        let loaded = if cfg!(test) { Arc::default() } else { shared(&dir) };
        Cloud {
            dir,
            aside,
            loaded,
            #[cfg(test)]
            stop: std::sync::atomic::AtomicIsize::new(isize::MAX),
        }
    }

    pub fn account(&self) -> Result<Account, StoreError> {
        Ok(load_json(&self.dir.join(ACCOUNT))?)
    }

    pub fn set_account(&self, a: &Account) -> Result<(), StoreError> {
        Ok(save_json(&self.dir.join(ACCOUNT), a)?)
    }

    fn board_dir(&self, board: &str) -> PathBuf {
        self.dir.join("boards").join(board)
    }

    pub fn sync_dir(&self, board: &str) -> PathBuf {
        self.board_dir(board).join("sync")
    }

    fn map(&self) -> std::sync::MutexGuard<'_, HashMap<String, Loaded>> {
        self.loaded.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn lock(&self, board: &str) -> Result<crate::storage::LockGuard, StoreError> {
        // Never makes the folder of a board that isn't there.
        if !self.sync_dir(board).is_dir() {
            return Err(StoreError::BoardNotFound(board.into()));
        }
        let lock = Lock::acquire(&self.board_dir(board).join("board.lock"))?;
        // It may have been taken away while this waited.
        if !self.sync_dir(board).is_dir() {
            return Err(StoreError::BoardNotFound(board.into()));
        }
        Ok(lock)
    }

    /// Runs `f` on a board under its lock, and saves what came of it. If anything fails, memory forgets the board and
    /// the next use reads it from disk.
    pub fn edit<T>(&self, board: &str, me: &str, f: impl FnOnce(&mut Loaded) -> Result<T, StoreError>) -> Result<T, StoreError> {
        let _lock = self.lock(board)?;
        let mut l = self.load(board, me)?;
        let (shown, waited) = (l.mirror.shown.clone(), l.waits());
        let done = f(&mut l)?;
        self.save(board, &mut l, &shown, &waited)?;
        self.map().insert(board.into(), l);
        Ok(done)
    }

    /// Only looks at a board.
    pub fn look<T>(&self, board: &str, me: &str, f: impl FnOnce(&Loaded) -> T) -> Result<T, StoreError> {
        let _lock = self.lock(board)?;
        let l = self.load(board, me)?;
        let seen = f(&l);
        self.map().insert(board.into(), l);
        Ok(seen)
    }

    /// Makes room for a board that comes from the server.
    pub fn create(&self, board: &str) -> Result<(), StoreError> {
        fs::create_dir_all(self.sync_dir(board)).map_err(io)
    }

    /// Puts it on the list of boards, once it's there.
    pub fn add(&self, board: &str) -> Result<(), StoreError> {
        self.order(|order| {
            if !order.iter().any(|b| b == board) {
                order.push(board.into());
            }
        })
    }

    /// Changes the list of boards.
    pub fn order(&self, f: impl FnOnce(&mut Vec<String>)) -> Result<(), StoreError> {
        let _lock = Lock::acquire(&self.dir.join("boards.lock"))?;
        let path = self.dir.join("boards.json");
        let mut index: BoardsIndex = load_json(&path).unwrap_or_default();
        let before = index.order.clone();
        f(&mut index.order);
        if index.order != before {
            save_json(&path, &index)?;
        }
        Ok(())
    }

    /// Boards that came completely.
    pub fn boards(&self) -> Vec<String> {
        let index: BoardsIndex = load_json(&self.dir.join("boards.json")).unwrap_or_default();
        index.order.into_iter().filter(|b| self.arrived(b)).collect()
    }

    pub fn arrived(&self, board: &str) -> bool {
        self.sync_dir(board).join("confirmed.json").exists()
    }

    fn may_change(&self) -> Result<Account, StoreError> {
        let a = self.account()?;
        match a.stopped {
            Some(s) => Err(StoreError::ReadOnly(s.words())),
            None => Ok(a),
        }
    }

    /// Makes a change here, and leaves it waiting for the server.
    pub fn execute(&self, board: &str, op: Op, seen: Option<Seen>, by: Author, write_id: &str) -> Result<ActivityEntry, StoreError> {
        let account = self.may_change()?;
        if has_files(&op) {
            return Err(no("Files can't be added to cloud boards yet"));
        }
        if let Op::SetLayout { layout } = op {
            return self.set_layout(board, &account.me, layout, by, write_id);
        }
        let (entry, clash) = self.edit(board, &account.me, |l| {
            let shown = &l.mirror.shown;
            let (text, card_id) = crate::describe::describe_on(&op, &shown.ctx, &shown.shelf);
            let line = Line { text, card_id, kind: crate::describe::kind(&op), write_id: write_id.into() };
            let now = Timestamp::now();
            let made = match seen {
                Some(s) => l.mirror.make_seen(op, s, by, now),
                None => l.mirror.make(op, by, now).map(|change| Made { change, clashes: Vec::new() }),
            };
            let Made { change, clashes } = made.map_err(|r| no(account.reason(&r)))?;
            if serde_json::to_vec(&change).map_or(0, |v| v.len()) > MAX_CHANGE {
                return Err(no("That's over 20 MB, which is too much at once"));
            }
            l.lines.insert(change.id.clone(), line);
            let entry = l.entry(&change, &account.me);
            Ok((entry, (!clashes.is_empty()).then(|| What::Clash { change: Box::new(change), parts: clashes })))
        })?;
        if let Some(clash) = clash {
            self.tell(Some(board), clash)?;
        }
        Ok(entry)
    }

    /// `text` is what it's called in Activity.
    pub fn undo(&self, board: &str, id: &str, text: String, by: Author, write_id: &str) -> Result<ActivityEntry, StoreError> {
        let account = self.may_change()?;
        self.edit(board, &account.me, |l| {
            let card_id = l.activity(&account.me).into_iter().find(|e| e.id == id).and_then(|e| e.card_id);
            let change = l.mirror.undo(id, by, Timestamp::now()).map_err(|r| match r {
                Refusal::ChangedSince { .. } => StoreError::ChangedSince(crate::undo::base_text(&text).into()),
                r => no(account.reason(&r)),
            })?;
            l.lines.insert(change.id.clone(), Line { text, card_id, kind: "undo".into(), write_id: write_id.into() });
            Ok(l.entry(&change, &account.me))
        })
    }

    /// The layout is one's own, so nobody is told.
    fn set_layout(&self, board: &str, me: &str, layout: Layout, by: Author, write_id: &str) -> Result<ActivityEntry, StoreError> {
        let was = self.edit(board, me, |l| Ok(l.mirror.set_layout(layout)))?;
        let op = Op::SetLayout { layout };
        Ok(ActivityEntry {
            id: new_id(), at: Timestamp::now(), by, who: Some(me.into()), ai: None, write_id: write_id.into(), text: "Changed layout".into(),
            card_id: None, kind: crate::describe::kind(&op), op, inverse: Some(Op::SetLayout { layout: was }), undoes: None,
        })
    }

    pub fn activity(&self, board: &str) -> Result<Vec<ActivityEntry>, StoreError> {
        let me = self.account()?.me;
        self.look(board, &me, |l| l.activity(&me))
    }

    pub fn page_id(&self, board: &str, title: &str) -> Option<String> {
        let me = self.account().ok()?.me;
        self.look(board, &me, |l| l.mirror.shown.id(Shelved::Page, title).map(String::from)).ok()?
    }

    pub fn page_called(&self, board: &str, id: &str) -> Result<Option<String>, StoreError> {
        let me = self.account()?.me;
        self.look(board, &me, |l| l.mirror.shown.known(Shelved::Page, id).filter(|k| !k.gone).map(|k| k.name.clone()))
    }

    /// Drops history that's both old and more than anyone looks through.
    pub fn trim(&self, board: &str) -> Result<usize, StoreError> {
        let me = self.account()?.me;
        let cutoff = Timestamp::now() - SignedDuration::from_hours(24 * KEEP_DAYS);
        self.edit(board, &me, |l| Ok(l.trim(cutoff, KEEP_ENTRIES)))
    }
}
