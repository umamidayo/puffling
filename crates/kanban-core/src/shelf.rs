//! Where a board's pages and files are kept: a folder in the app, something else on a server.
use crate::ops::OpError;
use crate::ops::docs::{list_docs, read_doc, sanitize_title};
use crate::ops::files::{files_dir, list_files};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

/// Titles and file names are told apart ignoring case, as Windows does. Titles may hold signs a file name
/// can't: a shelf keeps them as `sanitize_title` writes them.
pub trait Shelf {
    /// Sorted ignoring case.
    fn titles(&self) -> Result<Vec<String>, OpError>;
    fn page(&self, title: &str) -> Result<String, OpError>;
    fn has_page(&self, title: &str) -> bool {
        self.page(title).is_ok()
    }
    /// `None` removes the page.
    fn put_page(&mut self, title: &str, text: Option<&str>) -> Result<(), OpError>;
    /// The caller has made sure that `to` is free, or the same page in other capitals.
    fn move_page(&mut self, from: &str, to: &str) -> Result<(), OpError>;
    /// Sorted ignoring case.
    fn files(&self) -> Vec<String>;
    /// Takes note of a file whose content was put there some other way.
    fn note_file(&mut self, name: &str) -> Result<(), OpError>;
    fn bin_file(&mut self, name: &str) -> Result<(), OpError>;
    fn unbin_file(&mut self, name: &str) -> Result<(), OpError>;
}

/// A board's `docs/` folder, with `attachments/` beside it.
pub struct Folder(pub PathBuf);

fn io(e: impl std::fmt::Display) -> OpError {
    OpError::Io(e.to_string())
}

impl Folder {
    fn file(&self, title: &str) -> PathBuf {
        crate::ops::docs::doc_path(&self.0, title)
    }
}

impl Shelf for Folder {
    fn titles(&self) -> Result<Vec<String>, OpError> {
        list_docs(&self.0)
    }
    fn page(&self, title: &str) -> Result<String, OpError> {
        read_doc(&self.0, title)
    }
    fn has_page(&self, title: &str) -> bool {
        self.file(title).exists()
    }
    fn put_page(&mut self, title: &str, text: Option<&str>) -> Result<(), OpError> {
        match text {
            Some(t) => crate::storage::atomic_write(&self.file(title), t.as_bytes()).map_err(io),
            None => std::fs::remove_file(self.file(title)).map_err(io),
        }
    }
    fn move_page(&mut self, from: &str, to: &str) -> Result<(), OpError> {
        std::fs::rename(self.file(from), self.file(to)).map_err(io)
    }
    fn files(&self) -> Vec<String> {
        list_files(&self.0)
    }
    fn note_file(&mut self, name: &str) -> Result<(), OpError> {
        if files_dir(&self.0).join(name).is_file() { Ok(()) } else { Err(io(format!("“{name}” isn't there"))) }
    }
    fn bin_file(&mut self, name: &str) -> Result<(), OpError> {
        trash::delete(files_dir(&self.0).join(name)).map_err(io)
    }
    fn unbin_file(&mut self, name: &str) -> Result<(), OpError> {
        crate::storage::restore_from_bin(&files_dir(&self.0).join(name)).map_err(OpError::Io)
    }
}

/// Whether two titles or file names are the same one.
pub fn same(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

/// Pages and file names in memory. Files have no content here.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Memory {
    pub pages: BTreeMap<String, String>,
    pub files: BTreeSet<String>,
    pub binned: BTreeSet<String>,
}

impl Memory {
    fn key(&self, title: &str) -> Option<String> {
        let title = sanitize_title(title);
        self.pages.keys().find(|k| same(k, &title)).cloned()
    }
}

fn sorted<'a>(names: impl Iterator<Item = &'a String>) -> Vec<String> {
    let mut v: Vec<String> = names.cloned().collect();
    v.sort_by_key(|n| n.to_lowercase());
    v
}

/// Moves `name` from one set to the other, if it's there.
fn pass(from: &mut BTreeSet<String>, to: &mut BTreeSet<String>, name: &str) -> Option<()> {
    let key = from.iter().find(|f| same(f, name))?.clone();
    from.remove(&key);
    to.insert(key);
    Some(())
}

