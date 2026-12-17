//! One thread that decides everything, one request at a time, and tells everyone who's connected.
use crate::boards::{self, Boards, Missed};
use crate::db::{self, Error, no};
use crate::people::{self, Key, Me};
use jiff::Timestamp;
use kanban_core::ids::new_id;
use kanban_core::model::Author;
use kanban_core::ops::{CardPatch, Op};
use kanban_core::sync::change::{Change, Shelved, Stage};
use kanban_core::sync::fit::Refusal;
use kanban_core::sync::referee::Answer;
use kanban_core::sync::wire::{Ask, FORMAT, FromServer, Have, MAX_CHANGE, MAX_PARTS, MAX_SPOT, Spot, ToServer};
use rusqlite::Connection;
use serde_json::{Value, json};
use std::collections::{BTreeSet, HashMap};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use tokio::sync::{Notify, mpsc, oneshot};

pub type Conn = u64;
const CHECK_EVERY: u64 = 100;
/// News that may wait for a computer on a slow line, in bytes.
const MAX_WAITING: usize = if cfg!(test) { 1 << 20 } else { 64 << 20 };

pub enum Letter {
    /// The first message of a connection. Without an answer it's over.
    Open { first: ToServer, to: Outbox, done: oneshot::Sender<Conn> },
    /// `size` in bytes, as it came.
    Said { conn: Conn, what: ToServer, size: usize },
    Closed { conn: Conn },
    /// Throws away what's too old.
    Trim,
    /// Comes every few seconds.
    Tick,
    Stop { done: oneshot::Sender<()> },
}

/// A message as JSON; everyone who gets it shares the text.
#[derive(Clone)]
pub struct Sent {
    pub text: Arc<str>,
    news: bool,
}

/// The way to one computer. The line ends once this is dropped and all has been sent, or at once with `cut`.
pub struct Outbox {
    to: mpsc::UnboundedSender<Sent>,
    waiting: Arc<Waiting>,
}

#[derive(Default)]
pub struct Waiting {
    /// News, and whole boards.
    news: AtomicUsize,
    boards: AtomicUsize,
    pub cut: Notify,
}

impl Waiting {
    fn of(&self, s: &Sent) -> &AtomicUsize {
        if s.news { &self.news } else { &self.boards }
    }
    pub fn done(&self, s: &Sent) {
        self.of(s).fetch_sub(s.text.len(), Ordering::Relaxed);
    }
}

pub fn outbox() -> (Outbox, mpsc::UnboundedReceiver<Sent>, Arc<Waiting>) {
    let (to, from) = mpsc::unbounded_channel();
    let waiting = Arc::new(Waiting::default());
    (Outbox { to, waiting: waiting.clone() }, from, waiting)
}

impl Outbox {
    pub fn send(&self, message: &FromServer) {
        self.post(pack(message, false));
    }
    /// `false`: it's too far behind.
    fn post(&self, sent: Option<Sent>) -> bool {
        let Some(sent) = sent else { return false };
        let (news, len) = (sent.news, sent.text.len());
        let before = self.waiting.of(&sent).fetch_add(len, Ordering::Relaxed);
        let _ = self.to.send(sent);
        // One message alone may be as large as it likes.
        !news || before == 0 || before + len <= MAX_WAITING
    }
}

fn pack(message: &FromServer, news: bool) -> Option<Sent> {
    match serde_json::to_string(message) {
        Ok(text) => Some(Sent { text: text.into(), news }),
        Err(e) => {
            eprintln!("a message couldn't be written: {e}");
            None
        }
    }
}

struct Line {
    me: Me,
    to: Outbox,
    /// Whole boards they asked for. Each is sent once the one before has gone out.
    wants: BTreeSet<String>,
    spot: Option<Spot>,
}

struct Room {
    db: Connection,
    boards: Boards,
    lines: HashMap<Conn, Line>,
    last: Conn,
}

#[derive(Clone)]
pub struct Desk(mpsc::Sender<Letter>);

impl Desk {
    /// `false`: the server is stopping.
    pub async fn send(&self, letter: Letter) -> bool {
        self.0.send(letter).await.is_ok()
    }
}

