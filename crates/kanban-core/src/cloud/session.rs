//! What to do with each message from the server. Who connects only has to carry them.
use super::{ACCOUNT, Account, Cloud, Notice, Stopped, What};
use crate::ids::is_safe;
use crate::model::Author;
use crate::ops::docs::sanitize_title;
use crate::storage::{Lock, save_json};
use crate::store::{Store, StoreError};
use crate::sync::change::{Change, Shelved, Stage};
use crate::sync::mirror::Mirror;
use crate::sync::referee::{Answer, Numbered};
use crate::sync::space::Space;
use crate::sync::wire::{FORMAT, FromServer, Have, Spot, ToServer};
use super::board::Loaded;
use super::gone::Gone;
use jiff::Timestamp;
use serde_json::Value;
use std::collections::{BTreeSet, HashSet};
use std::path::PathBuf;

/// So many messages about a board are written at once. Between them, others get at the board.
const AT_ONCE: usize = 20;

pub struct Session {
    store: Store,
    /// Where it's connected now; kept once the server there has said welcome.
    address: String,
    /// All that was missed has come.
    ready: bool,
    arriving: Option<Arriving>,
    /// Boards asked for again that haven't been right since. Once is enough: one that still differs always will.
    fetched: HashSet<String>,
    /// Boards the server has told about on this connection.
    here: HashSet<String>,
    /// Boards whose changes have to be sent again, although they were sent before.
    again: BTreeSet<String>,
}

struct Arriving {
    space: Box<Space>,
    seq: u64,
    last: Option<String>,
    pages: usize,
    parted: bool,
}

/// What came of some messages.
#[derive(Debug, Default)]
pub struct Heard {
    pub send: Vec<ToServer>,
    /// A new one, to be kept.
    pub key: Option<String>,
    pub replies: Vec<(u64, Result<Value, String>)>,
    /// The connection is over.
    pub end: Option<End>,
    /// A computer, whose it is, and where they are.
    pub places: Vec<(String, String, Option<Spot>)>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum End {
    Moved(String),
    CantJoin(String),
    Stopped(Stopped),
    /// The cloud folder is gone. What wasn't sent is in this file.
    Removed(Option<PathBuf>),
}

/// The address of a server as it's used: encrypted, unless it's this computer.
pub fn address(text: &str) -> Result<String, String> {
    let (scheme, rest) = text.trim().split_once("://").unwrap_or(("https", text.trim()));
    let rest = rest.trim_end_matches('/');
    let host = rest.split('/').next().unwrap_or_default();
    let odd = |c: char| c.is_whitespace() || c.is_control() || "@?#\\\"<>".contains(c);
    if host.is_empty() || rest.contains(odd) {
        return Err("That isn't the address of a server".into());
    }
    let name = if host.starts_with('[') { host.split_inclusive(']').next() } else { host.split(':').next() };
    let here = ["localhost", "127.0.0.1", "[::1]"].contains(&name.unwrap_or_default());
    match scheme.to_ascii_lowercase().as_str() {
        "https" => Ok(format!("https://{rest}")),
        "http" if here => Ok(format!("http://{rest}")),
        "http" => Err("That link isn't encrypted. Ask for one that starts with https://".into()),
        _ => Err("That isn't the address of a server".into()),
    }
}

fn end(m: &FromServer) -> Option<End> {
    Some(match m {
        FromServer::WrongFormat { format } if *format > FORMAT => End::Stopped(Stopped::AppTooOld),
        FromServer::WrongFormat { .. } => End::Stopped(Stopped::ServerTooOld),
        FromServer::UnknownKey => End::Stopped(Stopped::UnknownKey),
        FromServer::Moved { address } => End::Moved(address.clone()),
        FromServer::CantJoin { why } => End::CantJoin(why.clone()),
        _ => return None,
    })
}

/// The board that a message is about, if several such messages can be handled together.
fn about(m: &FromServer) -> Option<&String> {
    match m {
        FromServer::News { board, .. } | FromServer::Answer { board, .. } | FromServer::Checksum { board, .. } => Some(board),
        _ => None,
    }
}

impl Session {
    /// `None`: this computer is in no team.
    pub fn open(dir: PathBuf, aside: PathBuf) -> Result<Option<Session>, StoreError> {
        if !dir.join(ACCOUNT).exists() {
            return Ok(None);
        }
        let store = Store::open_cloud(dir, Author::User, aside)?;
        let mut s = Session {
            address: String::new(), store, ready: false, arriving: None,
            fetched: HashSet::new(), here: HashSet::new(), again: BTreeSet::new(),
        };
        s.address = s.account()?.address;
        Ok(Some(s))
    }

