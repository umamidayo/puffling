//! Atomic JSON files with a `.bak` copy, and cross-process file locks.
use serde::{Serialize, de::DeserializeOwned};
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

#[derive(Debug, thiserror::Error)]
pub enum StorageError {
    #[error("i/o error: {0}")]
    Io(#[from] std::io::Error),
    #[error("{path} is damaged: {detail}")]
    Corrupt { path: PathBuf, detail: String },
    #[error("{0} not found")]
    NotFound(PathBuf),
}

fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut s = path.as_os_str().to_owned();
    s.push(suffix);
    PathBuf::from(s)
}

/// Write `bytes` to `path` via a temp file + rename. The previous file is kept as `<path>.bak`.
pub fn atomic_write(path: &Path, bytes: &[u8]) -> Result<(), StorageError> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    if path.exists() {
        fs::copy(path, with_suffix(path, ".bak"))?;
    }
    let tmp = with_suffix(path, ".tmp");
    {
        let mut f = File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
    }
    fs::rename(&tmp, path)?;
    Ok(())
}

/// Puts back what was last deleted from `path`.
pub fn restore_from_bin(path: &Path) -> Result<(), String> {
    let items = trash::os_limited::list().map_err(|e| e.to_string())?;
    let Some(newest) = items.into_iter().filter(|i| i.original_path() == path).max_by_key(|i| i.time_deleted) else {
        return Err(format!("“{}” is no longer in the Recycle Bin", path.file_name().unwrap_or_default().to_string_lossy()));
    };
    trash::os_limited::restore_all([newest]).map_err(|e| e.to_string())
}

/// Load JSON from `path`, falling back to `<path>.bak` if the main file doesn't parse.
/// Never writes: a damaged file is left exactly as it is.
pub fn load_json<T: DeserializeOwned>(path: &Path) -> Result<T, StorageError> {
    load_json_checked(path).map(|(v, _)| v)
}

/// Like [`load_json`], also saying whether the value came from `<path>.bak`.
pub fn load_json_checked<T: DeserializeOwned>(path: &Path) -> Result<(T, bool), StorageError> {
    let bytes = match fs::read(path) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Err(StorageError::NotFound(path.into())),
        Err(e) => return Err(e.into()),
    };
    match serde_json::from_slice(&bytes) {
        Ok(v) => Ok((v, false)),
        Err(main_err) => fs::read(with_suffix(path, ".bak"))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .map(|v| (v, true))
            .ok_or(StorageError::Corrupt { path: path.into(), detail: main_err.to_string() }),
    }
}

/// Pretty JSON, written atomically. If the file on disk is damaged, it is set aside as
/// `<path>.corrupt-<unix seconds>` instead of being copied over the good `.bak`.
pub fn save_json<T: Serialize>(path: &Path, value: &T) -> Result<(), StorageError> {
    let bytes = serde_json::to_vec_pretty(value).map_err(std::io::Error::other)?;
    if let Ok(current) = fs::read(path)
        && serde_json::from_slice::<serde::de::IgnoredAny>(&current).is_err()
    {
        let aside = with_suffix(path, &format!(".corrupt-{}", jiff::Timestamp::now().as_second()));
        fs::rename(path, aside)?;
    }
    atomic_write(path, &bytes)
}

/// An exclusive lock on a lock file, shared across processes. Released on drop.
pub struct Lock;

#[must_use = "the lock is released when the guard is dropped"]
pub struct LockGuard {
    _file: File,
}

impl Lock {
    /// Blocks until the lock is free.
    pub fn acquire(lock_path: &Path) -> Result<LockGuard, StorageError> {
        if let Some(dir) = lock_path.parent() {
            fs::create_dir_all(dir)?;
        }
        let file = OpenOptions::new().create(true).truncate(false).write(true).open(lock_path)?;
        file.lock()?; // released when the file handle closes
        Ok(LockGuard { _file: file })
    }

