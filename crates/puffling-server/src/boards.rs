//! The boards: each is stored as it once was, plus the changes since.
use crate::db::{Error, no, time};
use jiff::{SignedDuration, Timestamp};
use kanban_core::activity::{KEEP_DAYS, KEEP_ENTRIES};
use kanban_core::ops::BoardCtx;
use kanban_core::shelf::Memory;
use kanban_core::sync::change::{Change, Named};
use kanban_core::sync::fit::Refusal;
use kanban_core::sync::referee::{Answer, Numbered, Records, Referee};
use kanban_core::sync::space::Space;
use kanban_core::sync::wire::{DeletedBoard, Have, MAX_PAGE};
use rusqlite::{Connection, OptionalExtension, params};
use std::collections::{HashMap, HashSet};

/// Changes after which a board is stored whole again.
const SAVE_EVERY: u64 = 100;
const DELETED_DAYS: i64 = 30;

#[derive(Debug, PartialEq)]
pub enum Missed {
    News(Vec<Numbered>),
    Whole { parted: bool },
    Gone { by: Option<String> },
    Unknown,
}

pub struct Whole {
    pub space: Space,
    pub seq: u64,
    /// The id of change `seq`.
    pub last: Option<String>,
}

#[derive(Default)]
pub struct Boards {
    loaded: HashMap<String, Referee<Memory>>,
}

/// Earlier answers of one board.
struct Book<'a> {
    db: &'a Connection,
    board: &'a str,
}

/// For undoing. Where the database can't be read, there's nothing to undo, or it's already undone.
impl Records for Book<'_> {
    fn answer(&self, id: &str) -> Option<(String, Option<Answer>)> {
        let sql = "SELECT who, answer FROM changes WHERE board = ?1 AND id = ?2";
        let (who, answer): (_, Option<String>) = self.db.query_row(sql, [self.board, id], |r| Ok((r.get(0)?, r.get(1)?))).ok()?;
        Some((who, answer.and_then(|a| serde_json::from_str(&a).ok())))
    }
    fn undone(&self, id: &str) -> bool {
        let sql = "SELECT EXISTS(SELECT 1 FROM changes WHERE board = ?1 AND undoes = ?2 AND seq IS NOT NULL)";
        self.db.query_row(sql, [self.board, id], |r| r.get(0)).unwrap_or(true)
    }
}

/// Whether people have it: it's complete and not deleted.
fn live(db: &Connection, board: &str) -> Result<bool, Error> {
    Ok(db.query_row("SELECT EXISTS(SELECT 1 FROM boards WHERE id = ?1 AND ready AND deleted_at IS NULL)", [board], |r| r.get(0))?)
}

pub fn list(db: &Connection) -> Result<Vec<String>, Error> {
    let mut q = db.prepare("SELECT id FROM boards WHERE ready AND deleted_at IS NULL ORDER BY rowid")?;
    Ok(q.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?)
}

pub fn deleted(db: &Connection) -> Result<Vec<DeletedBoard>, Error> {
    let mut q = db.prepare("SELECT id, deleted_name, deleted_at FROM boards WHERE deleted_at IS NOT NULL AND space <> '' ORDER BY deleted_at DESC")?;
    Ok(q.query_map([], |r| Ok(DeletedBoard { id: r.get(0)?, name: r.get(1)?, at: time(r.get(2)?) }))?.collect::<Result<_, _>>()?)
}

fn id_of(db: &Connection, board: &str, seq: u64) -> Result<Option<String>, Error> {
    Ok(db.query_row("SELECT id FROM changes WHERE board = ?1 AND seq = ?2", params![board, seq], |r| r.get(0)).optional()?)
}

/// The changes after `seq`, or `None` if one of them was thrown away.
fn after(db: &Connection, board: &str, seq: u64) -> Result<Option<Vec<Numbered>>, Error> {
    let mut q = db.prepare("SELECT answer FROM changes WHERE board = ?1 AND seq > ?2 ORDER BY seq")?;
    let mut news = Vec::new();
    for answer in q.query_map(params![board, seq], |r| r.get::<_, Option<String>>(0))? {
        match answer?.map(|a| serde_json::from_str(&a)).transpose()? {
            Some(Answer::Done { numbered, .. }) => news.push(*numbered),
            _ => return Ok(None),
        }
    }
    Ok(Some(news))
}

