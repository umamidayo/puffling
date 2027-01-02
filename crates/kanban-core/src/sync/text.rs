//! Merging two versions of a page, block by block.
use crate::markdown;
use serde::{Deserialize, Serialize};
use std::ops::Range;

/// A block both people changed. The merged page has `theirs`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Clash {
    /// Its place among the blocks of the merged page.
    pub block: usize,
    /// Empty when it was removed.
    pub mine: String,
    pub theirs: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Merged {
    pub text: String,
    pub clashes: Vec<Clash>,
}

/// Blocks `base` of the old page became blocks `to` of the new one. Either may be empty.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Hunk {
    pub base: Range<usize>,
    pub to: Range<usize>,
}

/// Above this many pairs to compare, what differs counts as one change.
/// shortcut: such a page merges only at its ends; a better comparison once real pages reach 4,000 changed blocks.
const MOST: usize = 16_000_000;

/// What changed from `a` to `b`, in order. Blocks changed one for one are hunks of their own.
pub(crate) fn diff(a: &[&str], b: &[&str]) -> Vec<Hunk> {
    let head = a.iter().zip(b).take_while(|(x, y)| x == y).count();
    let tail = a[head..].iter().rev().zip(b[head..].iter().rev()).take_while(|(x, y)| x == y).count();
    let (x, y) = (&a[head..a.len() - tail], &b[head..b.len() - tail]);
    let mut out = Vec::new();
    let mut push = |base: Range<usize>, to: Range<usize>| {
        if base.len() == to.len() {
            out.extend(base.zip(to).map(|(i, j)| Hunk { base: head + i..head + i + 1, to: head + j..head + j + 1 }));
        } else {
            out.push(Hunk { base: head + base.start..head + base.end, to: head + to.start..head + to.end });
        }
    };
    if x.len().saturating_mul(y.len()) > MOST {
        push(0..x.len(), 0..y.len());
        return out;
    }
    // `same[i][j]`: the most blocks that `x[i..]` and `y[j..]` have in common, in order.
    let w = y.len() + 1;
    let mut same = vec![0u32; (x.len() + 1) * w];
    for i in (0..x.len()).rev() {
        for j in (0..y.len()).rev() {
            same[i * w + j] = if x[i] == y[j] { same[(i + 1) * w + j + 1] + 1 } else { same[(i + 1) * w + j].max(same[i * w + j + 1]) };
        }
    }
    let (mut i, mut j, mut from) = (0, 0, (0, 0));
    while i < x.len() && j < y.len() {
        if x[i] == y[j] {
            push(from.0..i, from.1..j);
            (i, j) = (i + 1, j + 1);
            from = (i, j);
        } else if same[(i + 1) * w + j] >= same[i * w + j + 1] {
            i += 1;
        } else {
            j += 1;
        }
    }
    push(from.0..x.len(), from.1..y.len());
    out.retain(|h| !h.base.is_empty() || !h.to.is_empty());
    out
}

/// A page cut into blocks: what each says, and the line breaks after it.
struct Cut {
    says: Vec<String>,
    gaps: Vec<String>,
}

fn cut(text: &str) -> Cut {
    let (says, gaps) = markdown::parse(text).blocks.into_iter().map(|b| (b.source.unwrap_or(b.text), b.gap)).unzip();
    Cut { says, gaps }
}

impl Cut {
    fn strs(&self) -> Vec<&str> {
        self.says.iter().map(String::as_str).collect()
    }
    /// Blocks `at` as they were written, without the line breaks after the last.
    fn text(&self, at: &[usize]) -> String {
        let mut s: String = at.iter().flat_map(|i| [self.says[*i].as_str(), &self.gaps[*i]]).collect();
        s.truncate(s.len() - at.last().map_or(0, |i| self.gaps[*i].len()));
        s
    }
}

/// One person's version of the page, beside the page it began from.
struct Side {
    cut: Cut,
    hunks: Vec<Hunk>,
    /// Where each unchanged block of the old page is in this one.
    kept: Vec<Option<usize>>,
}