    /// From an invite: the server's address, and the first message to it.
    pub fn join(link: &str, name: &str, computer: &str) -> Result<(String, ToServer), String> {
        let no = || "That isn't an invite link. It has “/join/” in it".to_string();
        let (server, code) = link.trim().split_once("/join/").ok_or_else(no)?;
        let code: String = code.chars().take_while(char::is_ascii_alphanumeric).collect();
        if code.is_empty() {
            return Err(no());
        }
        Ok((address(server)?, ToServer::Join { format: FORMAT, code, name: name.trim().into(), computer: computer.into() }))
    }

    /// The server's first message after `join`. If it's a welcome, this makes the folder, or goes on with the one that's
    /// there. Which team's that was shows once all boards have come.
    pub fn welcomed(dir: PathBuf, aside: PathBuf, address: &str, first: FromServer) -> Result<(Option<Session>, Heard), StoreError> {
        let FromServer::Welcome { me, key, team } = first else {
            return Ok((None, Heard { end: end(&first), ..Heard::default() }));
        };
        let mut before = Vec::new();
        if let Some(old) = Session::open(dir.clone(), aside.clone())? {
            let account = old.account()?;
            before = account.before;
            before.extend(old.cloud().all_boards());
            before.sort();
            before.dedup();
        }
        std::fs::create_dir_all(&dir).map_err(super::io)?;
        save_json(&dir.join(ACCOUNT), &Account { address: address.into(), me, team, stopped: None, before })?;
        Ok((Session::open(dir, aside)?, Heard { key, ..Heard::default() }))
    }

    /// The first message of a new connection to `address`, which is kept if the server there says welcome.
    pub fn hello(&mut self, key: &str, address: &str) -> Result<ToServer, StoreError> {
        (self.ready, self.arriving, self.address) = (false, None, address.into());
        self.fetched.clear();
        self.here.clear();
        self.cloud().forget_gone(Timestamp::now())?;
        Ok(ToServer::Hello { format: FORMAT, key: key.into(), boards: self.have()? })
    }

    /// Deleted boards too: one could have come back, also because the server went back to a backup.
    fn have(&self) -> Result<Vec<Have>, StoreError> {
        let (cloud, Account { me, before, .. }) = (self.cloud(), self.account()?);
        // One that can't be read is left out, and so comes whole. So do those from before a new link: another team's
        // server mustn't hear of them.
        let known = |b: &String| !before.contains(b);
        let boards = cloud.boards().into_iter().filter(known).filter_map(|board| {
            let (seq, last) = cloud.look(&board, &me, |l| (l.mirror.seq, l.last.clone())).ok()?;
            Some(Have { board, seq, last })
        });
        Ok(boards.chain(cloud.gone_boards().into_iter().filter(|g| known(&g.0)).map(|(board, g)| Have { board, seq: g.seq, last: g.last })).collect())
    }

    /// All that was missed has come.
    pub fn is_ready(&self) -> bool {
        self.ready
    }

    fn cloud(&self) -> &Cloud {
        self.store.cloud.as_ref().expect("the folder has an account")
    }

    /// Reads and changes the same folder, and shares what's in memory.
    pub fn store(&self) -> &Store {
        &self.store
    }

    pub fn account(&self) -> Result<Account, StoreError> {
        self.cloud().account()
    }

    pub fn notices(&self) -> Result<Vec<Notice>, StoreError> {
        self.cloud().notices()
    }

    /// A look behind what's shown, for tests.
    pub fn mirror<T>(&self, board: &str, f: impl FnOnce(&Mirror) -> T) -> Result<T, StoreError> {
        self.cloud().look(board, &self.account()?.me, |l| f(&l.mirror))
    }