pub fn start(folder: &Path) -> Result<Desk, Error> {
    let mut room = Room { db: db::open(folder)?, boards: Boards::default(), lines: HashMap::new(), last: 0 };
    // Few, as each can be 20 MB: whoever sends more waits.
    let (to, mut from) = mpsc::channel(16);
    std::thread::spawn(move || {
        while let Some(letter) = from.blocking_recv() {
            if let Letter::Stop { done } = letter {
                room.boards.save_all(&room.db);
                // Closing it brings everything into the one file, for whoever copies only that.
                drop(room);
                let _ = done.send(());
                return;
            }
            let conn = match &letter {
                Letter::Said { conn, .. } => Some(*conn),
                _ => None,
            };
            // Whatever someone sends, the others go on.
            let result = catch_unwind(AssertUnwindSafe(|| room.read(letter)));
            let failed = match result {
                Ok(Ok(())) => false,
                Ok(Err(e)) => {
                    eprintln!("{e}");
                    true
                }
                Err(_) => {
                    // A board could be half changed.
                    room.boards = Boards::default();
                    true
                }
            };
            if failed && let Some(conn) = conn {
                room.cut(conn);
            }
        }
    });
    Ok(Desk(to))
}

impl Room {
    fn read(&mut self, letter: Letter) -> Result<(), Error> {
        let now = Timestamp::now();
        if matches!(letter, Letter::Said { .. } | Letter::Tick)
            && let Some(address) = db::meta(&self.db, "moved_to")?
        {
            self.lines.drain().for_each(|(_, l)| l.to.send(&FromServer::Moved { address: address.clone() }));
        }
        match letter {
            Letter::Open { first, to, done } => {
                if let Some((me, key)) = self.greet(&first, &to, now)? {
                    let boards = if let ToServer::Hello { boards, .. } = first { boards } else { vec![] };
                    let conn = self.open(me, key, &boards, to, now)?;
                    if done.send(conn).is_err() {
                        self.lines.remove(&conn);
                    }
                }
            }
            Letter::Said { conn, what, size } => self.said(conn, what, size, now)?,
            Letter::Closed { conn } => {
                if let Some(line) = self.lines.remove(&conn) {
                    self.left(&line);
                    people::seen(&self.db, &line.me.computer, now)?;
                }
            }
            Letter::Trim => self.boards.trim(&mut self.db, now)?,
            Letter::Tick | Letter::Stop { .. } => {}
        }
        self.send_wanted()
    }

    fn send_wanted(&mut self) -> Result<(), Error> {
        let free = |l: &&mut Line| !l.wants.is_empty() && l.to.waiting.boards.load(Ordering::Relaxed) == 0;
        let next: Vec<(Conn, String)> = self.lines.iter_mut().filter(|(_, l)| free(l)).filter_map(|(c, l)| Some((*c, l.wants.pop_first()?))).collect();
        for (conn, board) in next {
            if !boards::list(&self.db)?.contains(&board) {
                continue;
            }
            // They ask when their board turned out to be another one, which can also be after a restore.
            let whole = self.whole(&board, true)?;
            if let Some(line) = self.lines.get(&conn) {
                whole.iter().for_each(|m| line.to.send(m));
            }
        }
        Ok(())
    }

    fn cut(&mut self, conn: Conn) {
        if let Some(line) = self.lines.remove(&conn) {
            line.to.waiting.cut.notify_one();
            self.left(&line);
        }
    }

    /// Tells the others where that computer is now. A new line of it may be there already.
    fn left(&mut self, line: &Line) {
        if line.spot.is_some() {
            let spot = self.lines.values().filter(|l| l.me.computer == line.me.computer).find_map(|l| l.spot.clone());
            self.tell_spot(&line.me, spot);
        }
    }

    fn tell_spot(&mut self, me: &Me, spot: Option<Spot>) {
        let sent = pack(&FromServer::Here { computer: me.computer.clone(), person: me.person.clone(), spot }, true);
        let others = self.lines.iter().filter(|(_, l)| l.me.computer != me.computer);
        let slow: Vec<Conn> = others.filter(|(_, l)| !l.to.post(sent.clone())).map(|(c, _)| *c).collect();
        slow.into_iter().for_each(|c| self.cut(c));
    }

