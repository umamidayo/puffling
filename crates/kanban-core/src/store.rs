//! The data folder: board index, locked load-apply-save, and the activity log.
use crate::activity::{self, ActivityEntry};
use crate::cloud::{ACCOUNT, Account, Cloud, Notice, Settle, Waits};
use crate::describe::{describe, kind};
use crate::ids::new_id;
use crate::model::{ArchivedCard, Author, Board, Column, Settings};
use crate::ops::{BoardCtx, Op, OpError, apply};
use crate::presets::{self, Preset, Template, default_columns};
use crate::storage::{Lock, StorageError, load_json, load_json_checked, save_json};
use crate::sync::mirror::Seen;
use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error(transparent)]
    Storage(#[from] StorageError),
    #[error(transparent)]
    Op(#[from] OpError),
    #[error("board {0} not found")]
    BoardNotFound(String),
    #[error("entry {0} was already undone")]
    AlreadyUndone(String),
    #[error("entry {0} can't be undone")]
    NotUndoable(String),
    #[error("can't undo “{0}”: it was changed again since")]
    ChangedSince(String),
    #[error("“{0}” was changed since you read it. Read the page again, then make your change to what it says now")]
    PageChanged(String),
    #[error("recycle bin: {0}")]
    Trash(String),
    /// A change to a shared board that can't be made.
    #[error("{0}")]
    Refused(String),
    #[error("Cloud boards are made and deleted on your team's server")]
    NeedsServer,
    #[error("{0}")]
    ReadOnly(&'static str),
}

/// Ops on the board list itself, logged in `<data>/activity.jsonl`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum RootOp {
    CreateBoard { id: String },
    DeleteBoard { id: String, index: usize },
    MoveBoard { id: String, to_index: usize },
    RestoreBoard { id: String, index: usize },
}

pub type RootEntry = ActivityEntry<RootOp>;

#[derive(Debug, Default, Serialize, Deserialize)]
pub(crate) struct BoardsIndex {
    #[serde(default)]
    pub order: Vec<String>,
}

/// Extra fields for an entry that undoes another.
pub(crate) struct UndoMeta {
    pub undoes: String,
    pub text: String,
}

/// (readable boards, ids of boards that couldn't be read).
pub type BoardListing = (Vec<Board>, Vec<String>);

/// Clones share what's in memory.
#[derive(Clone)]
pub struct Store {
    dir: PathBuf,
    by: Author,
    write_id: String,
    /// What the connected AI app calls itself.
    ai: Arc<std::sync::OnceLock<String>>,
    /// The log that was asked for last.
    log: Arc<std::sync::Mutex<activity::Followed>>,
    /// Only for a folder with shared boards.
    pub(crate) cloud: Option<Arc<Cloud>>,
}

/// Board ids become folder names, and Claude supplies them over MCP: only plain ids are allowed.
fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

impl Store {
    pub fn open(data_dir: PathBuf, by: Author) -> Result<Store, StoreError> {
        let aside = data_dir.join("aside");
        Store::open_cloud(data_dir, by, aside)
    }

    /// As `open`. In a cloud folder, files that someone edited from outside go to `aside`.
    pub fn open_cloud(data_dir: PathBuf, by: Author, aside: PathBuf) -> Result<Store, StoreError> {
        std::fs::create_dir_all(&data_dir).map_err(StorageError::from)?;
        let cloud = data_dir.join(ACCOUNT).exists().then(|| Arc::new(Cloud::new(data_dir.clone(), aside)));
        let store = Store { dir: data_dir, by, write_id: new_id(), ai: Default::default(), log: Default::default(), cloud };
        if !store.index_path().exists() {
            save_json(&store.index_path(), &BoardsIndex::default())?;
        }
        Ok(store)
    }

    pub fn write_id(&self) -> &str {
        &self.write_id
    }
    /// Signs what's done from now on with the AI app's name. Only the first name counts.
    pub fn sign_as(&self, ai: &str) {
        let name: String = ai.chars().filter(|c| !c.is_control()).take(60).collect();
        if !name.trim().is_empty() {
            let _ = self.ai.set(name.trim().into());
        }
    }
    pub fn data_dir(&self) -> &Path {
        &self.dir
    }
    pub fn by(&self) -> Author {
        self.by
    }
    pub fn board_dir(&self, id: &str) -> PathBuf {
        self.dir.join("boards").join(id)
    }
    pub(crate) fn index_path(&self) -> PathBuf {
        self.dir.join("boards.json")
    }
    pub(crate) fn root_lock(&self) -> PathBuf {
        self.dir.join("boards.lock")
    }
    pub fn root_activity_path(&self) -> PathBuf {
        self.dir.join("activity.jsonl")
    }
    pub fn activity_path(&self, id: &str) -> PathBuf {
        self.board_dir(id).join("activity.jsonl")
    }
    /// A board's activity, oldest first.
    pub fn activity(&self, id: &str) -> Result<Vec<ActivityEntry>, StoreError> {
        match &self.cloud {
            Some(c) => c.activity(id),
            None => Ok(self.log.lock().unwrap_or_else(|e| e.into_inner()).read(&self.activity_path(id))?),
        }
    }
    /// Who I am on shared boards; `None` in a local folder.
    pub fn me(&self) -> Result<Option<String>, StoreError> {
        self.cloud.as_ref().map(|c| Ok(c.account()?.me)).transpose()
    }
    /// The server, the team and oneself in it; `None` in a local folder.
    pub fn account(&self) -> Result<Option<Account>, StoreError> {
        self.cloud.as_ref().map(|c| c.account()).transpose()
    }
    /// What has to be said about shared boards, oldest first.
    pub fn notices(&self) -> Result<Vec<Notice>, StoreError> {
        self.cloud.as_ref().map_or(Ok(Vec::new()), |c| c.notices())
    }
    /// Deals with one of them.
    pub fn settle(&self, notice: &str, how: Settle) -> Result<(), StoreError> {
        self.cloud.as_ref().map_or(Ok(()), |c| c.settle(notice, how, &self.write_id))
    }
    /// Puts a message back that was dealt with.
    pub fn ask_again(&self, notice: &Notice) -> Result<(), StoreError> {
        self.cloud.as_ref().map_or(Ok(()), |c| c.note(notice))
    }
    /// Changes the server hasn't taken yet, oldest first.
    pub fn waiting(&self) -> Result<Vec<Waits>, StoreError> {
        self.cloud.as_ref().map_or(Ok(Vec::new()), |c| c.waiting())
    }
    /// The id for life of a shared board's page.
    pub fn page_id(&self, board: &str, title: &str) -> Option<String> {
        self.cloud.as_ref()?.page_id(board, title)
    }
    /// The name that page has now; `None` when it's gone.
    pub fn page_called(&self, board: &str, id: &str) -> Result<Option<String>, StoreError> {
        self.cloud.as_ref().map_or(Ok(None), |c| c.page_called(board, id))
    }
    pub(crate) fn board_lock(&self, id: &str) -> PathBuf {
        self.board_dir(id).join("board.lock")
    }
    pub(crate) fn load_index(&self) -> Result<BoardsIndex, StoreError> {
        match load_json(&self.index_path()) {
            Err(StorageError::NotFound(_)) => Ok(BoardsIndex::default()),
            other => Ok(other?),
        }
    }

    /// Boards in sidebar order, as (id, name). Ids whose folder is missing are skipped.
    pub fn list_boards(&self) -> Result<Vec<(String, String)>, StoreError> {
        let mut out = Vec::new();
        for id in self.load_index()?.order {
            match self.load_board(&id) {
                Ok(ctx) => out.push((id, ctx.board.name)),
                Err(StoreError::BoardNotFound(_)) => {}
                Err(e) => return Err(e),
            }
        }
        Ok(out)
    }

    /// Like `list_boards`, but a board that can't be read is skipped and its id returned
    /// in the second list instead of failing the whole list.
    pub fn list_boards_lenient(&self) -> Result<BoardListing, StoreError> {
        let (mut ok, mut bad) = (Vec::new(), Vec::new());
        for id in self.load_index()?.order {
            match self.load_board(&id) {
                Ok(ctx) => ok.push(ctx.board),
                Err(StoreError::BoardNotFound(_)) => {}
                Err(_) => bad.push(id),
            }
        }
        Ok((ok, bad))
    }

    /// Read a board without locking (for display).
    pub fn load_board(&self, id: &str) -> Result<BoardCtx, StoreError> {
        self.load_board_checked(id).map(|(ctx, _)| ctx)
    }

    /// Like [`Store::load_board`], also saying whether a damaged file was replaced by its `.bak`.
    pub fn load_board_checked(&self, id: &str) -> Result<(BoardCtx, bool), StoreError> {
        if !valid_id(id) {
            return Err(StoreError::BoardNotFound(id.into()));
        }
        let dir = self.board_dir(id);
        let (board, board_bak): (Board, bool) = match load_json_checked(&dir.join("board.json")) {
            Err(StorageError::NotFound(_)) => return Err(StoreError::BoardNotFound(id.into())),
            other => other?,
        };
        let (archive, archive_bak): (Vec<ArchivedCard>, bool) = match load_json_checked(&dir.join("archive.json")) {
            Err(StorageError::NotFound(_)) => (Vec::new(), false),
            other => other?,
        };
        Ok((BoardCtx { board, archive, docs_dir: dir.join("docs") }, board_bak || archive_bak))
    }

    /// Trim a board's activity log (90 days / 5,000 entries) under its lock.
    pub fn trim_activity(&self, id: &str) -> Result<usize, StoreError> {
        self.load_board(id)?;
        if let Some(c) = &self.cloud {
            return c.trim(id);
        }
        let _lock = Lock::acquire(&self.board_lock(id))?;
        Ok(activity::trim(&self.activity_path(id), Timestamp::now())?)
    }

    /// Apply `op` to a board under its lock, save what changed, and log it with its inverse.
    pub fn execute(&self, board_id: &str, op: Op) -> Result<ActivityEntry, StoreError> {
        self.load_board(board_id)?; // validates the id before any lock file is created
        if let Some(c) = &self.cloud {
            return c.execute(board_id, op, None, self.by, &self.write_id);
        }
        let _lock = Lock::acquire(&self.board_lock(board_id))?;
        self.commit(board_id, op, None)
    }

    /// Writes a page that had the text `was` (`None`: there was none), and refuses when it has another by now.
    pub fn write_page(&self, board_id: &str, title: &str, text: String, was: Option<&str>) -> Result<ActivityEntry, StoreError> {
        let docs = self.load_board(board_id)?.docs_dir;
        let op = Op::WriteDoc { title: title.into(), text: Some(text) };
        let same = || match crate::ops::docs::read_doc(&docs, title) {
            Ok(now) if was == Some(&now) => Ok(()),
            Err(OpError::DocNotFound(_)) if was.is_none() => Ok(()),
            Err(OpError::Io(e)) => Err(StoreError::Op(OpError::Io(e))),
            _ => Err(StoreError::PageChanged(title.into())),
        };
        if self.cloud.is_some() {
            same()?;
            return self.execute(board_id, op);
        }
        let _lock = Lock::acquire(&self.board_lock(board_id))?;
        same()?;
        self.commit(board_id, op, None)
    }

    /// Like `execute`, for a change to what was on screen: on a shared board, others may have changed that since.
    pub fn execute_seen(&self, board_id: &str, op: Op, seen: Seen) -> Result<ActivityEntry, StoreError> {
        match &self.cloud {
            Some(c) => {
                self.load_board(board_id)?;
                c.execute(board_id, op, Some(seen), self.by, &self.write_id)
            }
            None => self.execute(board_id, op),
        }
    }

    /// Body of `execute`; the caller holds the board lock.
    pub(crate) fn commit(&self, board_id: &str, op: Op, undo: Option<UndoMeta>) -> Result<ActivityEntry, StoreError> {
        let mut ctx = self.load_board(board_id)?;
        let before = ctx.clone();
        let (text, card_id) = describe(&op, &before);
        let now = Timestamp::now();
        let inverse = apply(&mut ctx, &op, self.by, now)?;
        let dir = self.board_dir(board_id);
        // Archive first: if the second save fails, a card is in both files rather than in neither.
        if ctx.archive != before.archive {
            save_json(&dir.join("archive.json"), &ctx.archive)?;
        }
        if ctx.board != before.board {
            save_json(&dir.join("board.json"), &ctx.board)?;
        }
        let (kind, text, undoes) = match undo {
            Some(u) => ("undo".to_string(), u.text, Some(u.undoes)),
            None => (kind(&op), text, None),
        };
        let (op, inverse) = crate::ops::lines::compact(&op, inverse.as_ref()).map_or((op, inverse), |(op, back)| (op, Some(back)));
        let ai = self.ai.get().cloned();
        let entry = ActivityEntry { id: new_id(), at: now, by: self.by, who: None, ai, write_id: self.write_id.clone(), text, card_id, kind, op, inverse, undoes };
        activity::append(&self.activity_path(board_id), &entry)?;
        Ok(entry)
    }

    fn log_root(&self, op: RootOp, inverse: Option<RootOp>, text: String, undoes: Option<String>) -> Result<RootEntry, StoreError> {
        let kind = if undoes.is_some() { "undo".to_string() } else {
            serde_json::to_value(&op).ok().and_then(|v| v["op"].as_str().map(String::from)).unwrap_or_default()
        };
        let entry = ActivityEntry { id: new_id(), at: Timestamp::now(), by: self.by, who: None, ai: self.ai.get().cloned(), write_id: self.write_id.clone(), text, card_id: None, kind, op, inverse, undoes };
        activity::append(&self.root_activity_path(), &entry)?;
        Ok(entry)
    }

    fn board_name(&self, id: &str) -> String {
        self.load_board(id).map_or_else(|_| id.to_string(), |c| c.board.name)
    }

    pub fn create_board(&self, name: &str, preset: Preset) -> Result<String, StoreError> {
        self.create(name, preset.settings(), default_columns())
    }

    pub fn create_from(&self, name: &str, t: Template) -> Result<String, StoreError> {
        self.create(name, t.preset().settings(), presets::columns(t))
    }

    fn create(&self, name: &str, settings: Settings, columns: Vec<Column>) -> Result<String, StoreError> {
        let board = Board { id: new_id(), name: name.into(), icon: None, color: None, settings, layout: Default::default(), looks: Default::default(), columns };
        self.add(&board)?;
        Ok(board.id)
    }

    /// Writes a new board and puts it last in the list.
    pub(crate) fn add(&self, board: &Board) -> Result<(), StoreError> {
        if self.cloud.is_some() {
            return Err(StoreError::NeedsServer);
        }
        let _lock = Lock::acquire(&self.root_lock())?;
        let (id, name) = (&board.id, &board.name);
        save_json(&self.board_dir(id).join("board.json"), board)?;
        let mut index = self.load_index()?;
        index.order.push(id.clone());
        save_json(&self.index_path(), &index)?;
        let inverse = RootOp::DeleteBoard { id: id.clone(), index: index.order.len() - 1 };
        self.log_root(RootOp::CreateBoard { id: id.clone() }, Some(inverse), format!("Created board {name}"), None)?;
        Ok(())
    }

    pub fn delete_board(&self, id: &str) -> Result<RootEntry, StoreError> {
        let _lock = Lock::acquire(&self.root_lock())?;
        let text = format!("Deleted board {}", self.board_name(id));
        let (op, inverse) = self.apply_root(&RootOp::DeleteBoard { id: id.into(), index: 0 })?;
        self.log_root(op, inverse, text, None)
    }

    pub fn move_board(&self, id: &str, to_index: usize) -> Result<RootEntry, StoreError> {
        let _lock = Lock::acquire(&self.root_lock())?;
        let text = format!("Moved board {} to position {}", self.board_name(id), to_index + 1);
        let (op, inverse) = self.apply_root(&RootOp::MoveBoard { id: id.into(), to_index })?;
        self.log_root(op, inverse, text, None)
    }

    /// Perform a root op (caller holds the root lock). Returns the op as performed and its inverse.
    pub(crate) fn apply_root(&self, op: &RootOp) -> Result<(RootOp, Option<RootOp>), StoreError> {
        if self.cloud.is_some() && !matches!(op, RootOp::MoveBoard { .. }) {
            return Err(StoreError::NeedsServer);
        }
        let mut index = self.load_index()?;
        let pos = |index: &BoardsIndex, id: &str| index.order.iter().position(|b| b == id).ok_or_else(|| StoreError::BoardNotFound(id.into()));
        let result = match op {
            RootOp::DeleteBoard { id, .. } => {
                let at = pos(&index, id)?;
                if !valid_id(id) {
                    return Err(StoreError::BoardNotFound(id.clone()));
                }
                trash::delete(self.board_dir(id)).map_err(|e| StoreError::Trash(e.to_string()))?;
                index.order.remove(at);
                (RootOp::DeleteBoard { id: id.clone(), index: at }, Some(RootOp::RestoreBoard { id: id.clone(), index: at }))
            }
            RootOp::RestoreBoard { id, index: at } => {
                crate::storage::restore_from_bin(&self.board_dir(id)).map_err(StoreError::Trash)?;
                index.order.insert((*at).min(index.order.len()), id.clone());
                (op.clone(), Some(RootOp::DeleteBoard { id: id.clone(), index: *at }))
            }
            RootOp::MoveBoard { id, to_index } => {
                let from = pos(&index, id)?;
                let b = index.order.remove(from);
                index.order.insert((*to_index).min(index.order.len()), b);
                (op.clone(), Some(RootOp::MoveBoard { id: id.clone(), to_index: from }))
            }
            RootOp::CreateBoard { id } => return Err(StoreError::NotUndoable(id.clone())),
        };
        save_json(&self.index_path(), &index)?;
        Ok(result)
    }

    pub(crate) fn log_root_undo(&self, op: RootOp, inverse: Option<RootOp>, text: String, undoes: String) -> Result<RootEntry, StoreError> {
        self.log_root(op, inverse, text, Some(undoes))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::activity;
    use crate::model::{Author, Card};
    use crate::ops::Op;
    use crate::presets::Preset;

    #[test]
    fn execute_saves_and_logs_with_inverse() {
        let d = tempfile::tempdir().unwrap();
        let s = Store::open(d.path().into(), Author::Claude).unwrap();
        let b = s.create_board("Proj", Preset::Software).unwrap();
        let col = s.load_board(&b).unwrap().board.columns[0].id.clone();
        let e = s.execute(&b, Op::AddCard { column_id: col, index: 0, card: Card::new("Write docs", jiff::Timestamp::now()) }).unwrap();
        assert_eq!(e.text, "Created “Write docs” in To do");
        assert_eq!(e.by, Author::Claude);
        assert_eq!(e.write_id, s.write_id());
        assert_eq!(e.kind, "add_card");
        assert!(matches!(e.inverse, Some(Op::RemoveCard { .. })));
        assert_eq!(s.load_board(&b).unwrap().board.columns[0].cards[0].title, "Write docs");
        assert_eq!(activity::read(&s.board_dir(&b).join("activity.jsonl")).unwrap().len(), 1);
    }

    #[test]
    fn failed_execute_writes_nothing() {
        let d = tempfile::tempdir().unwrap();
        let s = Store::open(d.path().into(), Author::User).unwrap();
        let b = s.create_board("P", Preset::Simple).unwrap();
        let before = std::fs::read(s.board_dir(&b).join("board.json")).unwrap();
        assert!(s.execute(&b, Op::RemoveCard { card_id: "x".into() }).is_err());
        assert_eq!(std::fs::read(s.board_dir(&b).join("board.json")).unwrap(), before);
        assert!(activity::read(&s.board_dir(&b).join("activity.jsonl")).unwrap().is_empty());
    }

    #[test]
    fn unknown_board_is_board_not_found() {
        let d = tempfile::tempdir().unwrap();
        let s = Store::open(d.path().into(), Author::User).unwrap();
        assert!(matches!(s.execute("nope", Op::RenameBoard { name: "x".into() }), Err(StoreError::BoardNotFound(_))));
    }

    #[test]
    fn path_like_board_id_is_rejected() {
        let d = tempfile::tempdir().unwrap();
        let s = Store::open(d.path().join("data"), Author::Claude).unwrap();
        std::fs::create_dir_all(d.path().join("evil")).unwrap();
        for id in ["../evil", "..\\evil", "a/b", ""] {
            assert!(matches!(s.load_board(id), Err(StoreError::BoardNotFound(_))), "{id}");
        }
    }

    #[test]
    fn failed_archive_save_never_loses_card() {
        let d = tempfile::tempdir().unwrap();
        let s = Store::open(d.path().into(), Author::User).unwrap();
        let b = s.create_board("P", Preset::Simple).unwrap();
        let col = s.load_board(&b).unwrap().board.columns[0].id.clone();
        let mut c = Card::new("keep me", jiff::Timestamp::now());
        c.id = "k".into();
        s.execute(&b, Op::AddCard { column_id: col, index: 0, card: c }).unwrap();
        std::fs::create_dir_all(s.board_dir(&b).join("archive.json.tmp")).unwrap(); // makes the archive save fail
        assert!(s.execute(&b, Op::ArchiveCard { card_id: "k".into() }).is_err());
        let ctx = s.load_board(&b).unwrap();
        assert!(ctx.board.find_card("k").is_some() || ctx.archive.iter().any(|a| a.card.id == "k"));
    }

    #[test]
    fn backup_load_is_reported() {
        let d = tempfile::tempdir().unwrap();
        let s = Store::open(d.path().into(), Author::User).unwrap();
        let b = s.create_board("P", Preset::Simple).unwrap();
        assert!(!s.load_board_checked(&b).unwrap().1);
        s.execute(&b, Op::RenameBoard { name: "Q".into() }).unwrap(); // leaves board.json.bak
        std::fs::write(s.board_dir(&b).join("board.json"), b"{ broken").unwrap();
        let (ctx, from_bak) = s.load_board_checked(&b).unwrap();
        assert!(from_bak);
        assert_eq!(ctx.board.name, "P");
    }

    #[test]
    fn trim_activity_runs_under_lock() {
        let d = tempfile::tempdir().unwrap();
        let s = Store::open(d.path().into(), Author::User).unwrap();
        let b = s.create_board("P", Preset::Simple).unwrap();
        s.execute(&b, Op::RenameBoard { name: "Q".into() }).unwrap();
        assert_eq!(s.trim_activity(&b).unwrap(), 0);
        assert!(matches!(s.trim_activity("../x"), Err(StoreError::BoardNotFound(_))));
    }

    #[test]
    fn boards_list_in_order_and_move() {
        let d = tempfile::tempdir().unwrap();
        let s = Store::open(d.path().into(), Author::User).unwrap();
        let a = s.create_board("A", Preset::Simple).unwrap();
        let b = s.create_board("B", Preset::Simple).unwrap();
        s.move_board(&b, 0).unwrap();
        assert_eq!(s.list_boards().unwrap(), vec![(b, "B".to_string()), (a, "A".to_string())]);
    }
}