impl Side {
    fn new(base: &Cut, text: &str) -> Side {
        let cut = cut(text);
        let hunks = diff(&base.strs(), &cut.strs());
        let mut kept = vec![None; base.says.len()];
        let (mut i, mut j) = (0, 0);
        for h in hunks.iter().chain([&Hunk { base: kept.len()..kept.len(), to: cut.says.len()..cut.says.len() }]) {
            while i < h.base.start {
                kept[i] = Some(j);
                (i, j) = (i + 1, j + 1);
            }
            (i, j) = (h.base.end, h.to.end);
        }
        Side { cut, hunks, kept }
    }
    /// This side's blocks for `base` of the old page, where `hunks` are its changes there.
    fn blocks(&self, base: Range<usize>, hunks: &[&Hunk]) -> Vec<usize> {
        let mut out: Vec<usize> = Vec::new();
        let mut i = base.start;
        for h in hunks {
            out.extend(self.kept[i..h.base.start].iter().flatten());
            out.extend(h.to.clone());
            i = h.base.end;
        }
        out.extend(self.kept[i..base.end].iter().flatten());
        out
    }
}

/// `now` with what changed from `base` to `mine`. Where both changed a block, `now` stays.
pub fn merge_text(base: &str, mine: &str, now: &str) -> Merged {
    // Mostly only one side changed anything.
    if base == now || mine == now {
        return Merged { text: mine.into(), clashes: Vec::new() };
    }
    if base == mine {
        return Merged { text: now.into(), clashes: Vec::new() };
    }
    let old = cut(base);
    let (m, n) = (Side::new(&old, mine), Side::new(&old, now));
    let mut hunks: Vec<(bool, &Hunk)> = n.hunks.iter().map(|h| (false, h)).chain(m.hunks.iter().map(|h| (true, h))).collect();
    hunks.sort_by_key(|(is_mine, h)| (h.base.start, h.base.end, *is_mine));

    let (mut out, mut clashes) = (Vec::<(String, String)>::new(), Vec::new());
    let keep = |out: &mut Vec<(String, String)>, at: Range<usize>| {
        for i in at {
            if let (Some(a), Some(b)) = (m.kept[i], n.kept[i]) {
                let gap = if n.cut.gaps[b] == old.gaps[i] { &m.cut.gaps[a] } else { &n.cut.gaps[b] };
                out.push((old.says[i].clone(), gap.clone()));
            }
        }
    };
    let (mut at, mut k) = (0, 0);
    // What was just put in front of a block, so that both adding the same counts once.
    let mut added: Option<(usize, Vec<&str>)> = None;
    while k < hunks.len() {
        let (lo, mut hi, first) = (hunks[k].1.base.start, hunks[k].1.base.end, k);
        k += 1;
        while k < hunks.len() && hunks[k].1.base.start < hi {
            hi = hi.max(hunks[k].1.base.end);
            k += 1;
        }
        keep(&mut out, at..lo);
        at = hi;
        let of = |is_mine: bool| hunks[first..k].iter().filter(|h| h.0 == is_mine).map(|h| h.1).collect::<Vec<_>>();
        let (my, their) = (of(true), of(false));
        let (a, b) = (m.blocks(lo..hi, &my), n.blocks(lo..hi, &their));
        let says = |s: &Side, v: &[usize]| v.iter().map(|i| s.cut.says[*i].clone()).collect::<Vec<_>>();
        if !my.is_empty() && !their.is_empty() && says(&m, &a) != says(&n, &b) {
            clashes.push(Clash { block: out.len(), mine: m.cut.text(&a), theirs: n.cut.text(&b) });
        }
        let (side, v) = if their.is_empty() { (&m, &a) } else { (&n, &b) };
        let new: Vec<&str> = v.iter().map(|i| side.cut.says[*i].as_str()).collect();
        if lo < hi || added.as_ref().is_none_or(|(p, words)| *p != lo || *words != new) {
            out.extend(v.iter().map(|i| (side.cut.says[*i].clone(), side.cut.gaps[*i].clone())));
        }
        added = (lo == hi).then_some((lo, new));
    }
    keep(&mut out, at..old.says.len());
    let nl = if now.contains("\r\n") || !now.contains('\n') && mine.contains("\r\n") { "\r\n" } else { "\n" };
    Merged { text: join(out, nl), clashes }
}

