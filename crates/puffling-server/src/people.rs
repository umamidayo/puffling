//! Who is in the team, with which computers, and the links that let people in.
use crate::db::{Error, no, time};
use jiff::{SignedDuration, Timestamp};
use kanban_core::ids::new_id;
use kanban_core::model::PALETTE;
use kanban_core::sync::wire::{Computer, Invite, Person, Team};
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use sha2::{Digest, Sha256};
use std::fmt::Write;

const MEMBER_LINK: SignedDuration = SignedDuration::from_hours(7 * 24);
const COMPUTER_LINK: SignedDuration = SignedDuration::from_hours(24);

/// Whose key was used.
#[derive(Debug, Clone, PartialEq)]
pub struct Me {
    pub person: String,
    pub computer: String,
    pub owner: bool,
}

#[derive(Debug, PartialEq)]
pub enum Key {
    Unknown,
    Removed,
    Of(Me),
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut s, b| {
        let _ = write!(s, "{b:02x}");
        s
    })
}

/// Only this is stored of a key or a code, so that a copy of the database lets nobody in.
fn hash(secret: &str) -> String {
    hex(&Sha256::digest(secret))
}

fn secret() -> Result<String, Error> {
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes).map_err(|e| std::io::Error::other(e.to_string()))?;
    Ok(hex(&bytes))
}

fn clean(name: &str) -> Result<String, Error> {
    let name = name.trim();
    let fine = !name.is_empty() && name.chars().count() <= 40 && !name.chars().any(char::is_control);
    if fine { Ok(name.into()) } else { no("a name has 1 to 40 characters") }
}

pub fn key(db: &Connection, key: &str) -> Result<Key, Error> {
    let sql = "SELECT p.id, c.id, p.owner, c.gone_at IS NULL AND p.gone_at IS NULL FROM computers c JOIN people p ON p.id = c.person WHERE c.key_hash = ?1";
    let row = db.query_row(sql, [hash(key)], |r| Ok((Me { person: r.get(0)?, computer: r.get(1)?, owner: r.get(2)? }, r.get(3)?)));
    Ok(match row.optional()? {
        None => Key::Unknown,
        Some((_, false)) => Key::Removed,
        Some((me, true)) => Key::Of(me),
    })
}

pub fn seen(db: &Connection, computer: &str, now: Timestamp) -> Result<(), Error> {
    db.execute("UPDATE computers SET seen_at = ?2 WHERE id = ?1", params![computer, now.as_second()])?;
    Ok(())
}

fn here(db: &Connection, person: &str) -> Result<bool, Error> {
    Ok(db.query_row("SELECT EXISTS(SELECT 1 FROM people WHERE id = ?1 AND gone_at IS NULL)", [person], |r| r.get(0))?)
}

pub fn owner(db: &Connection) -> Result<Option<String>, Error> {
    Ok(db.query_row("SELECT id FROM people WHERE owner AND gone_at IS NULL", [], |r| r.get(0)).optional()?)
}

/// The one that the fewest people here have.
fn color(db: &Connection) -> Result<&'static str, Error> {
    let mut q = db.prepare("SELECT color FROM people WHERE gone_at IS NULL")?;
    let taken = q.query_map([], |r| r.get::<_, String>(0))?.collect::<Result<Vec<_>, _>>()?;
    Ok(PALETTE.into_iter().min_by_key(|c| taken.iter().filter(|t| t == c).count()).expect("there are colors"))
}

/// Uses up the link. Gives who they are now and their new key, which only they have from now on.
pub fn join(db: &mut Connection, code: &str, name: &str, computer: &str, now: Timestamp) -> Result<(Me, String), Error> {
    let tx = db.transaction()?;
    let sql = "SELECT id, person, makes_owner FROM invites WHERE code_hash = ?1 AND used_at IS NULL AND until > ?2";
    let row = tx.query_row(sql, params![hash(code), now.as_second()], |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?, r.get::<_, bool>(2)?)));
    // The same words for a wrong, a used and an old one.
    let not_valid = "this link doesn't work any more; ask for a new one";
    let Some((invite, person, makes_owner)) = row.optional()? else { return no(not_valid) };
    if makes_owner && owner(&tx)?.is_some() {
        return no(not_valid);
    }
    let person = match person {
        Some(p) => p,
        None => {
            let id = new_id();
            tx.execute("INSERT INTO people VALUES (?1, ?2, ?3, ?4, NULL, ?5)", params![id, clean(name)?, makes_owner, now.as_second(), color(&tx)?])?;
            id
        }
    };
    let (key, id) = (secret()?, new_id());
    let computer = clean(computer).unwrap_or_else(|_| "Computer".into());
    tx.execute("INSERT INTO computers VALUES (?1, ?2, ?3, ?4, ?5, NULL)", params![id, person, computer, hash(&key), now.as_second()])?;
    tx.execute("UPDATE invites SET used_at = ?2 WHERE id = ?1", params![invite, now.as_second()])?;
    let owner = tx.query_row("SELECT owner FROM people WHERE id = ?1", [&person], |r| r.get(0))?;
    tx.commit()?;
    Ok((Me { person, computer: id, owner }, key))
}

