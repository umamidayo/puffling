//! What an edit changed in a page, as lines. The activity log keeps this instead of the whole page twice.
use super::{Op, OpError};
use crate::shelf::Shelf;
use crate::sync::text::diff;
use serde::{Deserialize, Serialize};

/// Lines `old`, from line `at` of the page before the edit, became `new`. Each line has its line break.
/// What only adds or only removes also holds a line beside it that stayed, so that its place is known.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Lines {
    pub at: usize,
    pub old: Vec<String>,
    pub new: Vec<String>,
}

fn cut(text: &str) -> Vec<&str> {
    text.split_inclusive('\n').collect()
}

/// What changed from `old` to `new`.
pub fn changes(old: &str, new: &str) -> Vec<Lines> {
    let (a, b) = (cut(old), cut(new));
    let own = |l: &[&str]| l.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    let mut out: Vec<Lines> = Vec::new();
    for h in diff(&a, &b) {
        let (was, now) = (own(&a[h.base.clone()]), own(&b[h.to.clone()]));
        if let Some(last) = out.last_mut().filter(|l| l.at + l.old.len() == h.base.start) {
            last.old.extend(was);
            last.new.extend(now);
            continue;
        }
        let mut l = Lines { at: h.base.start, old: was, new: now };
        if l.old.is_empty() || l.new.is_empty() {
            if h.base.start > 0 {
                let beside = a[h.base.start - 1].to_string();
                l.at -= 1;
                l.old.insert(0, beside.clone());
                l.new.insert(0, beside);
            } else if let Some(beside) = a.get(h.base.end) {
                l.old.push(beside.to_string());
                l.new.push(beside.to_string());
            }
        }
        out.push(l);
    }
    out
}

/// The other way around: takes the change back.
pub fn reversed(lines: &[Lines]) -> Vec<Lines> {
    let mut by = 0isize;
    lines
        .iter()
        .map(|l| {
            let at = l.at.saturating_add_signed(by);
            by += l.new.len() as isize - l.old.len() as isize;
            Lines { at, old: l.new.clone(), new: l.old.clone() }
        })
        .collect()
}

/// `text` with the change made. Other lines may have changed since; `None` when these did, or when they are on the
/// page more than once and not where they were.
pub fn patched(text: &str, lines: &[Lines]) -> Option<String> {
    let page = cut(text);
    let mut out = String::with_capacity(text.len());
    let (mut done, mut by) = (0, 0isize);
    for l in lines {
        let here = |at: usize| page.get(at..at + l.old.len()).is_some_and(|p| p.iter().zip(&l.old).all(|(a, b)| a == b));
        let guess = l.at.saturating_add_signed(by);
        let at = if l.old.is_empty() {
            // Only an empty page has no line to hold on to.
            page.is_empty().then_some(0)?
        } else if guess >= done && here(guess) {
            guess
        } else {
            let mut all = (done..page.len()).filter(|at| here(*at));
            all.next().filter(|_| all.next().is_none())?
        };
        out.extend(page[done..at].iter().copied());
        out.extend(l.new.iter().map(String::as_str));
        done = at + l.old.len();
        by = at as isize - l.at as isize;
    }
    out.extend(page[done..].iter().copied());
    Some(out)
}

pub(super) fn patch_doc(shelf: &mut dyn Shelf, title: &str, lines: &[Lines]) -> Result<Option<Op>, OpError> {
    let text = patched(&shelf.page(title)?, lines).ok_or_else(|| OpError::Invalid(format!("“{title}” was changed there since")))?;
    shelf.put_page(title, Some(&text))?;
    Ok(Some(Op::PatchDoc { title: title.into(), lines: reversed(lines) }))
}

/// A page edit and its inverse as they are logged: only the changed lines, when that is shorter and gives the same page.
pub(crate) fn compact(op: &Op, inverse: Option<&Op>) -> Option<(Op, Op)> {
    let (Op::WriteDoc { title, text: Some(new) }, Some(Op::WriteDoc { title: was, text: Some(old) })) = (op, inverse) else { return None };
    let there = changes(old, new);
    let back = reversed(&there);
    let long: usize = there.iter().flat_map(|l| l.old.iter().chain(&l.new)).map(|l| l.len() + 4).sum();
    let same = patched(old, &there).as_ref() == Some(new) && patched(new, &back).as_ref() == Some(old);
    (same && long < old.len() + new.len()).then(|| (Op::PatchDoc { title: title.clone(), lines: there }, Op::PatchDoc { title: was.clone(), lines: back }))
}

/// The page an entry's op edited, and what changed in it.
pub fn edited(op: &Op, inverse: Option<&Op>) -> Option<(String, Vec<Lines>)> {
    match (op, inverse) {
        (Op::PatchDoc { title, lines }, _) => Some((title.clone(), lines.clone())),
        (Op::WriteDoc { title, text }, _) => {
            let was = if let Some(Op::WriteDoc { text: Some(t), .. }) = inverse { t.as_str() } else { "" };
            Some((title.clone(), changes(was, text.as_deref().unwrap_or_default())))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every pair of short pages from a few lines, also without a last line break and with Windows' ones.
    #[test]
    fn a_change_goes_there_and_back() {
        let parts = ["", "a\n", "b\r\n", "a\nb\n", "\n", "c"];
        let mut pages = Vec::new();
        for x in parts { for y in parts { for z in parts { pages.push(format!("{x}{y}{z}")); } } }
        for old in &pages {
            for new in &pages {
                let there = changes(old, new);
                assert_eq!(patched(old, &there).as_ref(), Some(new), "{old:?} {new:?} {there:?}");
                assert_eq!(patched(new, &reversed(&there)).as_ref(), Some(old), "{old:?} {new:?} {there:?}");
                assert_eq!(reversed(&reversed(&there)), there);
            }
        }
    }

    #[test]
    fn other_edits_since_stay() {
        let (old, new) = ("h\na\nb\nc\n", "h\na\nB\nc\n");
        let back = reversed(&changes(old, new));
        assert_eq!(patched("new\nh\na\nB\nc\nend\n", &back).as_deref(), Some("new\nh\na\nb\nc\nend\n"));
        assert_eq!(patched("h\na\nX\nc\n", &back), None, "that line changed again");
        assert_eq!(patched("x\nx\nx\nB\nB\n", &back), None, "which of the two?");
    }

    #[test]
    fn a_small_edit_is_kept_small() {
        let old: String = (0..500).map(|i| format!("| row {i} | words |\n")).collect();
        let new = old.replace("| row 250 | words |", "| row 250 | done |");
        let write = |t: &str| Op::WriteDoc { title: "P".into(), text: Some(t.into()) };
        let (op, _) = compact(&write(&new), Some(&write(&old))).unwrap();
        assert!(serde_json::to_string(&op).unwrap().len() < 200);
        assert!(compact(&write("a\n"), Some(&write("b\n"))).is_none(), "no shorter");
        assert!(compact(&write("a"), Some(&Op::WriteDoc { title: "P".into(), text: None })).is_none());
    }
}
