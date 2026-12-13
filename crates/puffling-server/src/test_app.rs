//! The app's own code on a folder of its own, for tests, without any connection.
#![allow(dead_code)] // each kind of test uses another part
use kanban_core::cloud::{End, Session};
use kanban_core::model::Author;
use kanban_core::ops::Op;
use kanban_core::store::{Store, StoreError};
use kanban_core::sync::change::{Change, Stage};
use kanban_core::sync::referee::Answer;
use kanban_core::sync::space::Space;
use kanban_core::sync::wire::{FORMAT, FromServer, Team, ToServer};
use std::collections::BTreeMap;
use std::path::PathBuf;

pub const ADDRESS: &str = "http://127.0.0.1";

/// What the app had when it was last looked at.
pub struct View {
    pub confirmed: Space,
    pub shown: Space,
    pub seq: u64,
    pub pending: Vec<Change>,
}

pub struct Copy {
    pub mirror: View,
    pub gone: bool,
}

pub struct App {
    pub dir: tempfile::TempDir,
    pub session: Option<Session>,
    pub me: String,
    pub key: String,
    pub team: Team,
    pub boards: BTreeMap<String, Copy>,
    /// One's own changes: the id, and whether it's a save of a page, which can become part of the next one.
    pub sent: Vec<(String, bool)>,
    /// The ids of changes whose answer came and was news.
    pub answered: Vec<(String, Answer)>,
    pub replies: BTreeMap<u64, Result<serde_json::Value, String>>,
    /// Set by what ends a connection.
    pub ended: Option<FromServer>,
    /// Where the changes are that could never be sent.
    pub unsent: Option<PathBuf>,
    pub ready: bool,
    pub parted: usize,
    /// How often a board had to come again.
    pub differed: usize,
    /// Boards the server never heard of. They stay.
    pub unknown: Vec<String>,
    /// The next welcome is for a new link.
    pub joining: bool,
}

impl Default for App {
    fn default() -> App {
        App {
            dir: tempfile::tempdir().unwrap(), session: None, me: String::new(), key: String::new(), team: Team::default(),
            boards: BTreeMap::new(), sent: vec![], answered: vec![], replies: BTreeMap::new(), ended: None, unsent: None,
            ready: false, parted: 0, differed: 0, unknown: vec![], joining: true,
        }
    }
}

impl App {
    pub fn folder(&self) -> PathBuf {
        self.dir.path().join("cloud")
    }

    pub fn aside(&self) -> PathBuf {
        self.dir.path().join("aside")
    }

    /// Another program on the same folder.
    pub fn store(&self, by: Author) -> Store {
        Store::open_cloud(self.folder(), by, self.aside()).unwrap()
    }

    /// The program ends, and starts again.
    pub fn restart(&mut self) {
        self.session = None;
        self.session = Session::open(self.folder(), self.aside()).unwrap();
        self.look();
    }

    pub fn hello(&mut self) -> ToServer {
        match &mut self.session {
            Some(s) => s.hello(&self.key, ADDRESS).unwrap(),
            None => ToServer::Hello { format: FORMAT, key: self.key.clone(), boards: vec![] },
        }
    }

    pub fn make(&mut self, board: &str, op: Op) -> Result<ToServer, StoreError> {
        self.make_by(&self.session.as_ref().unwrap().store().clone(), board, op)
    }

    /// `store` can be another program's.
    pub fn make_by(&mut self, store: &Store, board: &str, op: Op) -> Result<ToServer, StoreError> {
        let page = matches!(op, Op::WriteDoc { text: Some(_), .. });
        let id = store.execute(board, op)?.id;
        Ok(self.made_one(board, id, page))
    }

    pub fn undo(&mut self, board: &str, id: &str) -> Result<ToServer, StoreError> {
        let id = self.session.as_ref().unwrap().store().undo(board, id)?.id;
        Ok(self.made_one(board, id, false))
    }

    fn made_one(&mut self, board: &str, id: String, page: bool) -> ToServer {
        self.sent.push((id.clone(), page));
        self.session.as_mut().unwrap().to_send().unwrap();
        self.look();
        let change = self.boards[board].mirror.pending.iter().find(|c| c.id == id).unwrap().clone();
        ToServer::Change { board: board.into(), change: Box::new(change) }
    }

    pub fn made(&self) -> usize {
        self.sent.len()
    }

    pub fn mine(&self, n: usize) -> Option<String> {
        Some(self.sent.get(n)?.0.clone())
    }

    pub fn waiting(&self) -> usize {
        self.boards.values().map(|c| c.mirror.pending.len()).sum()
    }

    fn look(&mut self) {
        let Some(s) = &self.session else { return };
        let ids: Vec<String> = s.store().list_boards().unwrap().into_iter().map(|(id, _)| id).collect();
        self.boards.iter_mut().for_each(|(id, c)| c.gone = !ids.contains(id));
        for id in ids {
            let mirror = s.mirror(&id, |m| View { confirmed: m.confirmed.clone(), shown: m.shown.clone(), seq: m.seq, pending: m.pending.clone() });
            self.boards.insert(id, Copy { mirror: mirror.unwrap(), gone: false });
        }
        let account = s.account().unwrap();
        (self.me, self.team) = (account.me, account.team);
    }

    /// Gives what to send back.
    pub fn hear(&mut self, mut messages: Vec<FromServer>) -> Vec<ToServer> {
        for m in &messages {
            match m {
                FromServer::Answer { board, id, answer } => {
                    let waits = |c: &Change| c.id == *id && !matches!(c.stage, Stage::Answered(_));
                    if self.boards.get(board).is_some_and(|b| b.mirror.pending.iter().any(waits)) {
                        self.answered.push((id.clone(), answer.clone()));
                    }
                }
                FromServer::Board { parted: true, .. } => self.parted += 1,
                FromServer::UnknownBoard { board } => self.unknown.push(board.clone()),
                FromServer::Welcome { .. } => self.ended = None,
                FromServer::Ready => self.ready = true,
                FromServer::UnknownKey | FromServer::Removed | FromServer::WrongFormat { .. } | FromServer::Moved { .. } | FromServer::CantJoin { .. } => {
                    self.ended = Some(m.clone());
                }
                _ => {}
            }
        }
        if self.joining && !messages.is_empty() {
            self.session = None;
            let (session, heard) = Session::welcomed(self.folder(), self.aside(), ADDRESS, messages.remove(0)).unwrap();
            self.joining = session.is_none();
            // A link that doesn't work changes nothing.
            self.session = session.or_else(|| Session::open(self.folder(), self.aside()).unwrap());
            self.key = heard.key.unwrap_or(std::mem::take(&mut self.key));
        }
        let Some(session) = &mut self.session else { return vec![] };
        let heard = session.hear(messages).unwrap();
        self.replies.extend(heard.replies);
        self.differed += heard.send.iter().filter(|m| matches!(m, ToServer::Fetch { .. })).count();
        if let Some(End::Removed(unsent)) = heard.end {
            (self.session, self.unsent) = (None, unsent);
        }
        self.look();
        heard.send
    }
}