/// What a computer needs to be where the board is now.
pub fn since(db: &Connection, have: &Have) -> Result<Missed, Error> {
    let sql = "SELECT seq, deleted_at IS NULL, deleted_by FROM boards WHERE id = ?1 AND ready";
    let row = db.query_row(sql, [&have.board], |r| Ok((r.get::<_, u64>(0)?, r.get::<_, bool>(1)?, r.get::<_, Option<String>>(2)?)));
    let Some((seq, live, by)) = row.optional()? else { return Ok(Missed::Unknown) };
    if !live {
        return Ok(Missed::Gone { by });
    }
    if have.seq > seq || id_of(db, &have.board, have.seq)? != have.last {
        return Ok(Missed::Whole { parted: true });
    }
    Ok(after(db, &have.board, have.seq)?.map_or(Missed::Whole { parted: false }, Missed::News))
}

impl Boards {
    fn load(&mut self, db: &Connection, board: &str) -> Result<&mut Referee<Memory>, Error> {
        if !self.loaded.contains_key(board) {
            let damaged = |why: String| Error::Damaged(board.into(), why);
            let sql = "SELECT space, space_seq, seq FROM boards WHERE id = ?1 AND ready";
            let (space, mut seq, to): (String, u64, u64) = db.query_row(sql, [board], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
            let mut space: Space = serde_json::from_str(&space)?;
            let news = after(db, board, seq)?.ok_or_else(|| damaged("a change is missing".into()))?;
            for n in news {
                seq += 1;
                if n.seq != seq {
                    return Err(damaged(format!("change {seq} is missing")));
                }
                space.hear(&n).map_err(|_| damaged(format!("change {seq} doesn't fit")))?;
            }
            if seq != to {
                return Err(damaged(format!("it ends at {seq}, not at {to}")));
            }
            self.loaded.insert(board.into(), Referee::new(space, seq));
        }
        self.loaded.get_mut(board).ok_or_else(|| Error::Damaged(board.into(), "not loaded".into()))
    }

    pub fn whole(&mut self, db: &Connection, board: &str) -> Result<Whole, Error> {
        let r = self.load(db, board)?;
        Ok(Whole { space: r.space.clone(), seq: r.seq, last: id_of(db, board, r.seq)? })
    }

    pub fn checksum(&mut self, db: &Connection, board: &str) -> Result<(u64, String), Error> {
        let r = self.load(db, board)?;
        Ok((r.seq, r.space.checksum()))
    }

    /// Decides about a change and stores the answer. `true`: it's new and counts, so everyone must hear of it.
    /// `None`: the board isn't there, but may come back.
    pub fn take(&mut self, db: &mut Connection, board: &str, change: Change, who: &str, now: Timestamp) -> Result<Option<(Answer, bool)>, Error> {
        if !live(db, board)? {
            return Ok(None);
        }
        let (id, undoes) = (change.id.clone(), change.undoes.clone());
        // Asked here as well, as an error must not look like a new change.
        let sql = "SELECT who, answer FROM changes WHERE board = ?1 AND id = ?2";
        let known = db.query_row(sql, [board, &id], |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?))).optional()?;
        let mut answer = self.load(db, board)?.take(change, who, now, &Book { db, board });
        if known.is_some() {
            return Ok(Some((answer, false)));
        }
        let mut text = serde_json::to_string(&answer)?;
        if serde_json::from_str::<Answer>(&text).is_err() {
            // Stored like this, the board could never be opened again.
            self.loaded.remove(board);
            answer = Answer::Refused(Refusal::Invalid("that change can't be stored".into()));
            text = serde_json::to_string(&answer)?;
        }
        let seq = if let Answer::Done { numbered, .. } = &answer { Some(numbered.seq) } else { None };
        let mut store = || -> Result<(), Error> {
            let tx = db.transaction()?;
            let row = params![board, id, who, seq, now.as_second(), undoes, text];
            tx.execute("INSERT INTO changes VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)", row)?;
            if let Some(seq) = seq {
                tx.execute("UPDATE boards SET seq = ?2 WHERE id = ?1", params![board, seq])?;
            }
            Ok(tx.commit()?)
        };
        if let Err(e) = store() {
            // What's in memory is ahead of what's stored: forget it.
            self.loaded.remove(board);
            return Err(e);
        }
        if seq.is_some_and(|s| s % SAVE_EVERY == 0) {
            self.save_or_say(db, board);
        }
        Ok(Some((answer, seq.is_some())))
    }

    fn save(&self, db: &Connection, board: &str) -> Result<(), Error> {
        if let Some(r) = self.loaded.get(board) {
            let sql = "UPDATE boards SET space = ?2, space_seq = ?3 WHERE id = ?1 AND space_seq < ?3";
            db.execute(sql, params![board, serde_json::to_string(&r.space)?, r.seq])?;
        }
        Ok(())
    }

    /// Nothing is lost if it fails: the changes are stored.
    fn save_or_say(&self, db: &Connection, board: &str) {
        if let Err(e) = self.save(db, board) {
            eprintln!("board {board} couldn't be stored whole: {e}");
        }
    }

    pub fn save_all(&self, db: &Connection) {
        self.loaded.keys().for_each(|b| self.save_or_say(db, b));
    }

    /// Starts or goes on with a new board. Gives the ids of the pages it already has: an id stands for one text.
    pub fn start(&self, db: &Connection, ctx: BoardCtx, pages: Vec<Named>, files: Vec<Named>, who: &str, now: Timestamp) -> Result<Vec<String>, Error> {
        let id = ctx.board.id.clone();
        let sql = "SELECT made_by = ?2 AND deleted_at IS NULL, ready FROM boards WHERE id = ?1";
        match db.query_row(sql, [&id, who], |r| Ok((r.get::<_, bool>(0)?, r.get::<_, bool>(1)?))).optional()? {
            Some((false, _)) => return no("there's already a board with that id"),
            // It was finished, but its maker didn't hear so.
            Some((_, true)) => return Ok(pages.into_iter().map(|p| p.id).collect()),
            _ => {}
        }
        let draft = serde_json::to_string(&(&ctx, &pages, &files))?;
        let empty = pages.iter().map(|p| (p.clone(), String::new())).collect();
        Space::received(ctx, empty, files).map_err(refused)?;
        let sql = "INSERT INTO boards(id, space, made_at, made_by) VALUES (?1, ?2, ?3, ?4) ON CONFLICT(id) DO UPDATE SET space = ?2";
        db.execute(sql, params![id, draft, now.as_second(), who])?;
        let mut q = db.prepare("SELECT id FROM board_pages WHERE board = ?1")?;
        let have: HashSet<String> = q.query_map([&id], |r| r.get(0))?.collect::<Result<_, _>>()?;
        Ok(pages.into_iter().map(|p| p.id).filter(|p| have.contains(p)).collect())
    }

    pub fn page(&self, db: &Connection, board: &str, id: &str, text: &str, who: &str) -> Result<(), Error> {
        let sql = "SELECT space FROM boards WHERE id = ?1 AND made_by = ?2 AND NOT ready";
        let Some(draft) = db.query_row(sql, [board, who], |r| r.get::<_, String>(0)).optional()? else { return no("that board isn't being made") };
        let (_, pages, _): (BoardCtx, Vec<Named>, Vec<Named>) = serde_json::from_str(&draft)?;
        if !pages.iter().any(|p| p.id == id) {
            return no("that page isn't on the board");
        }
        if text.len() > MAX_PAGE {
            return no("a page can't be over 5 MB");
        }
        db.execute("INSERT OR REPLACE INTO board_pages VALUES (?1, ?2, ?3)", [board, id, text])?;
        Ok(())
    }

    /// Now it's a board like the others. `false`: it already was.
    pub fn finish(&self, db: &mut Connection, board: &str, who: &str) -> Result<bool, Error> {
        let sql = "SELECT space, ready FROM boards WHERE id = ?1 AND made_by = ?2 AND deleted_at IS NULL";
        let row = db.query_row(sql, [board, who], |r| Ok((r.get::<_, String>(0)?, r.get::<_, bool>(1)?)));
        let Some((draft, ready)) = row.optional()? else { return no("that board isn't being made") };
        if ready {
            return Ok(false);
        }
        let (ctx, pages, files): (BoardCtx, Vec<Named>, Vec<Named>) = serde_json::from_str(&draft)?;
        let mut texts = Vec::new();
        for p in pages {
            let text = db.query_row("SELECT text FROM board_pages WHERE board = ?1 AND id = ?2", [board, &p.id], |r| r.get(0)).optional()?;
            let Some(text) = text else { return no(&format!("the page “{}” hasn't arrived", p.name)) };
            texts.push((p, text));
        }
        let mut space = Space::received(ctx, texts, files).map_err(refused)?;
        for card in space.ctx.board.columns.iter_mut().flat_map(|c| &mut c.cards).chain(space.ctx.archive.iter_mut().map(|a| &mut a.card)) {
            card.comments.iter_mut().for_each(|c| c.who = Some(who.into()));
            card.last_moved_who = Some(who.into());
        }
        let space = serde_json::to_string(&space)?;
        let tx = db.transaction()?;
        tx.execute("UPDATE boards SET space = ?2, ready = 1 WHERE id = ?1", [board, &space])?;
        tx.execute("DELETE FROM board_pages WHERE board = ?1", [board])?;
        tx.commit()?;
        Ok(true)
    }

    pub fn delete(&mut self, db: &Connection, board: &str, who: &str, now: Timestamp) -> Result<(), Error> {
        if !live(db, board)? {
            return no("that board isn't there");
        }
        let name = self.load(db, board)?.space.ctx.board.name.clone();
        let sql = "UPDATE boards SET deleted_at = ?2, deleted_by = ?3, deleted_name = ?4 WHERE id = ?1";
        db.execute(sql, params![board, now.as_second(), who, name])?;
        Ok(())
    }

    pub fn restore(&self, db: &Connection, board: &str) -> Result<(), Error> {
        let sql = "UPDATE boards SET deleted_at = NULL, deleted_by = NULL, deleted_name = NULL WHERE id = ?1 AND deleted_at IS NOT NULL AND space <> ''";
        if db.execute(sql, [board])? == 0 { no("that board can't be brought back") } else { Ok(()) }
    }

    /// Throws away what's too old: answers, deleted boards, and boards that were never finished. Of a deleted one the
    /// row stays, so that it's never taken for one the server doesn't know.
    pub fn trim(&mut self, db: &mut Connection, now: Timestamp) -> Result<(), Error> {
        self.trim_to(db, now, KEEP_ENTRIES as u64)
    }

    fn trim_to(&mut self, db: &mut Connection, now: Timestamp, entries: u64) -> Result<(), Error> {
        let before = |days: i64| (now - SignedDuration::from_hours(24 * days)).as_second();
        let tx = db.transaction()?;
        for table in ["changes", "board_pages"] {
            let sql = format!("DELETE FROM {table} WHERE board IN (SELECT id FROM boards WHERE deleted_at < ?1 OR NOT ready AND made_at < ?2)");
            tx.execute(&sql, [before(DELETED_DAYS), before(1)])?;
        }
        tx.execute("UPDATE boards SET space = '' WHERE deleted_at < ?1", [before(DELETED_DAYS)])?;
        tx.execute("DELETE FROM boards WHERE NOT ready AND made_at < ?1", [before(1)])?;
        tx.commit()?;
        let boards: HashMap<String, u64> = {
            let mut q = db.prepare("SELECT id, seq FROM boards WHERE ready AND space <> ''")?;
            q.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?
        };
        self.loaded.retain(|id, _| boards.contains_key(id));
        let old = "board = ?1 AND answer IS NOT NULL AND at < ?2 AND (seq IS NULL OR seq <= ?3)";
        for (board, seq) in boards {
            let which = params![board, before(KEEP_DAYS), seq.saturating_sub(entries)];
            if db.query_row(&format!("SELECT EXISTS(SELECT 1 FROM changes WHERE {old})"), which, |r| r.get(0))? {
                // The stored board must not need them any more.
                self.load(db, &board)?;
                self.save(db, &board)?;
                db.execute(&format!("UPDATE changes SET answer = NULL WHERE {old}"), which)?;
            }
        }
        Ok(())
    }
}

fn refused(r: Refusal) -> Error {
    Error::No(if let Refusal::Invalid(why) = r { why } else { format!("{r:?}") })
}

#[cfg(test)]
#[path = "boards_tests.rs"]
pub mod tests;