    /// Who it is, with the new key if they just joined. `None`: they were told why not.
    fn greet(&mut self, first: &ToServer, to: &Outbox, now: Timestamp) -> Result<Option<(Me, Option<String>)>, Error> {
        let (ToServer::Hello { format, .. } | ToServer::Join { format, .. }) = first else { return Ok(None) };
        let no = if *format != FORMAT {
            FromServer::WrongFormat { format: FORMAT }
        } else if let Some(address) = db::meta(&self.db, "moved_to")? {
            FromServer::Moved { address }
        } else {
            match first {
                ToServer::Join { code, name, computer, .. } => match people::join(&mut self.db, code, name, computer, now) {
                    Ok((me, key)) => return Ok(Some((me, Some(key)))),
                    Err(Error::No(why)) => FromServer::CantJoin { why },
                    Err(e) => return Err(e),
                },
                ToServer::Hello { key, .. } => match people::key(&self.db, key)? {
                    Key::Of(me) => return Ok(Some((me, None))),
                    Key::Removed => FromServer::Removed,
                    Key::Unknown => FromServer::UnknownKey,
                },
                _ => return Ok(None),
            }
        };
        to.send(&no);
        Ok(None)
    }

    /// Brings a computer up to date. From then on it hears everything.
    fn open(&mut self, me: Me, key: Option<String>, have: &[Have], to: Outbox, now: Timestamp) -> Result<Conn, Error> {
        people::seen(&self.db, &me.computer, now)?;
        let joined = key.is_some();
        to.send(&FromServer::Welcome { me: me.person.clone(), key, team: self.team(&me, now)? });
        let have: HashMap<&str, &Have> = have.iter().map(|h| (h.board.as_str(), h)).collect();
        let live = boards::list(&self.db)?;
        for h in have.values().filter(|h| !live.contains(&h.board)) {
            to.send(&self.gone(h.board.clone())?);
        }
        for board in &live {
            // One broken board doesn't keep anyone from the others.
            if let Err(e) = self.catch_up(board, have.get(board.as_str()).copied(), &to) {
                eprintln!("{e}");
            }
        }
        to.send(&FromServer::Ready);
        for l in self.lines.values().filter(|l| l.spot.is_some() && l.me.computer != me.computer) {
            to.send(&FromServer::Here { computer: l.me.computer.clone(), person: l.me.person.clone(), spot: l.spot.clone() });
        }
        self.last += 1;
        self.lines.insert(self.last, Line { me, to, wants: BTreeSet::new(), spot: None });
        if joined {
            self.tell_team(now)?;
        }
        Ok(self.last)
    }

    fn catch_up(&mut self, board: &str, have: Option<&Have>, to: &Outbox) -> Result<(), Error> {
        let missed = match have {
            Some(h) => boards::since(&self.db, h)?,
            None => Missed::Whole { parted: false },
        };
        match missed {
            Missed::News(news) => {
                for n in news {
                    to.send(&FromServer::News { board: board.into(), numbered: Box::new(n) });
                }
                let (seq, sum) = self.boards.checksum(&self.db, board)?;
                to.send(&FromServer::Checksum { board: board.into(), seq, sum });
            }
            Missed::Whole { parted } => {
                for m in self.whole(board, parted)? {
                    to.send(&m);
                }
            }
            Missed::Gone { by } => to.send(&FromServer::BoardGone { board: board.into(), by }),
            Missed::Unknown => to.send(&FromServer::UnknownBoard { board: board.into() }),
        }
        Ok(())
    }

    /// shortcut: a whole board waits in memory for each computer that gets it; send page by page from the database once
    /// teams have boards of hundreds of MB.
    fn whole(&mut self, board: &str, parted: bool) -> Result<Vec<FromServer>, Error> {
        let (_, sum) = self.boards.checksum(&self.db, board)?;
        let mut w = self.boards.whole(&self.db, board)?;
        let pages: Vec<FromServer> = (w.space.shelf.pages.iter_mut())
            .map(|(name, text)| (name.clone(), std::mem::take(text)))
            .collect::<Vec<_>>()
            .into_iter()
            .filter_map(|(name, text)| {
                let id = w.space.id(Shelved::Page, &name)?.to_string();
                Some(FromServer::Page { board: board.into(), id, text })
            })
            .collect();
        let head = FromServer::Board { seq: w.seq, last: w.last, space: Box::new(w.space), pages: pages.len(), parted };
        let end = FromServer::Checksum { board: board.into(), seq: w.seq, sum };
        Ok(std::iter::once(head).chain(pages).chain([end]).collect())
    }

