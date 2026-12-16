//! The one database file: opening, upgrading and copying it.
use jiff::Timestamp;
use rusqlite::{Connection, OptionalExtension};
use std::path::Path;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("database: {0}")]
    Db(#[from] rusqlite::Error),
    /// Without the reason, which could quote from a board.
    #[error("stored data can't be read")]
    Json(#[from] serde_json::Error),
    #[error("{0}")]
    Io(#[from] std::io::Error),
    #[error("this data was written by a newer puffling-server (format {0}); update this one")]
    Newer(usize),
    #[error("board {0} can't be rebuilt: {1}")]
    Damaged(String, String),
    /// A request that isn't allowed or makes no sense, with the reason for whoever sent it.
    #[error("{0}")]
    No(String),
}

pub fn no<T>(why: &str) -> Result<T, Error> {
    Err(Error::No(why.into()))
}

/// Number n brings data of format n to format n + 1. The last one's result is `wire::FORMAT`.
const UPGRADES: &[&str] = &["
    CREATE TABLE meta(key TEXT PRIMARY KEY, value TEXT NOT NULL);
    CREATE TABLE people(id TEXT PRIMARY KEY, name TEXT NOT NULL, owner INTEGER NOT NULL, joined_at INTEGER NOT NULL, gone_at INTEGER,
        color TEXT NOT NULL);
    CREATE TABLE computers(id TEXT PRIMARY KEY, person TEXT NOT NULL, name TEXT NOT NULL, key_hash TEXT NOT NULL UNIQUE,
        seen_at INTEGER, gone_at INTEGER);
    CREATE TABLE invites(id TEXT PRIMARY KEY, code_hash TEXT NOT NULL UNIQUE, by TEXT, person TEXT, makes_owner INTEGER NOT NULL,
        until INTEGER NOT NULL, used_at INTEGER);
    -- Until `ready`, `space` is what was sent to start it: the board, and its pages' and files' names.
    CREATE TABLE boards(id TEXT PRIMARY KEY, space TEXT NOT NULL, space_seq INTEGER NOT NULL DEFAULT 0, seq INTEGER NOT NULL DEFAULT 0,
        made_at INTEGER NOT NULL, made_by TEXT NOT NULL, ready INTEGER NOT NULL DEFAULT 0,
        deleted_at INTEGER, deleted_by TEXT, deleted_name TEXT);
    CREATE TABLE board_pages(board TEXT NOT NULL, id TEXT NOT NULL, text TEXT NOT NULL, PRIMARY KEY(board, id));
    -- `seq` NULL: refused. `answer` NULL: thrown away; the id stays, so that the change never counts again.
    CREATE TABLE changes(board TEXT NOT NULL, id TEXT NOT NULL, who TEXT NOT NULL, seq INTEGER, at INTEGER NOT NULL,
        undoes TEXT, answer TEXT, PRIMARY KEY(board, id));
    CREATE UNIQUE INDEX changes_seq ON changes(board, seq) WHERE seq IS NOT NULL;
    CREATE INDEX changes_undoes ON changes(board, undoes) WHERE undoes IS NOT NULL AND seq IS NOT NULL;
"];

pub fn open(folder: &Path) -> Result<Connection, Error> {
    open_as(folder, UPGRADES)
}

fn open_as(folder: &Path, upgrades: &[&str]) -> Result<Connection, Error> {
    std::fs::create_dir_all(folder)?;
    let mut db = Connection::open(folder.join("puffling.db"))?;
    // Commands such as `owner-link` use the file while the server runs.
    db.busy_timeout(std::time::Duration::from_secs(10))?;
    let format: usize = db.pragma_query_value(None, "user_version", |r| r.get(0))?;
    if format > upgrades.len() {
        return Err(Error::Newer(format));
    }
    db.pragma_update(None, "journal_mode", "WAL")?;
    // An answered change survives a power cut.
    db.pragma_update(None, "synchronous", "FULL")?;
    if format == upgrades.len() {
        return Ok(db);
    }
    if format > 0 {
        copy(&db, &folder.join("backups").join(format!("before-format-{}.db", upgrades.len())))?;
    }
    let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    for sql in &upgrades[format..] {
        tx.execute_batch(sql)?;
    }
    tx.pragma_update(None, "user_version", upgrades.len())?;
    tx.commit()?;
    Ok(db)
}

/// A whole, tidy copy, also while the database is in use. `to` is there only once it's complete.
pub fn copy(db: &Connection, to: &Path) -> Result<(), Error> {
    if let Some(dir) = to.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let part = to.with_extension("part");
    let _ = std::fs::remove_file(&part);
    db.execute("VACUUM INTO ?1", [part.to_string_lossy()])?;
    std::fs::OpenOptions::new().write(true).open(&part)?.sync_all()?;
    std::fs::rename(&part, to)?;
    Ok(())
}

pub fn meta(db: &Connection, key: &str) -> Result<Option<String>, Error> {
    Ok(db.query_row("SELECT value FROM meta WHERE key = ?1", [key], |r| r.get(0)).optional()?)
}

pub fn set_meta(db: &Connection, key: &str, value: Option<&str>) -> Result<(), Error> {
    match value {
        Some(v) => db.execute("INSERT OR REPLACE INTO meta VALUES (?1, ?2)", [key, v])?,
        None => db.execute("DELETE FROM meta WHERE key = ?1", [key])?,
    };
    Ok(())
}

pub fn time(secs: i64) -> Timestamp {
    Timestamp::from_second(secs).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_format_is_the_one_in_messages() {
        assert_eq!(UPGRADES.len(), kanban_core::sync::wire::FORMAT as usize);
    }

    #[test]
    fn a_newer_database_is_refused() {
        let d = tempfile::tempdir().unwrap();
        open(d.path()).unwrap().pragma_update(None, "user_version", 99).unwrap();
        assert!(matches!(open(d.path()), Err(Error::Newer(99))));
    }

    #[test]
    fn an_older_database_is_backed_up_before_its_upgrade() {
        let newer = [UPGRADES[0], "DELETE FROM meta"];
        let d = tempfile::tempdir().unwrap();
        set_meta(&open(d.path()).unwrap(), "a", Some("b")).unwrap();
        let db = open_as(d.path(), &newer).unwrap();
        assert_eq!(meta(&db, "a").unwrap(), None);
        let old = Connection::open(d.path().join("backups/before-format-2.db")).unwrap();
        assert_eq!(meta(&old, "a").unwrap().as_deref(), Some("b"));
        assert_eq!(old.pragma_query_value(None, "user_version", |r| r.get::<_, usize>(0)).unwrap(), 1);
        // Without a backup, no upgrade.
        let d = tempfile::tempdir().unwrap();
        set_meta(&open(d.path()).unwrap(), "a", Some("b")).unwrap();
        std::fs::write(d.path().join("backups"), "in the way").unwrap();
        assert!(open_as(d.path(), &newer).is_err());
        assert_eq!(meta(&open(d.path()).unwrap(), "a").unwrap().as_deref(), Some("b"));
    }
}