fn link(db: &Connection, by: Option<&str>, person: Option<&str>, makes_owner: bool, now: Timestamp) -> Result<(String, String), Error> {
    let (id, code) = (new_id(), secret()?);
    let until = now + if person.is_some() { COMPUTER_LINK } else { MEMBER_LINK };
    db.execute("INSERT INTO invites VALUES (?1, ?2, ?3, ?4, ?5, ?6, NULL)", params![id, hash(&code), by, person, makes_owner, until.as_second()])?;
    Ok((id, code))
}

/// A link for a new member, or for another computer of `person`. Gives its id and its code.
pub fn invite(db: &Connection, me: &Me, person: Option<&str>, now: Timestamp) -> Result<(String, String), Error> {
    if !me.owner && person != Some(&me.person) {
        return no("only the owner can invite people");
    }
    if let Some(p) = person
        && !here(db, p)?
    {
        return no("they aren't in the team");
    }
    link(db, Some(&me.person), person, false, now)
}

/// For whoever runs the server: the first person in, or the owner on another computer. Older ones stop working.
pub fn owner_link(db: &mut Connection, now: Timestamp) -> Result<String, Error> {
    let tx = db.transaction()?;
    tx.execute("DELETE FROM invites WHERE by IS NULL AND used_at IS NULL", [])?;
    let owner = owner(&tx)?;
    let (_, code) = link(&tx, None, owner.as_deref(), owner.is_none(), now)?;
    tx.commit()?;
    Ok(code)
}

pub fn drop_invite(db: &Connection, me: &Me, id: &str) -> Result<(), Error> {
    let sql = "DELETE FROM invites WHERE id = ?1 AND used_at IS NULL AND (?2 OR person = ?3)";
    if db.execute(sql, params![id, me.owner, me.person])? == 0 { no("that link isn't there any more") } else { Ok(()) }
}

/// Nothing they have works from here on. Their name stays for the history.
pub fn remove_person(db: &mut Connection, me: &Me, id: &str, now: Timestamp) -> Result<(), Error> {
    if !me.owner && id != me.person {
        return no("only the owner can remove people");
    }
    if me.owner && id == me.person {
        return no("hand the team over to someone else first");
    }
    if !here(db, id)? {
        return no("they aren't in the team");
    }
    let tx = db.transaction()?;
    tx.execute("UPDATE people SET gone_at = ?2 WHERE id = ?1", params![id, now.as_second()])?;
    tx.execute("UPDATE computers SET gone_at = ?2 WHERE person = ?1 AND gone_at IS NULL", params![id, now.as_second()])?;
    tx.execute("DELETE FROM invites WHERE (person = ?1 OR by = ?1) AND used_at IS NULL", [id])?;
    tx.commit()?;
    Ok(())
}

pub fn remove_computer(db: &Connection, me: &Me, id: &str, now: Timestamp) -> Result<(), Error> {
    let sql = "UPDATE computers SET gone_at = ?2 WHERE id = ?1 AND gone_at IS NULL AND (?3 OR person = ?4)";
    if db.execute(sql, params![id, now.as_second(), me.owner, me.person])? == 0 { no("that computer isn't there any more") } else { Ok(()) }
}

pub fn hand_over(db: &mut Connection, me: &Me, to: &str) -> Result<(), Error> {
    if !me.owner {
        return no("only the owner can hand the team over");
    }
    if !here(db, to)? {
        return no("they aren't in the team");
    }
    let tx: Transaction = db.transaction()?;
    tx.execute("UPDATE people SET owner = (id = ?1)", [to])?;
    tx.commit()?;
    Ok(())
}

pub fn look(db: &Connection, me: &Me, name: &str, color: &str) -> Result<(), Error> {
    if !PALETTE.contains(&color) {
        return no("there's no such color");
    }
    db.execute("UPDATE people SET name = ?2, color = ?3 WHERE id = ?1", [&me.person, &clean(name)?, color])?;
    Ok(())
}

/// The team as `me` may see it, without the deleted boards.
pub fn team(db: &Connection, me: &Me, now: Timestamp) -> Result<Team, Error> {
    let mut q = db.prepare("SELECT id, name, owner, gone_at IS NOT NULL, color FROM people ORDER BY rowid")?;
    let people = q.query_map([], |r| Ok(Person { id: r.get(0)?, name: r.get(1)?, owner: r.get(2)?, gone: r.get(3)?, color: r.get(4)? }))?.collect::<Result<_, _>>()?;
    let mut q = db.prepare("SELECT id, person, name, seen_at FROM computers WHERE gone_at IS NULL AND (?1 OR person = ?2) ORDER BY rowid")?;
    let computers = q
        .query_map(params![me.owner, me.person], |r| {
            Ok(Computer { id: r.get(0)?, person: r.get(1)?, name: r.get(2)?, seen: r.get::<_, Option<i64>>(3)?.map(time) })
        })?
        .collect::<Result<_, _>>()?;
    let mut q = db.prepare("SELECT id, by, until, person FROM invites WHERE used_at IS NULL AND until > ?1 AND (?2 OR person = ?3) ORDER BY rowid")?;
    let invites = q
        .query_map(params![now.as_second(), me.owner, me.person], |r| Ok(Invite { id: r.get(0)?, by: r.get(1)?, until: time(r.get(2)?), person: r.get(3)? }))?
        .collect::<Result<_, _>>()?;
    Ok(Team { people, computers, invites, deleted: Vec::new() })
}

#[cfg(test)]
#[path = "people_tests.rs"]
mod tests;