/// `text` with one's own version of a clash in place of theirs, or under it (`both`). Where theirs isn't there any
/// more, one's own is added and the rest stays.
pub fn put_back(text: &str, c: &Clash, both: bool) -> String {
    let blocks = |t: &str| if t.is_empty() { Vec::new() } else { let c = cut(t); c.says.into_iter().zip(c.gaps).collect::<Vec<_>>() };
    let (mut now, theirs, mut mine) = (blocks(text), blocks(&c.theirs), blocks(&c.mine));
    let len = theirs.len();
    let found = if len == 0 { None } else { now.windows(len).enumerate().filter(|(_, w)| w.iter().zip(&theirs).all(|(a, b)| a.0 == b.0)).map(|w| w.0).min_by_key(|i| i.abs_diff(c.block)) };
    let at = match found {
        Some(i) if both => i + len..i + len,
        Some(i) => i..i + len,
        None => c.block.min(now.len())..c.block.min(now.len()),
    };
    // What followed the block before now follows this; `join` sets apart what has nothing in between.
    let gap = if !at.is_empty() { now[at.end - 1].1.clone() } else if at.start > 0 && !mine.is_empty() { std::mem::take(&mut now[at.start - 1].1) } else { String::new() };
    if let Some(last) = mine.last_mut() {
        last.1 = gap;
    } else if at.end == now.len() && !at.is_empty() && at.start > 0 {
        now[at.start - 1].1 = gap;
    }
    now.splice(at, mine);
    join(now, if text.contains("\r\n") { "\r\n" } else { "\n" })
}

/// Whether `b` still is a block of its own when it comes right after `a` and `gap`.
fn apart(a: &str, gap: &str, b: &str) -> bool {
    let cut = cut(&format!("{a}{gap}{b}"));
    cut.says == [a, b]
}