    /// Takes all messages that are there. After an error, connect again: what wasn't written will come again.
    pub fn hear(&mut self, messages: Vec<FromServer>) -> Result<Heard, StoreError> {
        let mut out = Heard::default();
        let mut rest = messages.into_iter().peekable();
        while let Some(m) = rest.next() {
            if let Some(board) = about(&m).cloned() {
                let mut run = vec![m];
                while run.len() < AT_ONCE
                    && !matches!(run.last(), Some(FromServer::Checksum { .. }))
                    && let Some(next) = rest.next_if(|n| about(n) == Some(&board))
                {
                    run.push(next);
                }
                self.about(&board, run, &mut out)?;
                continue;
            }
            match m {
                FromServer::Welcome { me, key, team } => {
                    let account = Account { address: self.address.clone(), me, team, stopped: None, ..self.account()? };
                    self.cloud().set_account(&account)?;
                    out.key = key.or(out.key);
                }
                FromServer::Team { team } => self.cloud().set_account(&Account { team, ..self.account()? })?,
                FromServer::Board { seq, last, space, pages, parted } => {
                    self.arriving = Some(Arriving { space, seq, last, pages, parted });
                    self.landed()?;
                }
                FromServer::Page { board, id, text } => {
                    if let Some(a) = self.arriving.as_mut().filter(|a| a.space.ctx.board.id == board)
                        && let Some(name) = a.space.known(Shelved::Page, &id).map(|k| k.name.clone())
                    {
                        a.space.shelf.pages.insert(name, text);
                        a.pages = a.pages.saturating_sub(1);
                        self.landed()?;
                    }
                }
                FromServer::BoardGone { board, .. } if is_safe(&board) => {
                    self.here.insert(board.clone());
                    self.cloud().leave(&board, &self.account()?.me)?;
                }
                FromServer::UnknownBoard { board } if is_safe(&board) => self.unknown(&board)?,
                FromServer::Reply { number, said } => out.replies.push((number, said)),
                FromServer::Here { computer, person, spot } if spot.as_ref().is_none_or(|s| is_safe(&s.board)) => out.places.push((computer, person, spot)),
                FromServer::Ready => {
                    self.after_join()?;
                    self.ready = true;
                    self.again.extend(self.cloud().boards());
                }
                // As with a key that isn't known: only one's own server can say so.
                FromServer::Removed if self.account()?.address != self.address => {
                    out.end = Some(End::Stopped(Stopped::UnknownKey));
                    return Ok(out);
                }
                FromServer::Removed => {
                    out.end = Some(End::Removed(self.cloud().leave_all(&self.account()?.me)?));
                    return Ok(out);
                }
                other => {
                    let Some(end) = end(&other) else { continue };
                    let account = self.account()?;
                    // One's own server says so, not one it only pointed to.
                    if let End::Stopped(s) = end
                        && account.address == self.address
                    {
                        self.cloud().set_account(&Account { stopped: Some(s), ..account })?;
                    }
                    out.end = Some(end);
                    return Ok(out);
                }
            }
        }
        if self.ready {
            for board in std::mem::take(&mut self.again) {
                self.sending(&board, true, &mut out.send)?;
            }
        }
        Ok(out)
    }

    /// Changes made here that haven't been sent on this connection.
    pub fn to_send(&mut self) -> Result<Vec<ToServer>, StoreError> {
        let mut out = Vec::new();
        if self.ready {
            let me = self.account()?.me;
            for board in self.cloud().boards() {
                let waits = |l: &Loaded| l.mirror.pending.iter().any(|c| c.stage == Stage::Waiting);
                if self.cloud().look(&board, &me, waits)? {
                    self.sending(&board, false, &mut out)?;
                }
            }
        }
        Ok(out)
    }

    fn sending(&self, board: &str, again: bool, out: &mut Vec<ToServer>) -> Result<(), StoreError> {
        let cloud = self.cloud();
        if cloud.arrived(board) && !cloud.is_unknown(board) {
            let changes = cloud.edit(board, &self.account()?.me, |l| Ok(l.mirror.to_send(again)))?;
            out.extend(changes.into_iter().map(|c| ToServer::Change { board: board.into(), change: Box::new(c) }));
        }
        Ok(())
    }

    fn about(&mut self, board: &str, run: Vec<FromServer>, out: &mut Heard) -> Result<(), StoreError> {
        let (mut news, mut answers, mut sum) = (Vec::<Numbered>::new(), Vec::new(), None);
        for m in run {
            match m {
                FromServer::News { numbered, .. } => news.push(*numbered),
                FromServer::Answer { id, answer, .. } => answers.push((id, answer)),
                FromServer::Checksum { seq, sum: s, .. } => sum = Some((seq, s)),
                _ => {}
            }
        }
        if !is_safe(board) {
            return Ok(());
        }
        let (cloud, me) = (self.cloud(), self.account()?.me);
        let there = !news.is_empty() || sum.is_some();
        if there {
            cloud.back(board, &me)?;
            cloud.set_unknown(board, false)?;
        }
        let same = if cloud.arrived(board) {
            cloud.edit(board, &me, |l| {
                let given = l.given(&news, &me);
                let heard = l.hear(&news).is_ok();
                // If some of it couldn't be taken, the whole board comes, without saying who did what.
                given.into_iter().try_for_each(|what| cloud.tell(Some(board), what))?;
                for (id, answer) in &answers {
                    let text = l.line(id).map(|x| x.text.clone()).unwrap_or_default();
                    if let Some(change) = l.mirror.answered(id, answer) {
                        // Before it's written that the answer came: rather said twice than never.
                        told(l, change, answer, text).into_iter().try_for_each(|what| cloud.tell(Some(board), what))?;
                    }
                }
                Ok(heard && sum.as_ref().is_none_or(|(seq, sum)| l.mirror.seq == *seq && l.mirror.confirmed.checksum() == *sum))
            })?
        } else {
            !there
        };
        if there {
            self.here.insert(board.into());
        }
        if !same {
            if self.fetched.insert(board.into()) {
                out.send.push(ToServer::Fetch { board: board.into() });
            }
        } else if sum.is_some() {
            self.fetched.remove(board);
        }
        Ok(())
    }