    /// Whoever is too far behind is cut off, and catches up when they connect again.
    fn tell(&mut self, message: &FromServer) {
        let sent = pack(message, true);
        let slow: Vec<Conn> = self.lines.iter().filter(|(_, l)| !l.to.post(sent.clone())).map(|(c, _)| *c).collect();
        slow.into_iter().for_each(|c| self.cut(c));
    }

    fn team(&self, me: &Me, now: Timestamp) -> Result<kanban_core::sync::wire::Team, Error> {
        let mut team = people::team(&self.db, me, now)?;
        team.deleted = boards::deleted(&self.db)?;
        Ok(team)
    }

    fn tell_team(&mut self, now: Timestamp) -> Result<(), Error> {
        let owner = people::owner(&self.db)?;
        for line in self.lines.values_mut() {
            line.me.owner = owner.as_deref() == Some(&line.me.person);
        }
        for line in self.lines.values() {
            line.to.post(pack(&FromServer::Team { team: self.team(&line.me, now)? }, true));
        }
        Ok(())
    }

    fn said(&mut self, conn: Conn, what: ToServer, size: usize, now: Timestamp) -> Result<(), Error> {
        // Someone who was just removed: what was still on its way doesn't count.
        let Some(me) = self.lines.get(&conn).map(|l| l.me.clone()) else { return Ok(()) };
        let reply = match what {
            ToServer::Change { board, change } if size > MAX_CHANGE => {
                let answer = Answer::Refused(Refusal::Invalid("a change can't be over 20 MB".into()));
                FromServer::Answer { board, id: change.id, answer }
            }
            ToServer::Change { board, change } => {
                let id = change.id.clone();
                match self.take(&board, *change, &me.person, now)? {
                    Some(answer) => FromServer::Answer { board, id, answer },
                    None => self.gone(board)?,
                }
            }
            ToServer::Fetch { board } => {
                if !boards::list(&self.db)?.contains(&board) {
                    self.gone(board)?
                } else {
                    if let Some(line) = self.lines.get_mut(&conn) {
                        line.wants.insert(board);
                    }
                    return Ok(());
                }
            }
            ToServer::Ask { number, what } => {
                let said = self.ask(&me, what, now).map_err(|e| {
                    if !matches!(e, Error::No(_)) {
                        eprintln!("{e}");
                        return "something went wrong on the server".into();
                    }
                    e.to_string()
                });
                FromServer::Reply { number, said }
            }
            ToServer::Here { spot } => {
                let fits = size <= MAX_SPOT && spot.as_ref().is_none_or(|s| boards::list(&self.db).is_ok_and(|all| all.contains(&s.board)));
                if fits && let Some(line) = self.lines.get_mut(&conn) {
                    line.spot.clone_from(&spot);
                    self.tell_spot(&me, spot);
                }
                return Ok(());
            }
            ToServer::Hello { .. } | ToServer::Join { .. } => return no("a second hello"),
        };
        let late = self.lines.get(&conn).is_some_and(|l| !l.to.post(pack(&reply, true)));
        if late {
            self.cut(conn);
        }
        Ok(())
    }

    fn gone(&self, board: String) -> Result<FromServer, Error> {
        let have = Have { board, seq: 0, last: None };
        Ok(match boards::since(&self.db, &have)? {
            Missed::Gone { by } => FromServer::BoardGone { board: have.board, by },
            _ => FromServer::UnknownBoard { board: have.board },
        })
    }

    /// `None`: the board isn't there.
    fn take(&mut self, board: &str, change: Change, who: &str, now: Timestamp) -> Result<Option<Answer>, Error> {
        let Some((answer, new)) = self.boards.take(&mut self.db, board, change, who, now)? else { return Ok(None) };
        if let Answer::Done { numbered, .. } = &answer
            && new
        {
            self.tell(&FromServer::News { board: board.into(), numbered: numbered.clone() });
            if numbered.seq % CHECK_EVERY == 0 {
                let (seq, sum) = self.boards.checksum(&self.db, board)?;
                self.tell(&FromServer::Checksum { board: board.into(), seq, sum });
            }
        }
        Ok(Some(answer))
    }