impl Shelf for Memory {
    fn titles(&self) -> Result<Vec<String>, OpError> {
        Ok(sorted(self.pages.keys()))
    }
    fn page(&self, title: &str) -> Result<String, OpError> {
        self.key(title).map(|k| self.pages[&k].clone()).ok_or_else(|| OpError::DocNotFound(title.into()))
    }
    fn put_page(&mut self, title: &str, text: Option<&str>) -> Result<(), OpError> {
        // Like a folder, it takes the newest spelling.
        let old = self.key(title).and_then(|k| self.pages.remove(&k));
        match text {
            Some(t) => self.pages.insert(sanitize_title(title), t.into()),
            None => return old.map(|_| ()).ok_or_else(|| OpError::DocNotFound(title.into())),
        };
        Ok(())
    }
    fn move_page(&mut self, from: &str, to: &str) -> Result<(), OpError> {
        let text = self.key(from).and_then(|k| self.pages.remove(&k)).ok_or_else(|| OpError::DocNotFound(from.into()))?;
        self.pages.insert(sanitize_title(to), text);
        Ok(())
    }
    fn files(&self) -> Vec<String> {
        sorted(self.files.iter())
    }
    fn note_file(&mut self, name: &str) -> Result<(), OpError> {
        self.files.insert(name.into());
        Ok(())
    }
    fn bin_file(&mut self, name: &str) -> Result<(), OpError> {
        pass(&mut self.files, &mut self.binned, name).ok_or_else(|| OpError::Io(format!("“{name}” isn't there")))
    }
    fn unbin_file(&mut self, name: &str) -> Result<(), OpError> {
        pass(&mut self.binned, &mut self.files, name).ok_or_else(|| OpError::Io(format!("“{name}” is no longer there")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Author;
    use crate::ops::test_util::{ctx_with_docs, now};
    use crate::ops::{Op, Stamp, apply_on};

    // A folder is only used by the app, and there capitals make no difference.
    #[test]
    #[cfg_attr(not(windows), ignore = "needs a file system that ignores capitals")]
    fn both_shelves_behave_alike() {
        let (mut a, mut b) = (ctx_with_docs(), ctx_with_docs());
        b.board = a.board.clone();
        let (mut folder, mut memory) = (Folder(a.docs_dir.clone()), Memory::default());
        let write = |t: &str, text: Option<&str>| Op::WriteDoc { title: t.into(), text: text.map(Into::into) };
        let rename = |from: &str, to: &str| Op::RenameDoc { from: from.into(), to: to.into() };
        let mut last = None;
        let mut step = |op: &Op| {
            let t = now();
            let stamp = Stamp { by: Author::User, who: None, now: t };
            let (x, y) = (apply_on(&mut a, &mut folder, op, &stamp), apply_on(&mut b, &mut memory, op, &stamp));
            assert_eq!(x, y, "{op:?}");
            assert_eq!(a.board, b.board, "{op:?}");
            let titles = folder.titles().unwrap();
            assert_eq!(titles, memory.titles().unwrap(), "{op:?}");
            for t in &titles {
                assert_eq!(folder.page(t), memory.page(t), "{t} after {op:?}");
            }
            if let Ok(Some(inverse)) = x {
                last = Some(inverse);
            }
            titles
        };
        assert_eq!(step(&write("Guide", Some("one"))), ["Guide"]);
        assert_eq!(step(&write("guide", Some("two"))).len(), 1);
        step(&write("Notes", Some("see [[Guide]]")));
        assert_eq!(step(&rename("Guide", "Notes")), ["Notes", "Notes (2)"]);
        step(&rename("Notes (2)", "NOTES (2)"));
        assert_eq!(step(&rename("Notes (2)", "What?")), ["Notes", "What-"]);
        step(&rename("Nope", "Other"));
        step(&write("Nope", None));
        step(&Op::RemoveFile { name: "nope.png".into() });
        step(&Op::RemoveFile { name: "../board.json".into() });
        // The second part fails, so the first is taken back.
        assert_eq!(step(&Op::Batch { ops: vec![write("New", Some("x")), write("Nope", None)] }), ["Notes", "What-"]);
        assert_eq!(step(&write("Notes", None)), ["What-"]);
        let back = last.clone().unwrap();
        assert_eq!(back, write("Notes", Some("see [[What-]]")));
    }
}