fn join(blocks: Vec<(String, String)>, nl: &str) -> String {
    let mut out = String::new();
    for (i, (says, gap)) in blocks.iter().enumerate() {
        // Blank lines at the start of a page ride on an empty block, which means nothing further down.
        if i > 0 && says.is_empty() {
            continue;
        }
        out.push_str(says);
        let Some((next, _)) = blocks.get(i + 1).filter(|_| !says.is_empty()) else {
            out.push_str(gap);
            continue;
        };
        if let Some(fence) = markdown::closing(says) {
            out.push_str(nl);
            out.push_str(&fence);
        }
        // Two line breaks always keep them apart, so only tighter places need a look.
        let tight = gap.matches('\n').count() < 2;
        if !tight || apart(says, gap, next) {
            out.push_str(gap);
        } else {
            let list = says.starts_with("- ") && next.starts_with("- ");
            out.push_str(&nl.repeat(if list { 1 } else { 2 }));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sync::Dice;

    fn m(base: &str, mine: &str, now: &str) -> (String, Vec<Clash>) {
        let r = merge_text(base, mine, now);
        (r.text, r.clashes)
    }
    fn clean(text: &str) -> (String, Vec<Clash>) {
        (text.into(), vec![])
    }

    #[test]
    fn neighbours_both_count() {
        assert_eq!(m("a\n\nb\n", "A\n\nb\n", "a\n\nB\n"), clean("A\n\nB\n"));
    }

    #[test]
    fn both_add_at_one_place() {
        assert_eq!(m("a\n", "a\n\nmine\n", "a\n\nnow\n"), clean("a\n\nnow\n\nmine\n"));
        assert_eq!(m("a\n", "a\n\nsame\n", "a\n\nsame\n"), clean("a\n\nsame\n"));
        assert_eq!(m("", "mine", "now"), clean("now\n\nmine"));
        assert_eq!(m("- a\n", "- a\n- mine\n", "- a\n- now\n"), clean("- a\n- now\n- mine\n"));
    }

    #[test]
    fn the_same_paragraph_clashes() {
        assert_eq!(m("a\n", "mine\n", "now\n"), ("now\n".into(), vec![Clash { block: 0, mine: "mine".into(), theirs: "now".into() }]));
        assert_eq!(m("a\n", "same\n", "same\n"), clean("same\n"));
        // The rest is merged all the same.
        let (text, clashes) = m("a\n\nb\n\nc\n", "a1\n\nb\n\nC\n", "a2\n\nb\n\nc\n\nd\n");
        assert_eq!(text, "a2\n\nb\n\nC\n\nd\n");
        assert_eq!(clashes, [Clash { block: 0, mine: "a1".into(), theirs: "a2".into() }]);
    }

    #[test]
    fn removed_here_changed_there() {
        assert_eq!(m("a\n\nb\n", "a\n", "a\n\nB\n"), ("a\n\nB\n".into(), vec![Clash { block: 1, mine: String::new(), theirs: "B".into() }]));
        let (text, clashes) = m("a\n\nb\n\nc\n", "a\n\nB\n\nc\n", "a\n\nc\n");
        assert_eq!(text, "a\n\nc\n");
        assert_eq!(clashes, [Clash { block: 1, mine: "B".into(), theirs: String::new() }]);
        assert_eq!(m("a\n\nb\n", "a\n", "a\n"), clean("a\n"));
    }

    #[test]
    fn a_version_goes_back_in() {
        let c = |block, mine: &str, theirs: &str| Clash { block, mine: mine.into(), theirs: theirs.into() };
        let all = |text: &str, c: Clash| (put_back(text, &c, false), put_back(text, &c, true));
        let two = |a: &str, b: &str| (a.to_string(), b.to_string());
        assert_eq!(all("now\n", c(0, "mine", "now")), two("mine\n", "now\n\nmine\n"));
        // The nearest of two, below what was added since.
        assert_eq!(all("new\n\nnow\n\nb\n\nnow\n", c(0, "mine", "now")), two("new\n\nmine\n\nb\n\nnow\n", "new\n\nnow\n\nmine\n\nb\n\nnow\n"));
        assert_eq!(all("- a\n- now\n- c\n", c(1, "- mine", "- now")), two("- a\n- mine\n- c\n", "- a\n- now\n- mine\n- c\n"));
        // Theirs is gone.
        assert_eq!(all("a\n\nother\n", c(1, "mine", "now")), two("a\n\nmine\n\nother\n", "a\n\nmine\n\nother\n"));
        assert_eq!(all("a\n", c(1, "mine", "")), two("a\n\nmine\n", "a\n\nmine\n"));
        assert_eq!(all("", c(0, "mine", "")), two("mine", "mine"));
        // I had removed it.
        assert_eq!(all("a\n\nnow\n", c(1, "", "now")), two("a\n", "a\n\nnow\n"));
    }

    const PAGES: [&str; 9] = [
        "# H\n\nText **bold**\nsecond line\n\n- a\n- b\n\n  more\n",
        "```rust\nfn a() {\n\n\n}\n```\ntext right after\n\n\n\nfar\n",
        "![[a.png]]\nhttps://youtu.be/aqz-KE-bpKQ\n- x\n```\ncode\n```\n",
        "> [!tip] T\n> body\n>\n> more\n\n| a | b |\n|---|---|\n| 1 | 2 |\n",
        "a\r\n\r\nb\r\n- c\r\n\r\n```\r\nx\r\n\r\ny\r\n```",
        "\n\n  \nlate start\n\n",
        "mixed\r\n\nends\n\r\nhere",
        "```\nnever closed\n\nstill code",
        "",
    ];

    #[test]
    fn nothing_new_changes_nothing() {
        for x in PAGES {
            for y in PAGES {
                assert_eq!(m(x, x, y), clean(y), "{x:?} {y:?}");
                assert_eq!(m(x, y, x), clean(y), "{x:?} {y:?}");
                assert_eq!(m(x, y, y), clean(y), "{x:?} {y:?}");
            }
        }
        // Only the empty lines differ.
        assert_eq!(m("a\n\nb\n", "a\n\n\n\nb\n", "a\n\nb\n"), clean("a\n\n\n\nb\n"));
        assert_eq!(m("a\n\nb\n", "a\n\n\n\nb\n", "a\n\nB\n"), clean("a\n\n\n\nB\n"));
    }

    #[test]
    fn line_ends_and_last_line() {
        assert_eq!(m("a\r\n\r\nb", "a\r\n\r\nb\r\n\r\nc", "A\r\n\r\nb"), clean("A\r\n\r\nb\r\n\r\nc"));
        assert_eq!(m("a\r\n\r\nb", "a\r\n\r\nB", "a\r\n\r\nb\r\n\r\nc"), clean("a\r\n\r\nB\r\n\r\nc"));
    }

    #[test]
    fn blocks_never_run_into_each_other() {
        // `mine` goes between two that had no empty line between them.
        assert_eq!(m("- a\n- b\n", "- a\n\nmine\n\n- b\n", "- a\n- b\n- c\n"), clean("- a\n\nmine\n\n- b\n- c\n"));
        let (text, _) = m("text\n\nend\n", "text\n\nend\n\n```\nopen\n", "text\n\nend\n\nnow\n\n- x\n");
        assert_eq!(text, "text\n\nend\n\nnow\n\n- x\n```\nopen\n");
        // Code that was never closed is closed before something comes after it.
        let (text, _) = m("a\n\nb\n", "```\nopen\n", "a\n\nb\n\nc\n");
        let blocks: Vec<_> = markdown::parse(&text).blocks.into_iter().map(|b| b.text).collect();
        assert!(blocks.contains(&"c".to_string()), "{text:?}");
    }

    #[test]
    fn a_huge_page_is_still_merged() {
        let page = |n: usize, mark: &str| (0..n).map(|i| format!("{mark}{i}\n\n")).collect::<String>();
        let t = std::time::Instant::now();
        let (mine, now) = (page(30_000, "m"), page(30_000, "n"));
        let r = merge_text(&page(30_000, "b"), &mine, &now);
        assert_eq!(r.text, now);
        assert!(r.clashes.iter().any(|c| c.mine.contains("m29999")));
        assert!(t.elapsed().as_secs() < 5, "{:?}", t.elapsed());
    }

    #[test]
    fn nothing_typed_disappears() {
        let mut d = Dice(1);
        for round in 0..2000 {
            let nl = if d.roll(4) == 0 { "\r\n" } else { "\n" };
            let mut made = 0;
            let mut block = |d: &mut Dice, who: &str| {
                made += 1;
                let n = format!("{who}{made}.");
                match d.roll(5) {
                    0 => format!("- {n}"),
                    1 => format!("```{nl}{n}{nl}{nl}end{nl}```"),
                    2 => format!("# {n}"),
                    3 => format!("{n}{nl}second"),
                    _ => n,
                }
            };
            let base: Vec<String> = (0..12).map(|_| block(&mut d, "base")).collect();
            let mut edit = |d: &mut Dice, who: &str| {
                let (mut v, mut new) = (base.clone(), Vec::new());
                for _ in 0..d.roll(6) {
                    let i = d.roll(v.len());
                    match d.roll(4) {
                        0 if !v.is_empty() => drop(v.remove(i)),
                        1 if v.len() > 1 => v.swap(i, 0),
                        2 if !v.is_empty() => {
                            v[i] = block(d, who);
                            new.push(v[i].clone());
                        }
                        _ => {
                            new.push(block(d, who));
                            v.insert(i, new.last().unwrap().clone());
                        }
                    }
                }
                new.retain(|n| v.contains(n));
                (v, new)
            };
            let ((mine, my_new), (now, now_new)) = (edit(&mut d, "mine"), edit(&mut d, "now"));
            let page = |v: &[String]| v.join(&nl.repeat(2)) + nl;
            let r = merge_text(&page(&base), &page(&mine), &page(&now));
            let blocks: Vec<String> = markdown::parse(&r.text).blocks.into_iter().filter_map(|b| b.source).collect();
            for n in &now_new {
                assert!(blocks.contains(n), "{round}: {n:?} of now is gone from {:?}", r.text);
            }
            for n in &my_new {
                assert!(blocks.contains(n) || r.clashes.iter().any(|c| c.mine.contains(n.as_str())), "{round}: {n:?} of mine is gone from {:?}", r.text);
            }
            for c in &r.clashes {
                let theirs = blocks[c.block..].join("\u{0}");
                let first = markdown::parse(&c.theirs).blocks.first().and_then(|b| b.source.clone()).unwrap_or_default();
                assert!(theirs.starts_with(&first), "{round}: {c:?} isn't there in {:?}", r.text);
            }
        }
    }
}
