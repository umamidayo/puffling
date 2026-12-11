//! Doc pages: one Markdown file per page in the board's `docs/` folder.
use super::{BoardCtx, Op, OpError};
use std::path::{Path, PathBuf};

const RESERVED: [&str; 22] = [
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8", "COM9",
    "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

/// A page title made safe to use as a Windows file name (without `.md`).
pub fn sanitize_title(title: &str) -> String {
    let cleaned: String = title
        .chars()
        .map(|c| if "<>:\"/\\|?*".contains(c) || c.is_control() { '-' } else { c })
        .take(120)
        .collect();
    let mut name = cleaned.trim_end_matches(['.', ' ']).trim_start().to_string();
    if name.is_empty() {
        return "Untitled".into();
    }
    // Windows reserves these names even with an extension ("con.txt"), so mark the part before the first dot.
    let stem_len = name.find('.').unwrap_or(name.len());
    if RESERVED.iter().any(|r| r.eq_ignore_ascii_case(&name[..stem_len])) {
        name.insert(stem_len, '_');
    }
    name
}

pub fn doc_path(docs_dir: &Path, title: &str) -> PathBuf {
    docs_dir.join(format!("{}.md", sanitize_title(title)))
}

fn io(e: impl std::fmt::Display) -> OpError {
    OpError::Io(e.to_string())
}

/// Page names (file stems of `*.md`), sorted case-insensitively. A missing folder has no pages.
pub fn list_docs(docs_dir: &Path) -> Result<Vec<String>, OpError> {
    let entries = match std::fs::read_dir(docs_dir) {
        Ok(e) => e,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(io(e)),
    };
    let mut names = Vec::new();
    for entry in entries {
        let path = entry.map_err(io)?.path();
        if path.extension().is_some_and(|x| x.eq_ignore_ascii_case("md")) && path.is_file() {
            if let Some(stem) = path.file_stem() {
                names.push(stem.to_string_lossy().into_owned());
            }
        }
    }
    names.sort_by_key(|n| n.to_lowercase());
    Ok(names)
}

pub fn read_doc(docs_dir: &Path, title: &str) -> Result<String, OpError> {
    match std::fs::read_to_string(doc_path(docs_dir, title)) {
        Ok(t) => Ok(t),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Err(OpError::DocNotFound(title.into())),
        Err(e) => Err(io(e)),
    }
}

/// Write (`Some`) or delete (`None`) a page. The inverse holds the previous text, byte for byte.
pub(super) fn write_doc(ctx: &mut BoardCtx, title: &str, text: Option<&str>) -> Result<Option<Op>, OpError> {
    let path = doc_path(&ctx.docs_dir, title);
    let previous = match read_doc(&ctx.docs_dir, title) {
        Ok(t) => Some(t),
        Err(OpError::DocNotFound(_)) => None,
        Err(e) => return Err(e),
    };
    match text {
        Some(t) => crate::storage::atomic_write(&path, t.as_bytes()).map_err(io)?,
        None if previous.is_none() => return Err(OpError::DocNotFound(title.into())),
        None => std::fs::remove_file(&path).map_err(io)?,
    }
    Ok(Some(Op::WriteDoc { title: title.into(), text: previous }))
}

/// Rename a page. A taken name gets " (2)", " (3)"…; cards linked to the page follow it.
pub(super) fn rename_doc(ctx: &mut BoardCtx, from: &str, to: &str) -> Result<Option<Op>, OpError> {
    let src = doc_path(&ctx.docs_dir, from);
    if !src.is_file() {
        return Err(OpError::DocNotFound(from.into()));
    }
    let base = sanitize_title(to);
    let mut name = base.clone();
    let mut n = 2;
    while ctx.docs_dir.join(format!("{name}.md")).exists() && !name.eq_ignore_ascii_case(&sanitize_title(from)) {
        name = format!("{base} ({n})");
        n += 1;
    }
    std::fs::rename(&src, ctx.docs_dir.join(format!("{name}.md"))).map_err(io)?;
    for card in ctx.board.columns.iter_mut().flat_map(|c| c.cards.iter_mut()) {
        if card.linked_doc.as_deref() == Some(from) {
            card.linked_doc = Some(name.clone());
        }
    }
    Ok(Some(Op::RenameDoc { from: name, to: from.into() }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Author;
    use crate::ops::test_util::{ctx_with_docs, now};
    use crate::ops::{CardPatch, Op, apply};

    #[test]
    fn sanitize_title_cases() {
        assert_eq!(sanitize_title("a/b"), "a-b");
        assert_eq!(sanitize_title("what?"), "what-");
        assert_eq!(sanitize_title("notes. "), "notes");
        assert_eq!(sanitize_title("CON"), "CON_");
        assert_eq!(sanitize_title("con.txt"), "con_.txt");
        assert_eq!(sanitize_title("   "), "Untitled");
        assert_eq!(sanitize_title(&"x".repeat(300)).chars().count(), 120);
    }

    #[test]
    fn write_doc_inverse_restores_previous_text_exactly() {
        let mut c = ctx_with_docs();
        apply(&mut c, &Op::WriteDoc { title: "Guide".into(), text: Some("v1\r\n| t |".into()) }, Author::User, now()).unwrap();
        let inv = apply(&mut c, &Op::WriteDoc { title: "Guide".into(), text: Some("v2".into()) }, Author::Claude, now()).unwrap().unwrap();
        assert_eq!(read_doc(&c.docs_dir, "Guide").unwrap(), "v2");
        apply(&mut c, &inv, Author::User, now()).unwrap();
        assert_eq!(read_doc(&c.docs_dir, "Guide").unwrap(), "v1\r\n| t |");
    }

    #[test]
    fn undo_of_new_doc_deletes_it() {
        let mut c = ctx_with_docs();
        let inv = apply(&mut c, &Op::WriteDoc { title: "New".into(), text: Some("x".into()) }, Author::User, now()).unwrap().unwrap();
        apply(&mut c, &inv, Author::User, now()).unwrap();
        assert!(list_docs(&c.docs_dir).unwrap().is_empty());
    }

    #[test]
    fn read_missing_doc_is_not_found() {
        let c = ctx_with_docs();
        assert!(matches!(read_doc(&c.docs_dir, "Nope"), Err(crate::ops::OpError::DocNotFound(_))));
    }

    #[test]
    fn rename_collision_gets_suffix() {
        let mut c = ctx_with_docs();
        for t in ["A", "B"] {
            apply(&mut c, &Op::WriteDoc { title: t.into(), text: Some(t.into()) }, Author::User, now()).unwrap();
        }
        apply(&mut c, &Op::UpdateCard { card_id: "a".into(), patch: CardPatch { linked_doc: Some(Some("A".into())), ..Default::default() } }, Author::User, now()).unwrap();
        let inv = apply(&mut c, &Op::RenameDoc { from: "A".into(), to: "B".into() }, Author::User, now()).unwrap().unwrap();
        assert_eq!(list_docs(&c.docs_dir).unwrap(), ["B", "B (2)"]);
        assert_eq!(c.board.columns[0].cards[0].linked_doc.as_deref(), Some("B (2)"));
        apply(&mut c, &inv, Author::User, now()).unwrap();
        assert_eq!(list_docs(&c.docs_dir).unwrap(), ["A", "B"]);
        assert_eq!(c.board.columns[0].cards[0].linked_doc.as_deref(), Some("A"));
    }
}