    /// `None`: someone else has it.
    pub fn try_acquire(lock_path: &Path) -> Result<Option<LockGuard>, StorageError> {
        if let Some(dir) = lock_path.parent() {
            fs::create_dir_all(dir)?;
        }
        let file = OpenOptions::new().create(true).truncate(false).write(true).open(lock_path)?;
        match file.try_lock() {
            Ok(()) => Ok(Some(LockGuard { _file: file })),
            Err(fs::TryLockError::WouldBlock) => Ok(None),
            Err(fs::TryLockError::Error(e)) => Err(e.into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn atomic_write_keeps_previous_as_bak() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("board.json");
        atomic_write(&p, b"one").unwrap();
        atomic_write(&p, b"two").unwrap();
        assert_eq!(std::fs::read(&p).unwrap(), b"two");
        assert_eq!(std::fs::read(d.path().join("board.json.bak")).unwrap(), b"one");
        assert!(!d.path().join("board.json.tmp").exists());
    }

    #[test]
    fn load_falls_back_to_bak() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("x.json");
        save_json(&p, &vec![1, 2]).unwrap();
        save_json(&p, &vec![3]).unwrap(); // bak = [1,2]
        std::fs::write(&p, b"{ broken").unwrap();
        assert_eq!(load_json::<Vec<i32>>(&p).unwrap(), vec![1, 2]);
        assert_eq!(std::fs::read(&p).unwrap(), b"{ broken"); // untouched
    }

    #[test]
    fn save_over_corrupt_file_keeps_good_bak() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("x.json");
        save_json(&p, &vec![1, 2]).unwrap();
        save_json(&p, &vec![3]).unwrap(); // bak = [1,2]
        std::fs::write(&p, b"{ broken").unwrap();
        save_json(&p, &vec![4]).unwrap();
        save_json(&p, &vec![5]).unwrap();
        assert_eq!(load_json::<Vec<i32>>(&d.path().join("x.json.bak")).unwrap(), vec![4]);
        // the damaged file is kept aside, never thrown away
        let kept: Vec<_> = std::fs::read_dir(d.path()).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap())
            .filter(|n| n.starts_with("x.json.corrupt-")).collect();
        assert_eq!(kept.len(), 1);
        assert_eq!(std::fs::read(d.path().join(&kept[0])).unwrap(), b"{ broken");
    }

    #[test]
    fn corrupt_without_bak_is_error_and_untouched() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("x.json");
        std::fs::write(&p, b"nope").unwrap();
        assert!(matches!(load_json::<Vec<i32>>(&p), Err(StorageError::Corrupt { .. })));
        assert_eq!(std::fs::read(&p).unwrap(), b"nope");
    }

    #[test]
    fn load_checked_reports_bak_use() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("x.json");
        save_json(&p, &vec![1]).unwrap();
        save_json(&p, &vec![2]).unwrap();
        assert_eq!(load_json_checked::<Vec<i32>>(&p).unwrap(), (vec![2], false));
        std::fs::write(&p, b"{").unwrap();
        assert_eq!(load_json_checked::<Vec<i32>>(&p).unwrap(), (vec![1], true));
    }

    #[test]
    fn missing_is_not_found() {
        let d = tempfile::tempdir().unwrap();
        assert!(matches!(load_json::<Vec<i32>>(&d.path().join("no.json")), Err(StorageError::NotFound(_))));
    }

    #[test]
    fn lock_is_exclusive_across_handles() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("board.lock");
        let g = Lock::acquire(&p).unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let p2 = p.clone();
        std::thread::spawn(move || {
            let _g = Lock::acquire(&p2).unwrap();
            tx.send(()).unwrap();
        });
        assert!(rx.recv_timeout(std::time::Duration::from_millis(200)).is_err());
        drop(g);
        assert!(rx.recv_timeout(std::time::Duration::from_secs(2)).is_ok());
    }
}