    fn landed(&mut self) -> Result<(), StoreError> {
        let Some(a) = self.arriving.take_if(|a| a.pages == 0) else { return Ok(()) };
        let board = a.space.ctx.board.id.clone();
        // Whatever a server says, nothing is written outside the board's folder.
        if !is_safe(&board) || a.space.shelf.pages.keys().any(|t| sanitize_title(t) != *t) {
            return Ok(());
        }
        let (cloud, me) = (self.cloud(), self.account()?.me);
        let was_gone = cloud.back(&board, &me)?;
        cloud.create(&board)?;
        if cloud.look(&board, &me, |_| ()).is_err() {
            cloud.forget_confirmed(&board)?;
        }
        cloud.edit(&board, &me, |l| {
            l.replace(*a.space, a.seq, a.last, a.parted, &me, Timestamp::now());
            Ok(())
        })?;
        cloud.add(&board)?;
        cloud.set_unknown(&board, false)?;
        if was_gone || a.parted {
            self.again.insert(board.clone());
        }
        self.here.insert(board);
        Ok(())
    }

    /// It stays, and nothing is sent for it.
    fn unknown(&self, board: &str) -> Result<(), StoreError> {
        let (cloud, me) = (self.cloud(), self.account()?.me);
        if cloud.arrived(board) && !cloud.is_unknown(board) {
            let name = cloud.look(board, &me, |l| l.mirror.shown.ctx.board.name.clone())?;
            cloud.tell(Some(board), What::NotShared { name })?;
            cloud.set_unknown(board, true)?;
        }
        Ok(())
    }

    /// All boards have come after a new link was used. If none that was here before is among them, those were another
    /// team's.
    fn after_join(&mut self) -> Result<(), StoreError> {
        let account = self.account()?;
        if account.before.is_empty() {
            return Ok(());
        }
        let deleted = |b: &String| account.team.deleted.iter().any(|d| d.id == *b);
        let cloud = self.cloud();
        if account.before.iter().any(|b| self.here.contains(b) || deleted(b)) {
            for board in account.before.iter().filter(|b| !self.here.contains(*b)) {
                if deleted(board) { cloud.leave(board, &account.me)? } else { self.unknown(board)? }
            }
        } else {
            for board in &account.before {
                cloud.leave(board, &account.me)?;
            }
            let unsent = cloud.forget(&account.before)?;
            cloud.tell(None, What::Removed { unsent })?;
        }
        cloud.set_account(&Account { before: Vec::new(), ..account })
    }
}

/// What has to be said about an answer.
fn told(l: &Loaded, change: Change, answer: &Answer, text: String) -> Vec<What> {
    match answer {
        Answer::Refused(why) => {
            // The change it takes back was refused itself; that was said. And one that's on the board did count.
            let moot = change.undoes.as_ref().is_some_and(|t| !l.mirror.log.contains_key(t) && !l.mirror.pending.iter().any(|c| c.id == *t));
            if moot || change.stage == Stage::Heard { vec![] } else { vec![What::Refused { change: Box::new(change), why: why.clone(), text }] }
        }
        Answer::Done { replaced, clashes, renamed, .. } => {
            let mut out = Vec::new();
            for r in replaced {
                out.push(What::Replaced { replaced: Box::new(r.clone()), title: l.mirror.confirmed.card_title(&r.card).unwrap_or_default() });
            }
            if !clashes.is_empty() {
                out.push(What::Clash { change: Box::new(change), parts: clashes.clone() });
            }
            out.extend(renamed.iter().map(|(_, from, to)| What::Renamed { from: from.clone(), to: to.clone() }));
            out
        }
        Answer::Old => vec![],
    }
}

impl Cloud {
    /// Also those that were deleted.
    fn all_boards(&self) -> Vec<String> {
        self.boards().into_iter().chain(self.gone_boards().into_iter().map(|(b, _): (String, Gone)| b)).collect()
    }

    fn mark(&self, board: &str) -> PathBuf {
        self.sync_dir(board).join("unknown")
    }

    /// The server doesn't have this board.
    fn is_unknown(&self, board: &str) -> bool {
        self.mark(board).exists()
    }

    fn set_unknown(&self, board: &str, unknown: bool) -> Result<(), StoreError> {
        if self.is_unknown(board) == unknown {
            return Ok(());
        }
        let _lock = Lock::acquire(&self.dir.join("boards.lock"))?;
        let mark = self.mark(board);
        if unknown { std::fs::write(mark, "") } else { std::fs::remove_file(mark) }.map_err(super::io)
    }
}
