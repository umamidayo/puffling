//! What the app will do with the messages, for tests, without any connection of its own.
#![allow(dead_code)] // each kind of test uses another part
use jiff::Timestamp;
use kanban_core::model::Author;
use kanban_core::ops::Op;
use kanban_core::sync::change::{Change, Shelved, Stage};
use kanban_core::sync::fit::Refusal;
use kanban_core::sync::mirror::Mirror;
use kanban_core::sync::referee::Answer;
use kanban_core::sync::space::Space;
use kanban_core::sync::wire::{FORMAT, FromServer, Have, Team, ToServer};
use std::collections::BTreeMap;

pub struct Copy {
    pub mirror: Mirror,
    last: Option<String>,
    pub gone: bool,
}

struct Loading {
    space: Box<Space>,
    seq: u64,
    last: Option<String>,
    pages: usize,
    parted: bool,
}

#[derive(Default)]
pub struct App {
    pub me: String,
    pub key: String,
    pub team: Team,
    pub boards: BTreeMap<String, Copy>,
    loading: Option<Loading>,
    /// All of one's own changes, as after a restore they're sent again.
    sent: Vec<(String, Change)>,
    /// The ids of changes whose answer came and was news.
    pub answered: Vec<(String, Answer)>,
    pub replies: BTreeMap<u64, Result<serde_json::Value, String>>,
    /// Set by what ends a connection.
    pub ended: Option<FromServer>,
    pub ready: bool,
    pub parted: usize,
    /// How often one's own board wasn't the server's.
    pub differed: usize,
    /// Boards the server never heard of. They stay.
    pub unknown: Vec<String>,
}

impl App {
    pub fn hello(&self) -> ToServer {
        let boards = self.boards.iter().map(|(b, c)| Have { board: b.clone(), seq: c.mirror.seq, last: c.last.clone() }).collect();
        ToServer::Hello { format: FORMAT, key: self.key.clone(), boards }
    }

    pub fn make(&mut self, board: &str, op: Op) -> Result<ToServer, Refusal> {
        let c = self.boards.get_mut(board).ok_or(Refusal::NotShared)?.mirror.make(op, Author::User, Timestamp::now())?;
        Ok(self.send(board, c))
    }

    pub fn undo(&mut self, board: &str, id: &str) -> Result<ToServer, Refusal> {
        let c = self.boards.get_mut(board).ok_or(Refusal::NotShared)?.mirror.undo(id, Author::User, Timestamp::now())?;
        Ok(self.send(board, c))
    }

    fn send(&mut self, board: &str, c: Change) -> ToServer {
        self.sent.push((board.into(), c.clone()));
        ToServer::Change { board: board.into(), change: Box::new(c) }
    }

    pub fn made(&self) -> usize {
        self.sent.len()
    }

    pub fn mine(&self, n: usize) -> Option<String> {
        Some(self.sent.get(n)?.1.id.clone())
    }

    pub fn waiting(&self) -> usize {
        self.boards.values().map(|c| c.mirror.pending.len()).sum()
    }

    fn resend(&self, board: &str) -> Vec<ToServer> {
        let waits = |c: &&Change| !matches!(c.stage, Stage::Answered(_));
        let pending = self.boards.get(board).into_iter().flat_map(|c| &c.mirror.pending).filter(waits);
        pending.map(|c| ToServer::Change { board: board.into(), change: Box::new(c.clone()) }).collect()
    }

    /// Gives what to send back.
    pub fn hear(&mut self, m: FromServer) -> Vec<ToServer> {
        match m {
            FromServer::Welcome { me, key, team } => {
                (self.me, self.team, self.ended) = (me, team, None);
                self.key = key.unwrap_or(std::mem::take(&mut self.key));
            }
            FromServer::Team { team } => self.team = team,
            FromServer::Board { seq, last, space, pages, parted } => {
                self.loading = Some(Loading { space, seq, last, pages, parted });
                return self.loaded();
            }
            FromServer::Page { id, text, .. } => {
                let l = self.loading.as_mut().expect("a page without its board");
                let name = l.space.known(Shelved::Page, &id).expect("a page that isn't on the board").name.clone();
                l.space.shelf.pages.insert(name, text);
                l.pages -= 1;
                return self.loaded();
            }
            FromServer::News { board, numbered } => {
                let c = self.boards.get_mut(&board).expect("news of an unknown board");
                if c.mirror.hear(&numbered).is_err() {
                    return vec![ToServer::Fetch { board }];
                }
                if c.mirror.seq == numbered.seq {
                    c.last = Some(numbered.entry.id.clone());
                }
            }
            FromServer::Answer { board, id, answer } => {
                if self.boards.get_mut(&board).is_some_and(|c| c.mirror.answered(&id, &answer).is_some()) {
                    self.answered.push((id, answer));
                }
            }
            FromServer::Checksum { board, seq, sum } => {
                let m = &self.boards[&board].mirror;
                if (m.seq, m.confirmed.checksum()) != (seq, sum) {
                    self.differed += 1;
                    return vec![ToServer::Fetch { board }];
                }
            }
            FromServer::BoardGone { board, .. } => {
                if let Some(c) = self.boards.get_mut(&board) {
                    c.gone = true;
                }
            }
            FromServer::UnknownBoard { board } => self.unknown.push(board),
            FromServer::Reply { number, said } => drop(self.replies.insert(number, said)),
            FromServer::Ready => {
                self.ready = true;
                return self.boards.iter().filter(|(_, c)| !c.gone).flat_map(|(b, _)| self.resend(b)).collect();
            }
            end => self.ended = Some(end),
        }
        vec![]
    }

    fn loaded(&mut self) -> Vec<ToServer> {
        let Some(l) = self.loading.take_if(|l| l.pages == 0) else { return vec![] };
        let board = l.space.ctx.board.id.clone();
        let mut back = Vec::new();
        match self.boards.get_mut(&board) {
            Some(c) => {
                let was_gone = std::mem::take(&mut c.gone);
                c.mirror.replace(*l.space, l.seq);
                c.last = l.last;
                if was_gone {
                    back = self.resend(&board);
                }
            }
            None => {
                let mirror = Mirror::open(&self.me, *l.space, l.seq, vec![]);
                self.boards.insert(board.clone(), Copy { mirror, last: l.last, gone: false });
            }
        }
        if l.parted {
            self.parted += 1;
            let pending = &self.boards[&board].mirror.pending;
            let again = self.sent.iter().filter(|(b, c)| *b == board && !pending.iter().any(|p| p.id == c.id));
            back.extend(again.map(|(_, c)| ToServer::Change { board: board.clone(), change: Box::new(Change { seen: 0, ..c.clone() }) }));
        }
        back
    }
}
