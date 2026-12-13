//! A copy of the database every day, and checking one.
use crate::boards::Boards;
use crate::db::{self, Error, no};
use crate::desk::{Desk, Letter};
use jiff::{Timestamp, tz::TimeZone};
use kanban_core::ids::new_id;
use std::fmt::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

const KEPT: usize = 14;

/// Backups made by the day, oldest first.
fn made(folder: &Path) -> Vec<PathBuf> {
    let files = std::fs::read_dir(folder.join("backups")).into_iter().flatten().flatten().map(|f| f.path());
    let mut made: Vec<PathBuf> = files.filter(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("puffling-") && n.ends_with(".db"))).collect();
    made.sort();
    made
}

fn name(now: Timestamp) -> String {
    format!("puffling-{}.db", TimeZone::UTC.to_datetime(now).date())
}

/// `false`: there's already one of today.
fn backup(folder: &Path, now: Timestamp) -> Result<bool, Error> {
    let to = folder.join("backups").join(name(now));
    if to.exists() {
        return Ok(false);
    }
    db::copy(&db::open(folder)?, &to)?;
    let made = made(folder);
    for old in &made[..made.len().saturating_sub(KEPT)] {
        std::fs::remove_file(old)?;
    }
    Ok(true)
}

/// Looks every hour, so a failed one is tried again soon. Never ends.
pub async fn every_day(folder: PathBuf, desk: Desk) {
    let mut hour = tokio::time::interval(Duration::from_secs(3600));
    loop {
        hour.tick().await;
        let folder = folder.clone();
        match tokio::task::spawn_blocking(move || backup(&folder, Timestamp::now())).await {
            Ok(Ok(true)) => drop(desk.send(Letter::Trim).await),
            Ok(Ok(false)) => {}
            Ok(Err(e)) => eprintln!("no backup was made: {e}"),
            Err(_) => eprintln!("no backup was made"),
        }
    }
}

/// Puts a backup in place of what's there, which is set aside. The server must not be running.
pub fn restore(folder: &Path, file: &Path, now: Timestamp) -> Result<String, Error> {
    let (said, _) = look_at(file)?;
    let part = folder.join("puffling.part");
    std::fs::copy(file, &part)?;
    std::fs::OpenOptions::new().write(true).open(&part)?.sync_all()?;
    let aside = format!("replaced-{}.db", now.as_second());
    let there = folder.join("puffling.db");
    if there.exists() {
        // After a hard stop the newest changes are in a file beside it: opening and closing it brings them in.
        drop(db::open(folder).inspect_err(|e| eprintln!("what's there now can't be opened: {e}")));
        std::fs::copy(&there, folder.join(&aside))?;
        for end in ["-wal", "-shm"] {
            let beside = folder.join(format!("puffling.db{end}"));
            if beside.exists() {
                // It would damage the backup.
                std::fs::rename(beside, folder.join(format!("{aside}{end}")))?;
            }
        }
    }
    // In one step, so that there's always one or the other.
    std::fs::rename(part, there)?;
    Ok(format!("{said}\nIt's in place. What was there before is kept as {aside}. Look through the list of people: \
        someone removed since this backup is back in."))
}

/// An error if anything in it can't be opened.
pub fn check(file: &Path) -> Result<String, Error> {
    match look_at(file)? {
        (said, 0) => Ok(said),
        (said, _) => Err(Error::No(said)),
    }
}

/// Opens a copy of it like the server would, and builds every board. Gives how many can't be.
fn look_at(file: &Path) -> Result<(String, usize), Error> {
    let folder = std::env::temp_dir().join(format!("puffling-check-{}", new_id()));
    std::fs::create_dir_all(&folder)?;
    let said = std::fs::copy(file, folder.join("puffling.db")).map_err(Error::from).and_then(|_| look(&folder));
    let _ = std::fs::remove_dir_all(&folder);
    said
}

