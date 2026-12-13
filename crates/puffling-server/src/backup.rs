//! A copy of the database every day, and checking one.
use crate::boards::Boards;
use crate::db::{self, Error, no};
use crate::desk::{Desk, Letter};
use jiff::{Timestamp, tz::TimeZone};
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
    let said = check(file)?;
    let part = folder.join("puffling.part");
    std::fs::copy(file, &part)?;
    std::fs::OpenOptions::new().write(true).open(&part)?.sync_all()?;
    let aside = format!("replaced-{}.db", now.as_second());
    // The newest changes can still be in the files beside it, which would also damage the backup if they stayed.
    for end in ["-wal", "-shm", ""] {
        let from = folder.join(format!("puffling.db{end}"));
        if from.exists() {
            std::fs::rename(from, folder.join(format!("{aside}{end}")))?;
        }
    }
    std::fs::rename(part, folder.join("puffling.db"))?;
    Ok(format!("{said}\nIt's in place. What was there before is kept as {aside}. Look through the list of people: \
        someone removed since this backup is back in."))
}

/// Opens a copy of it like the server would, and builds every board.
pub fn check(file: &Path) -> Result<String, Error> {
    let folder = std::env::temp_dir().join(format!("puffling-check-{}", std::process::id()));
    std::fs::create_dir_all(&folder)?;
    let said = std::fs::copy(file, folder.join("puffling.db")).map_err(Error::from).and_then(|_| look(&folder));
    let _ = std::fs::remove_dir_all(&folder);
    said
}

fn look(folder: &Path) -> Result<String, Error> {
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
    let mut said = format!("This backup is whole. People: {people}. Last change: {}", last.map_or("none".into(), |t| db::time(t).to_string()));
    let mut q = db.prepare("SELECT id, deleted_at IS NOT NULL FROM boards WHERE ready ORDER BY rowid")?;
    for row in q.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, bool>(1)?)))? {
        let (id, deleted) = row?;
        let space = Boards::default().whole(&db, &id)?.space;
        let cards: usize = space.ctx.board.columns.iter().map(|c| c.cards.len()).sum();
        let deleted = if deleted { " (deleted)" } else { "" };
        let _ = write!(said, "\n  {}{deleted}: {cards} cards, {} pages", space.ctx.board.name, space.shelf.pages.len());
    }
    Ok(said)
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
        assert!(matches!(check(&file), Err(Error::Damaged(..))));
        assert!(check(Path::new("nowhere.db")).is_err());
    }
}
