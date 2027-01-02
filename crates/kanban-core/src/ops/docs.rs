//! Doc pages: one Markdown file per page in the board's `docs/` folder.
use super::{BoardCtx, Op, OpError};
use crate::shelf::{Shelf, same};
use crate::model::DocLook;
use std::path::{Path, PathBuf};

const RESERVED: [&str; 22] = [
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8", "COM9",
    "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

/// In characters.
const MAX_TITLE: usize = 120;

/// A page title made safe to use as a Windows file name (without `.md`).
pub fn sanitize_title(title: &str) -> String {
    let cleaned: String = title
        .chars()
        .map(|c| if "<>:\"/\\|?*".contains(c) || c.is_control() { '-' } else { c })
        .take(MAX_TITLE)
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

/// Between a folder and the page's own name, in a title. A folder is only this part of its pages' names, so links,
/// shared boards and the files need nothing else.
pub const IN: &str = " - ";

/// The folder of a page and its own name: `Engine - Sound`.
pub fn folder(title: &str) -> Option<(&str, &str)> {
    title.split_once(IN).map(|(f, n)| (f.trim(), n.trim())).filter(|(f, n)| !f.is_empty() && !n.is_empty())
}

/// A page's name without its folder.
pub fn own_name(title: &str) -> &str {
    folder(title).map_or(title, |f| f.1)
}

/// The title of a page once it is in `folder`, or in none.
pub fn moved_to(title: &str, folder: Option<&str>) -> String {
    let name = own_name(title);
    folder.map_or_else(|| name.into(), |f| format!("{f}{IN}{name}"))
}

/// Under what name a folder's look is kept. No page can have it: a title never ends in a space.
pub fn folder_key(folder: &str) -> String {
    format!("{folder}{IN}")
}

/// A page's title, or a [`folder_key`], as the board's looks know it (Windows names ignore case).
pub fn look_key(name: &str) -> String {
    name.to_lowercase()
}

/// Gives a page or folder another look; the plain one isn't kept.
pub(super) fn set_look(ctx: &mut BoardCtx, name: &str, look: &DocLook) -> Result<Option<Op>, OpError> {
    if let Some(c) = &look.color {
        super::check_color(c)?;
    }
    let looks = &mut ctx.board.looks;
    let was = if *look == DocLook::default() { looks.remove(&look_key(name)) } else { looks.insert(look_key(name), look.clone()) };
    Ok(Some(Op::SetDocLook { name: name.into(), look: was.unwrap_or_default() }))
}

/// What was typed, as a folder's name: it can't hold what ends one.
pub fn folder_name(typed: &str) -> Option<String> {
    let name = typed.replace(IN, "-");
    let name = name.trim_matches([' ', '-']);
    (!name.is_empty()).then(|| sanitize_title(name))
}

/// The page with this name, whatever its case. A name without its folder will do when only one page has it, so a
/// page is still found by its old name after it was moved.
pub fn find<'a>(titles: &'a [String], name: &str) -> Option<&'a str> {
    let name = name.trim().to_lowercase();
    if let Some(t) = titles.iter().find(|t| t.to_lowercase() == name) {
        return Some(t);
    }
    let mut own = titles.iter().filter(|t| own_name(t).to_lowercase() == name);
    own.next().filter(|_| own.next().is_none()).map(String::as_str)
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
        if path.extension().is_some_and(|x| x.eq_ignore_ascii_case("md"))
            && path.is_file()
            && let Some(stem) = path.file_stem()
        {
            names.push(stem.to_string_lossy().into_owned());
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

/// A line of a page that has the searched words.
#[derive(Debug, Clone, PartialEq)]
pub struct Hit {
    pub title: String,
    /// From 0.
    pub line: usize,
    /// What's around the words.
    pub text: String,
}

/// The lines that hold `words`, whatever their case: of each page the first 20, and 200 in all.
pub fn search(docs_dir: &Path, words: &str) -> Result<Vec<Hit>, OpError> {
    let words = words.trim().to_lowercase();
    let mut out = Vec::new();
    if words.is_empty() {
        return Ok(out);
    }
    for title in list_docs(docs_dir)? {
        // A page that went away, or isn't text, has none.
        let Ok(text) = read_doc(docs_dir, &title) else { continue };
        let found = text.lines().enumerate().filter_map(|(line, l)| {
            let at = l.to_lowercase().find(&words)?;
            // Lower case can have another length, so this is only about where it is.
            let from = l.floor_char_boundary(at.saturating_sub(40));
            let around: String = l[from..].chars().take(160).collect();
            Some(Hit { title: title.clone(), line, text: around.trim_start_matches(|c: char| from == 0 && "#>-*|+ ".contains(c)).trim().into() })
        });
        out.extend(found.take(20));
        if out.len() >= 200 {
            out.truncate(200);
            break;
        }
    }
    Ok(out)
}

/// `text` with `new` in place of `old`, which must be there once. Line ends don't matter, and the page keeps its own.
pub fn replace_once(text: &str, old: &str, new: &str) -> Result<String, String> {
    let crlf = text.contains("\r\n");
    let own = |s: &str| { let s = s.replace("\r\n", "\n"); if crlf { s.replace('\n', "\r\n") } else { s } };
    let (old, new) = (own(old), own(new));
    if old.is_empty() {
        return Err("old_text is empty".into());
    }
    match text.matches(old.as_str()).count() {
        1 => Ok(text.replacen(&old, &new, 1)),
        0 => Err("old_text isn't on the page; read the page again and copy it exactly".into()),
        n => Err(format!("old_text is on the page {n} times; give more of the text around it")),
    }
}

/// Write (`Some`) or delete (`None`) a page. The inverse holds the previous text, byte for byte.
pub(super) fn write_doc(shelf: &mut dyn Shelf, title: &str, text: Option<&str>) -> Result<Option<Op>, OpError> {
    let previous = match shelf.page(title) {
        Ok(t) => Some(t),
        Err(OpError::DocNotFound(_)) => None,
        Err(e) => return Err(e),
    };
    if text.is_none() && previous.is_none() {
        return Err(OpError::DocNotFound(title.into()));
    }
    shelf.put_page(title, text)?;
    Ok(Some(Op::WriteDoc { title: title.into(), text: previous }))
}

/// `text` with its `[[from]]` and `[[from|…]]` pointing at `to`, if it has any.
/// shortcut: also inside code; skip those once someone's code has a page's name in double brackets.
pub(crate) fn relink(text: &str, from: &str, to: &str) -> Option<String> {
    relink_all(text, &[(from.into(), to.into())])
}

/// Like [`relink`] for several pages at once, so that two can swap names.
pub(crate) fn relink_all(text: &str, pairs: &[(String, String)]) -> Option<String> {
    let (mut out, mut last) = (String::new(), 0);
    for (i, _) in text.match_indices("[[") {
        let at = i + 2;
        let here = |from: &str| {
            let end = at + from.len();
            text.get(at..end).is_some_and(|t| t.eq_ignore_ascii_case(from)) && (text[end..].starts_with("]]") || text[end..].starts_with('|'))
        };
        if let Some((from, to)) = pairs.iter().find(|(from, _)| here(from))
            && at >= last
        {
            out.push_str(&text[last..at]);
            out.push_str(to);
            last = at + from.len();
        }
    }
    (last > 0).then(|| out + &text[last..])
}

/// `title`, or with " (2)", " (3)"… when another page than `own` has it.
pub(crate) fn free_title(shelf: &dyn Shelf, title: &str, own: Option<&str>) -> String {
    let base = sanitize_title(title);
    let mut name = base.clone();
    let mut n = 2;
    while shelf.has_page(&name) && !own.is_some_and(|o| same(&name, &sanitize_title(o))) {
        let end = format!(" ({n})");
        // A title is cut to its longest length, which must not cut the number off.
        name = base.chars().take(MAX_TITLE - end.len()).collect::<String>() + &end;
        n += 1;
    }
    name
}

/// Rename a page. A taken name gets " (2)", " (3)"…; cards and pages that link to the page follow it.
pub(super) fn rename_doc(ctx: &mut BoardCtx, shelf: &mut dyn Shelf, from: &str, to: &str) -> Result<Option<Op>, OpError> {
    if !shelf.has_page(from) {
        return Err(OpError::DocNotFound(from.into()));
    }
    let name = free_title(shelf, to, Some(from));
    shelf.move_page(from, &name)?;
    if let Some(look) = ctx.board.looks.remove(&look_key(from)) {
        ctx.board.looks.insert(look_key(&name), look);
    }
    for card in ctx.board.columns.iter_mut().flat_map(|c| c.cards.iter_mut()) {
        card.links.iter_mut().filter(|l| *l == from).for_each(|l| *l = name.clone());
    }
    // The page has moved by now, so a page that can't be read or written just keeps the old name in it.
    for title in shelf.titles().unwrap_or_default() {
        if let Some(text) = shelf.page(&title).ok().and_then(|t| relink(&t, from, &name)) {
            let _ = shelf.put_page(&title, Some(&text));
        }
    }
    Ok(Some(Op::RenameDoc { from: name, to: from.into() }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_look_follows_its_page() {
        let mut c = ctx_with_docs();
        let look = DocLook { icon: Some("builtin:bug".into()), color: Some("red".into()) };
        let mut run = |op: Op| apply(&mut c, &op, Author::User, now()).map(|inv| (c.board.looks.clone(), inv.unwrap()));
        run(Op::WriteDoc { title: "Plan".into(), text: Some("x".into()) }).unwrap();
        let (looks, undo) = run(Op::SetDocLook { name: "Plan".into(), look: look.clone() }).unwrap();
        assert_eq!(looks["plan"], look);
        let (looks, back) = run(Op::RenameDoc { from: "Plan".into(), to: "Work - Plan".into() }).unwrap();
        assert_eq!(looks.into_iter().collect::<Vec<_>>(), [("work - plan".to_string(), look.clone())]);
        run(back).unwrap();
        assert!(run(undo).unwrap().0.is_empty());
        assert!(run(Op::SetDocLook { name: "Plan".into(), look: DocLook { color: Some("no such".into()), icon: None } }).is_err());
    }

    #[test]
    fn a_folder_is_part_of_the_name() {
        assert_eq!(folder("Engine - Sound - old"), Some(("Engine", "Sound - old")));
        assert_eq!((folder("Notes"), folder(" - Notes")), (None, None));
        assert_eq!((moved_to("A - Notes", Some("B")), moved_to("A - Notes", None)), ("B - Notes".into(), "Notes".to_string()));
        assert_eq!((folder_name(" A - B - "), folder_name(" - ")), (Some("A-B".into()), None));
        let all = ["A - Notes", "B - Notes", "B - Plan"].map(String::from);
        assert_eq!((find(&all, "plan"), find(&all, "notes"), find(&all, "a - notes")), (Some("B - Plan"), None, Some("A - Notes")));
    }
    use crate::model::Author;
    use crate::ops::test_util::{ctx_with_docs, now};
    use crate::ops::{CardPatch, Op, apply};

    #[test]
    fn words_are_found_in_pages() {
        let c = ctx_with_docs();
        std::fs::create_dir_all(&c.docs_dir).unwrap();
        std::fs::write(c.docs_dir.join("A.md"), format!("# Shadow pass\n\n{}the SHADOW map\n", "\u{130}x ".repeat(40))).unwrap();
        std::fs::write(c.docs_dir.join("B.md"), "nothing").unwrap();
        let hits = search(&c.docs_dir, " shadow ").unwrap();
        assert_eq!(hits.iter().map(|h| (h.title.as_str(), h.line)).collect::<Vec<_>>(), [("A", 0), ("A", 2)]);
        assert_eq!(hits[0].text, "Shadow pass");
        assert!(search(&c.docs_dir, "  ").unwrap().is_empty());
    }

    #[test]
    fn one_row_is_replaced_and_line_ends_stay() {
        let t = "| 1 | a |\r\n| 2 | a |\r\n";
        assert_eq!(replace_once(t, "| 1 | a |\n", "| 1 | b |\n| 3 | c |\n").unwrap(), "| 1 | b |\r\n| 3 | c |\r\n| 2 | a |\r\n");
        assert!(replace_once(t, "a", "b").unwrap_err().contains("2 times") && replace_once(t, "x", "").is_err() && replace_once(t, "", "x").is_err());
    }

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
        apply(&mut c, &Op::UpdateCard { card_id: "a".into(), patch: CardPatch { links: Some(vec!["A".into(), "https://x.y".into()]), ..Default::default() } }, Author::User, now()).unwrap();
        let inv = apply(&mut c, &Op::RenameDoc { from: "A".into(), to: "B".into() }, Author::User, now()).unwrap().unwrap();
        assert_eq!(list_docs(&c.docs_dir).unwrap(), ["B", "B (2)"]);
        assert_eq!(c.board.columns[0].cards[0].links, ["B (2)", "https://x.y"]);
        apply(&mut c, &inv, Author::User, now()).unwrap();
        assert_eq!(list_docs(&c.docs_dir).unwrap(), ["A", "B"]);
        assert_eq!(c.board.columns[0].cards[0].links, ["A", "https://x.y"]);
    }

    #[test]
    fn a_long_title_that_is_taken_gets_a_suffix() {
        let mut c = ctx_with_docs();
        let long = "x".repeat(120);
        let numbered = |n: u32| format!("{} ({n})", "x".repeat(116));
        for (from, now) in [("A", long.clone()), ("B", numbered(2)), ("C", numbered(3))] {
            apply(&mut c, &Op::WriteDoc { title: from.into(), text: Some(from.into()) }, Author::User, crate::ops::test_util::now()).unwrap();
            apply(&mut c, &Op::RenameDoc { from: from.into(), to: long.clone() }, Author::User, crate::ops::test_util::now()).unwrap();
            assert_eq!(read_doc(&c.docs_dir, &now).unwrap(), from);
        }
    }

    #[test]
    fn pages_follow_a_rename() {
        let mut c = ctx_with_docs();
        let text = "See [[Plan]], [[plan|the plan]], [[Planner]] and ![[Plan.png]]\r\n";
        for (t, text) in [("Plan", "[[Plan]]"), ("Notes", text)] {
            apply(&mut c, &Op::WriteDoc { title: t.into(), text: Some(text.into()) }, Author::User, now()).unwrap();
        }
        let inv = apply(&mut c, &Op::RenameDoc { from: "Plan".into(), to: "Big plan".into() }, Author::User, now()).unwrap().unwrap();
        assert_eq!(read_doc(&c.docs_dir, "Notes").unwrap(), "See [[Big plan]], [[Big plan|the plan]], [[Planner]] and ![[Plan.png]]\r\n");
        assert_eq!(read_doc(&c.docs_dir, "Big plan").unwrap(), "[[Big plan]]");
        apply(&mut c, &inv, Author::User, now()).unwrap();
        assert_eq!(read_doc(&c.docs_dir, "Notes").unwrap(), text.replace("[[plan|", "[[Plan|"));
    }
}