fn look(folder: &Path) -> Result<(String, usize), Error> {
    let db = db::open(folder)?;
    let whole: String = db.query_row("PRAGMA integrity_check", [], |r| r.get(0))?;
    if whole != "ok" {
        return no("the file is damaged");
    }
    let people: u32 = db.query_row("SELECT count(*) FROM people WHERE gone_at IS NULL", [], |r| r.get(0))?;
    if people == 0 {
        return no("there's no team in it");
    }
    let last: Option<i64> = db.query_row("SELECT max(at) FROM changes", [], |r| r.get(0))?;
    let mut said = format!("People: {people}. Last change: {}", last.map_or("none".into(), |t| db::time(t).to_string()));
    let mut damaged = 0;
    let mut q = db.prepare("SELECT id, deleted_at IS NOT NULL FROM boards WHERE ready AND space <> '' ORDER BY rowid")?;
    for row in q.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, bool>(1)?)))? {
        let (id, deleted) = row?;
        let Ok(space) = Boards::default().whole(&db, &id).map(|w| w.space) else {
            damaged += 1;
            let _ = write!(said, "\n  {id}: can't be opened");
            continue;
        };
        let cards: usize = space.ctx.board.columns.iter().map(|c| c.cards.len()).sum();
        let deleted = if deleted { " (deleted)" } else { "" };
        let _ = write!(said, "\n  {}{deleted}: {cards} cards, {} pages", space.ctx.board.name, space.shelf.pages.len());
    }
    let first = if damaged == 0 { "This backup is whole.".into() } else { format!("Boards in this backup that are damaged: {damaged}.") };
    Ok((format!("{first} {said}"), damaged))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::boards::tests::{board, guide};
    use crate::people;
    use jiff::SignedDuration;

    #[test]
    fn fourteen_backups_stay() {
        let d = tempfile::tempdir().unwrap();
        db::open(d.path()).unwrap();
        std::fs::create_dir_all(d.path().join("backups")).unwrap();
        std::fs::write(d.path().join("backups/before-format-2.db"), "kept").unwrap();
        let day = |n: i64| Timestamp::UNIX_EPOCH + SignedDuration::from_hours(24 * n);
        for n in 0..20 {
            assert!(backup(d.path(), day(n)).unwrap());
            assert!(!backup(d.path(), day(n) + SignedDuration::from_hours(5)).unwrap());
        }
        let made = made(d.path());
        assert_eq!((made.len(), made[0].file_name().unwrap().to_str()), (14, Some(name(day(6)).as_str())));
        assert!(d.path().join("backups/before-format-2.db").exists());
    }

    /// A hard stop leaves the newest changes in a file beside the database.
    #[test]
    fn what_was_there_before_is_kept_whole() {
        let (d, team) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let now = Timestamp::now();
        let mut other = db::open(team.path()).unwrap();
        let code = people::owner_link(&mut other, now).unwrap();
        people::join(&mut other, &code, "Robin", "PC", now).unwrap();
        backup(team.path(), now).unwrap();
        let live = tempfile::tempdir().unwrap();
        let db = db::open(live.path()).unwrap();
        db::set_meta(&db, "a", Some("newest")).unwrap();
        for f in ["puffling.db", "puffling.db-wal"] {
            std::fs::copy(live.path().join(f), d.path().join(f)).unwrap();
        }
        restore(d.path(), &team.path().join("backups").join(name(now)), now).unwrap();
        assert!(people::owner(&db::open(d.path()).unwrap()).unwrap().is_some());
        let aside: Vec<_> = std::fs::read_dir(d.path()).unwrap().map(|f| f.unwrap().path()).filter(|f| f.to_str().unwrap().contains("replaced-")).collect();
        assert_eq!(aside.len(), 1, "{aside:?}");
        assert_eq!(db::meta(&rusqlite::Connection::open(&aside[0]).unwrap(), "a").unwrap().as_deref(), Some("newest"));
    }

    #[test]
    fn a_whole_backup_passes_and_a_damaged_one_doesnt() {
        let d = tempfile::tempdir().unwrap();
        let mut db = db::open(d.path()).unwrap();
        let now = Timestamp::now();
        let code = people::owner_link(&mut db, now).unwrap();
        people::join(&mut db, &code, "Robin", "PC", now).unwrap();
        let b = Boards::default();
        b.start(&db, board("b"), vec![guide()], vec![], "robin", now).unwrap();
        b.page(&db, "b", "guide", &"long text ".repeat(20_000), "robin").unwrap();
        b.finish(&mut db, "b", "robin").unwrap();
        backup(d.path(), now).unwrap();
        let file = d.path().join("backups").join(name(now));
        let before = std::fs::read(&file).unwrap();
        let said = check(&file).unwrap();
        assert!(said.contains("People: 1") && said.contains("Plans: 1 cards, 1 pages"), "{said}");
        assert_eq!(std::fs::read(&file).unwrap(), before);
        // Cut short, as by a full disk.
        std::fs::write(&file, &before[..before.len() / 2]).unwrap();
        assert!(check(&file).is_err());
        // Whole as a file, but a board in it can't be built.
        db.execute("UPDATE boards SET seq = 5", []).unwrap();
        db::copy(&db, &file).unwrap();
        assert!(check(&file).is_err());
        // The other boards are worth going back to.
        let new = tempfile::tempdir().unwrap();
        db::set_meta(&db::open(new.path()).unwrap(), "a", Some("there before")).unwrap();
        let said = restore(new.path(), &file, now).unwrap();
        assert!(said.contains("b: can't be opened"), "{said}");
        assert!(check(Path::new("nowhere.db")).is_err());
    }
}
