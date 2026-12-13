//! The board's media files, in `attachments/` beside `docs/`.
use super::docs::sanitize_title;
use super::{Op, OpError};
use crate::shelf::{Shelf, same};
use std::fs::File;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

pub fn files_dir(docs_dir: &Path) -> PathBuf {
    docs_dir.with_file_name("attachments")
}

/// File names, sorted ignoring case. Names starting with a dot are the app's own.
pub fn list_files(docs_dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(files_dir(docs_dir))
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().is_file())
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| !n.starts_with('.'))
        .collect();
    names.sort_by_key(|n| n.to_lowercase());
    names
}

/// Creates `name` in `dir`, or `name (2)`, `name (3)`… when it's taken, and returns the name used.
/// The name is made safe for Windows and for `![[…]]`.
pub fn create_free(dir: &Path, name: &str) -> std::io::Result<(String, File)> {
    std::fs::create_dir_all(dir)?;
    let (stem, ext) = name.rsplit_once('.').unwrap_or((name, ""));
    let stem = sanitize_title(&stem.trim_start_matches('.').replace(['[', ']', '#', '^'], "-"));
    let stem: String = stem.chars().take(100).collect();
    let mut n = 1;
    loop {
        let suffix = if n > 1 { format!(" ({n})") } else { String::new() };
        let name = format!("{stem}{suffix}.{ext}");
        // Claims the name in one step, so files added at the same moment can't overwrite each other.
        match File::create_new(dir.join(&name)) {
            Ok(f) => return Ok((name, f)),
            Err(e) if e.kind() == ErrorKind::AlreadyExists => n += 1,
            Err(e) => return Err(e),
        }
    }
}

/// `name`, or with " (2)", " (3)"… before its ending when another file has it.
pub(crate) fn free_name(shelf: &dyn Shelf, name: &str) -> String {
    let files = shelf.files();
    let (stem, ext) = name.rfind('.').map_or((name, ""), |i| name.split_at(i));
    let numbered = (2..).map(|n| format!("{stem} ({n}){ext}"));
    std::iter::once(name.to_string()).chain(numbered).find(|n| !files.iter().any(|f| same(f, n))).unwrap_or_default()
}

/// Says that a file is there; its content comes another way.
pub(super) fn add_file(shelf: &mut dyn Shelf, name: &str) -> Result<Option<Op>, OpError> {
    check_name(name)?;
    shelf.note_file(name)?;
    Ok(Some(Op::RemoveFile { name: name.into() }))
}

/// Only plain file names, which stay inside `attachments/`.
fn check_name(name: &str) -> Result<(), OpError> {
    if name.starts_with('.') || sanitize_title(name) != name {
        return Err(OpError::Invalid(format!("“{name}” isn't a file name")));
    }
    Ok(())
}

/// Moves a file to the Recycle Bin.
pub(super) fn remove_file(shelf: &mut dyn Shelf, name: &str) -> Result<Option<Op>, OpError> {
    check_name(name)?;
    if !shelf.files().iter().any(|f| same(f, name)) {
        return Err(OpError::Invalid(format!("“{name}” isn't in this board's files")));
    }
    shelf.bin_file(name)?;
    Ok(Some(Op::RestoreFile { name: name.into() }))
}

pub(super) fn restore_file(shelf: &mut dyn Shelf, name: &str) -> Result<Option<Op>, OpError> {
    check_name(name)?;
    shelf.unbin_file(name)?;
    Ok(Some(Op::RemoveFile { name: name.into() }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Author;
    use crate::ops::apply;
    use crate::ops::test_util::{ctx_with_docs, now};

    #[test]
    fn free_names_never_overwrite() {
        let d = tempfile::tempdir().unwrap();
        let dir = d.path().join("attachments");
        let names: Vec<String> = (0..3).map(|_| create_free(&dir, "a.png").unwrap().0).collect();
        assert_eq!(names, ["a.png", "a (2).png", "a (3).png"]);
        // Characters that would break `![[…]]` or Windows are replaced.
        assert_eq!(create_free(&dir, "x[1]#^|?.mp3").unwrap().0, "x-1-----.mp3");
        assert!(create_free(&dir, &format!("{}.png", "n".repeat(300))).unwrap().0.ends_with("n.png"));
        for odd in [".png", "..a.png", "CON.png", "[[a]].png"] {
            let name = create_free(&dir, odd).unwrap().0;
            assert_eq!(crate::markdown::embed_file(&name), Some(name.as_str()), "{odd}");
        }
    }

    #[test]
    #[ignore = "uses the real Recycle Bin; run by hand"]
    fn removed_file_comes_back_on_undo() {
        let mut c = ctx_with_docs();
        let dir = files_dir(&c.docs_dir);
        std::fs::create_dir_all(dir.join(".thumbs")).unwrap();
        std::fs::write(dir.join("a.png"), b"pic").unwrap();
        assert_eq!(list_files(&c.docs_dir), ["a.png"]);
        let inv = apply(&mut c, &Op::RemoveFile { name: "a.png".into() }, Author::User, now()).unwrap().unwrap();
        assert!(list_files(&c.docs_dir).is_empty());
        apply(&mut c, &inv, Author::User, now()).unwrap();
        assert_eq!(std::fs::read(dir.join("a.png")).unwrap(), b"pic");
    }

    #[test]
    fn remove_file_stays_inside_attachments() {
        let mut c = ctx_with_docs();
        let dir = files_dir(&c.docs_dir);
        std::fs::create_dir_all(dir.join(".thumbs")).unwrap();
        for f in ["b.txt", "A.png", ".hidden"] {
            std::fs::write(dir.join(f), b"x").unwrap();
        }
        assert_eq!(list_files(&c.docs_dir), ["A.png", "b.txt"]);
        std::fs::write(dir.with_file_name("board.json"), b"{}").unwrap();
        for name in ["..\\board.json", "../board.json", "C:\\x", ".thumbs", ".hidden", "", "nope.png"] {
            assert!(apply(&mut c, &Op::RemoveFile { name: name.into() }, Author::User, now()).is_err(), "{name}");
        }
        assert!(dir.with_file_name("board.json").is_file() && dir.join(".hidden").is_file());
    }
}