    fn ask(&mut self, me: &Me, what: Ask, now: Timestamp) -> Result<Value, Error> {
        match what {
            Ask::StartBoard { board, pages, files } => return Ok(json!(self.boards.start(&self.db, *board, pages, files, &me.person, now)?)),
            Ask::Page { board, id, text } => {
                self.boards.page(&self.db, &board, &id, &text, &me.person)?;
                return Ok(Value::Null);
            }
            Ask::FinishBoard { id } => {
                if self.boards.finish(&mut self.db, &id, &me.person)? {
                    self.tell_whole(&id)?;
                }
                return Ok(Value::Null);
            }
            Ask::DeleteBoard { id } => {
                if !me.owner {
                    return no("only the owner can delete boards");
                }
                self.boards.delete(&self.db, &id, &me.person, now)?;
                self.tell(&FromServer::BoardGone { board: id, by: Some(me.person.clone()) });
            }
            Ask::RestoreBoard { id } => {
                if !me.owner {
                    return no("only the owner can bring boards back");
                }
                self.boards.restore(&self.db, &id)?;
                self.take_off_cards(&id, now)?;
                self.tell_whole(&id)?;
            }
            Ask::Invite | Ask::InviteFor { .. } => {
                let person = if let Ask::InviteFor { person } = &what { Some(person.as_str()) } else { None };
                let (id, code) = people::invite(&self.db, me, person, now)?;
                self.tell_team(now)?;
                return Ok(json!({ "id": id, "code": code }));
            }
            Ask::DropInvite { id } => people::drop_invite(&self.db, me, &id)?,
            Ask::RemovePerson { id } => self.remove(me, &id, now)?,
            Ask::Leave => self.remove(me, &me.person, now)?,
            Ask::RemoveComputer { id } => {
                people::remove_computer(&self.db, me, &id, now)?;
                self.hang_up(|m| m.computer == id);
            }
            Ask::HandOver { to } => people::hand_over(&mut self.db, me, &to)?,
            Ask::Look { name, color } => people::look(&self.db, me, &name, &color)?,
        }
        self.tell_team(now)?;
        Ok(Value::Null)
    }

    fn tell_whole(&mut self, board: &str) -> Result<(), Error> {
        let whole = self.whole(board, false)?;
        whole.iter().for_each(|m| self.tell(m));
        Ok(())
    }

    fn hang_up(&mut self, who: impl Fn(&Me) -> bool) {
        let gone: Vec<Line> = self.lines.extract_if(|_, l| who(&l.me)).map(|l| l.1).collect();
        for line in gone {
            line.to.send(&FromServer::Removed);
            self.left(&line);
        }
    }

    fn remove(&mut self, me: &Me, id: &str, now: Timestamp) -> Result<(), Error> {
        people::remove_person(&mut self.db, me, id, now)?;
        self.hang_up(|m| m.person == id);
        for board in boards::list(&self.db)? {
            if let Err(e) = self.take_off_cards(&board, now) {
                eprintln!("{e}");
            }
        }
        Ok(())
    }

    /// Takes everyone who's gone from the cards, in the owner's name.
    fn take_off_cards(&mut self, board: &str, now: Timestamp) -> Result<(), Error> {
        let Some(owner) = people::owner(&self.db)? else { return Ok(()) };
        let me = Me { person: owner.clone(), computer: String::new(), owner: true };
        let gone: Vec<String> = people::team(&self.db, &me, now)?.people.into_iter().filter(|p| p.gone).map(|p| p.id).collect();
        let w = self.boards.whole(&self.db, board)?;
        let ops: Vec<Op> = (w.space.ctx.board.columns.iter().flat_map(|c| &c.cards))
            .filter(|c| c.people.iter().any(|p| gone.contains(p)))
            .map(|c| {
                let left = c.people.iter().filter(|p| !gone.contains(p)).cloned().collect();
                Op::UpdateCard { card_id: c.id.clone(), patch: CardPatch { people: Some(left), ..Default::default() } }
            })
            .collect();
        // Nothing changes in between, so there's nothing to merge with.
        for part in ops.chunks(MAX_PARTS) {
            let change = Change {
                id: new_id(), op: Op::Batch { ops: part.to_vec() }, was: None, seen: u64::MAX, after: vec![], names: vec![],
                at: now, by: Author::User, undoes: None, stage: Stage::Waiting,
            };
            if let Some(Answer::Refused(_)) = self.take(board, change, &owner, now)? {
                eprintln!("board {board}: someone who's gone is still on its cards");
            }
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "desk_tests.rs"]
mod tests;
