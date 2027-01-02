//! Reads the Markdown that the page editor keeps as written (tables, numbered and nested lists, tasks, small
//! headings, quotes), only to draw it. The text itself stays the source of truth: only the task that's ticked or the
//! cell that's typed in is written back.

use crate::markdown::{Span, inline_parse, loose_links};

/// Text to show, and its styles.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Words {
    pub text: String,
    pub spans: Vec<Span>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
    Right,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Mark {
    Dot,
    /// As it's written: `1.` or `2)`.
    Number(String),
    /// `line` is where it is in the Markdown, for `tick`.
    Task { done: bool, line: usize },
}

#[derive(Debug, Clone, PartialEq)]
pub enum Part {
    /// Its level, 1 to 6.
    Heading(u8, Words),
    Text(Words),
    Item { depth: usize, mark: Mark, words: Words },
    Quote(Vec<Part>),
    /// Every row has as many cells as `head`, which is on `line`; the rows start two lines under it.
    Table { line: usize, align: Vec<Align>, head: Vec<Words>, rows: Vec<Vec<Words>> },
    Divider,
    /// Code within a list, HTML, and the like: shown as it's written.
    Raw(String),
    /// Fenced code inside a list or quote: the language after its fence, and the code.
    Code(String, String),
}

/// Quotes in quotes deeper than this are shown as they're written.
const DEEPEST: usize = 6;

pub fn parts(md: &str) -> Vec<Part> {
    let lines: Vec<&str> = md.lines().collect();
    if lines.len() > 1 && lines[0].trim_end() == "---" {
        // Front matter.
        return vec![Part::Raw(md.into())];
    }
    read(&lines, 0, 0)
}

/// `md` with the task on `line` ticked, or not any more. `None`: there's no task.
pub fn tick(md: &str, line: usize) -> Option<String> {
    let mut lines: Vec<String> = md.split_inclusive('\n').map(String::from).collect();
    let l = lines.get_mut(line)?;
    let at = ["[ ]", "[x]", "[X]"].iter().filter_map(|b| l.find(b)).min()?;
    let on = if l[at..].starts_with("[ ]") { "[x]" } else { "[ ]" };
    l.replace_range(at..at + 3, on);
    Some(lines.concat())
}

/// What's still being collected: its lines are joined before their styles are read, as those can go over line ends.
enum Open {
    Text(String),
    Item(usize, Mark, String),
}

fn read(lines: &[&str], from: usize, deep: usize) -> Vec<Part> {
    let mut out = Vec::new();
    let mut open: Option<Open> = None;
    // How far in each list around this line starts.
    let mut lists: Vec<usize> = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let l = lines[i];
        let t = l.trim();
        let indent = l.chars().take_while(|c| c.is_whitespace()).map(|c| if c == '\t' { 4 } else { 1 }).sum::<usize>();
        let fence = ["```", "~~~"].into_iter().find(|f| t.starts_with(f));
        let same = |c: char| t.chars().filter(|x| !x.is_whitespace()).all(|x| x == c) && t.matches(c).count() >= 3;
        if t.is_empty() {
            close(&mut out, &mut open);
        } else if let Some(f) = fence {
            close(&mut out, &mut open);
            let n = lines[i + 1..].iter().position(|l| l.trim().starts_with(f)).unwrap_or(lines.len() - i - 1);
            let code = &lines[i + 1..i + 1 + n];
            let lang = t.trim_start_matches(['`', '~']).split_whitespace().next().unwrap_or_default().to_string();
            out.push(Part::Code(lang, code.iter().map(|l| l.get(indent..).filter(|_| l[..indent.min(l.len())].trim().is_empty()).unwrap_or(l.trim_start())).collect::<Vec<_>>().join("\n")));
            i += n + 1;
        } else if let Some((align, head)) = table(l, lines.get(i + 1)) {
            close(&mut out, &mut open);
            let n = lines[i + 2..].iter().take_while(|l| l.contains('|')).count();
            let rows = lines[i + 2..i + 2 + n].iter().map(|l| {
                let mut c = cells(l);
                // More cells than columns: nothing written may go missing.
                if c.len() > head.len() {
                    let rest = c.split_off(head.len() - 1).join(" | ");
                    c.push(rest);
                }
                c.resize(head.len(), String::new());
                c.iter().map(|c| words(c)).collect()
            }).collect();
            out.push(Part::Table { line: from + i, align, head: head.iter().map(|c| words(c)).collect(), rows });
            i += n + 1;
        } else if let (Some(Open::Text(s)), Some(level)) = (&open, if t.chars().all(|c| c == '=') { Some(1) } else if t.chars().all(|c| c == '-') { Some(2) } else { None }) {
            out.push(Part::Heading(level, words(s)));
            open = None;
        } else if same('-') || same('*') || same('_') {
            close(&mut out, &mut open);
            lists.clear();
            out.push(Part::Divider);
        } else if let Some((mark, rest)) = item(t, from + i) {
            close(&mut out, &mut open);
            lists.retain(|x| *x < indent);
            lists.push(indent);
            open = Some(Open::Item(lists.len() - 1, mark, rest.into()));
        } else if let Some((level, rest)) = heading(t) {
            close(&mut out, &mut open);
            lists.clear();
            out.push(Part::Heading(level, words(rest)));
        } else if t.starts_with('>') {
            close(&mut out, &mut open);
            let n = lines[i..].iter().take_while(|l| l.trim_start().starts_with('>')).count();
            let inner: Vec<&str> = lines[i..i + n].iter().map(|l| l.trim_start()[1..].strip_prefix(' ').unwrap_or(&l.trim_start()[1..])).collect();
            out.push(if deep < DEEPEST { Part::Quote(read(&inner, from + i, deep + 1)) } else { Part::Raw(inner.join("\n")) });
            i += n - 1;
        } else if open.is_none() && (t.starts_with('<') && t[1..].starts_with(|c: char| c.is_ascii_alphabetic() || "/!?".contains(c)) || indent >= 4 && lists.is_empty()) {
            let n = lines[i..].iter().take_while(|l| !l.trim().is_empty()).count();
            out.push(Part::Raw(lines[i..i + n].join("\n")));
            i += n - 1;
        } else {
            match &mut open {
                // Lines of a paragraph stay lines, as in the page's other text.
                Some(Open::Text(s)) => *s += &format!("\n{t}"),
                Some(Open::Item(_, _, s)) => *s += &format!(" {t}"),
                None => open = Some(Open::Text(callout(t))),
            }
        }
        i += 1;
    }
    close(&mut out, &mut open);
    out
}

fn close(out: &mut Vec<Part>, open: &mut Option<Open>) {
    out.extend(open.take().map(|o| match o {
        Open::Text(s) => Part::Text(words(&s)),
        Open::Item(depth, mark, s) => Part::Item { depth, mark, words: words(&s) },
    }));
}

/// `[!important] Title` at the start of a quote, as a bold line.
fn callout(t: &str) -> String {
    let Some((name, title)) = t.strip_prefix("[!").and_then(|r| r.split_once(']')) else { return t.into() };
    let title = title.trim_start_matches(['+', '-']).trim();
    format!("**{}**", if title.is_empty() { name } else { title })
}

/// The styles of `md`; what the editor doesn't know stays as it's written.
fn words(md: &str) -> Words {
    let md = md.trim();
    let (text, spans) = inline_parse(md).or_else(|| inline_parse(&loose_links(md))).unwrap_or_else(|| (md.into(), Vec::new()));
    Words { text, spans }
}

fn heading(t: &str) -> Option<(u8, &str)> {
    let n = t.chars().take_while(|c| *c == '#').count();
    ((1..=6).contains(&n) && t[n..].starts_with(' ')).then(|| (n as u8, t[n..].trim().trim_end_matches('#')))
}

fn item(t: &str, line: usize) -> Option<(Mark, &str)> {
    let digits = t.chars().take_while(char::is_ascii_digit).count();
    let n = if digits > 0 && t[digits..].starts_with(['.', ')']) { digits + 1 } else { usize::from(t.starts_with(['-', '*', '+'])) };
    let rest = &t[n..];
    if n == 0 || !(rest.is_empty() || rest.starts_with([' ', '\t'])) {
        return None;
    }
    let rest = rest.trim_start();
    for (sign, done) in [("[ ]", false), ("[x]", true), ("[X]", true)] {
        if let Some(r) = rest.strip_prefix(sign).filter(|r| r.is_empty() || r.starts_with(' ')) {
            return Some((Mark::Task { done, line }, r));
        }
    }
    Some((if digits > 0 { Mark::Number(t[..n].into()) } else { Mark::Dot }, rest))
}

/// The columns and heads of the table that `l` and the line under it start.
fn table(l: &str, under: Option<&&str>) -> Option<(Vec<Align>, Vec<String>)> {
    if !l.contains('|') {
        return None;
    }
    let align: Option<Vec<Align>> = cells(under.filter(|u| u.contains('-'))?).iter().map(|c| {
        let line = c.trim_start_matches(':').trim_end_matches(':');
        (!line.is_empty() && line.chars().all(|c| c == '-')).then(|| match (c.starts_with(':'), c.ends_with(':')) {
            (true, true) => Align::Center,
            (false, true) => Align::Right,
            _ => Align::Left,
        })
    }).collect();
    let (align, head) = (align?, cells(l));
    (align.len() == head.len()).then_some((align, head))
}

/// Where the cells of a table row are in it, without the bars. `\\|` is a bar within one.
fn places(l: &str) -> Vec<std::ops::Range<usize>> {
    let end = l.trim_end().len();
    let mut at = l.len() - l.trim_start().len();
    at += usize::from(l[at..].starts_with('|'));
    let (mut out, mut was) = (Vec::new(), ' ');
    let first = at;
    for (i, c) in l[..end].char_indices().filter(|(i, _)| *i >= first) {
        if c == '|' && was != '\\' {
            out.push(at..i);
            at = i + 1;
        }
        was = c;
    }
    if out.is_empty() || at < end {
        out.push(at.min(end)..end);
    }
    out
}

fn cells(l: &str) -> Vec<String> {
    places(l).into_iter().map(|r| l[r].trim().replace("\\|", "|")).collect()
}

/// A cell of a table: the line its row is on, its column, and how many columns the table has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cell {
    pub line: usize,
    pub col: usize,
    pub cols: usize,
}

/// A table's row as it's written; none of one in a quote, whose lines start with its sign.
fn row_of(md: &str, c: Cell) -> Option<&str> {
    md.split('\n').nth(c.line).filter(|l| l.contains('|') && !l.trim_start().starts_with('>') && c.col < c.cols)
}

/// What the cell says, as Markdown.
pub fn cell(md: &str, c: Cell) -> Option<String> {
    let all = cells(row_of(md, c)?);
    // The last column holds what's too much.
    Some(if c.col + 1 == c.cols { all.get(c.col..).unwrap_or_default().join(" | ") } else { all.get(c.col).cloned().unwrap_or_default() })
}

/// `md` with `text` in the cell. The rest stays as it's written.
pub fn set_cell(md: &str, c: Cell, text: &str) -> Option<String> {
    let l = row_of(md, c)?;
    let text = text.replace(['\n', '\r'], " ").trim().replace('|', "\\|");
    let at = places(l);
    let row = match at.get(c.col) {
        Some(r) => {
            let end = if c.col + 1 == c.cols { at[at.len() - 1].end } else { r.end };
            format!("{} {text} {}", &l[..r.start], &l[end..])
        }
        // A short row: the cells up to this one are added.
        None => format!("{} |{} {text} |", l.trim_end().trim_end_matches('|').trim_end(), "  |".repeat(c.col - at.len())),
    };
    Some(with_line(md, c.line, Some(&row), None))
}

/// `md` with an empty row under the one on `line`.
pub fn add_row(md: &str, c: Cell) -> Option<String> {
    let l = row_of(md, c)?;
    Some(with_line(md, c.line, Some(l), Some(&format!("|{}", "  |".repeat(c.cols)))))
}

pub fn remove_row(md: &str, c: Cell) -> Option<String> {
    row_of(md, c)?;
    Some(with_line(md, c.line, None, None))
}

fn with_line(md: &str, line: usize, now: Option<&str>, after: Option<&str>) -> String {
    let mut all: Vec<&str> = md.split('\n').collect();
    all.splice(line..=line, now.into_iter().chain(after));
    all.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::markdown::Style;

    fn plain(s: &str) -> Words {
        Words { text: s.into(), spans: Vec::new() }
    }

    #[test]
    fn tables_keep_every_cell() {
        let p = parts("| ID | What **it** is |\n|---|:-:|\n| 1 | a \\| b |\n| 2 |\n| 3 | x | y |\nafter");
        let Part::Table { align, head, rows, .. } = &p[0] else { panic!("{p:?}") };
        assert_eq!(*align, [Align::Left, Align::Center]);
        assert_eq!(head[1], Words { text: "What it is".into(), spans: vec![Span { range: 5..7, style: Style::Bold }] });
        assert_eq!(rows[0], [plain("1"), plain("a | b")]);
        assert_eq!(rows[1], [plain("2"), plain("")]);
        assert_eq!(rows[2], [plain("3"), plain("x | y")]);
        assert_eq!(p[1], Part::Text(plain("after")));
        assert!(matches!(parts("a | b\nc")[0], Part::Text(_)));
    }

    #[test]
    fn lists_nest_and_tasks_tick() {
        let md = "1. one\n   goes on\n   - in\n2. two\n- [ ] do\n  - [x] done";
        let item = |depth, mark, s: &str| Part::Item { depth, mark, words: plain(s) };
        assert_eq!(parts(md), [
            item(0, Mark::Number("1.".into()), "one goes on"),
            item(1, Mark::Dot, "in"),
            item(0, Mark::Number("2.".into()), "two"),
            item(0, Mark::Task { done: false, line: 4 }, "do"),
            item(1, Mark::Task { done: true, line: 5 }, "done"),
        ]);
        assert_eq!(tick(md, 4).unwrap(), md.replace("[ ]", "[x]"));
        assert_eq!(tick("- [x] a\r\n", 0).unwrap(), "- [ ] a\r\n");
        assert_eq!(tick(md, 0), None);
        assert_eq!(tick(md, 99), None);
        // A task in a quote knows its own line.
        assert_eq!(parts("> a\n> - [ ] b"), [Part::Quote(vec![Part::Text(plain("a")), item(0, Mark::Task { done: false, line: 1 }, "b")])]);
    }

    #[test]
    fn the_rest_is_drawn_or_shown_as_written() {
        assert_eq!(parts("### Three\ntext"), [Part::Heading(3, plain("Three")), Part::Text(plain("text"))]);
        assert_eq!(parts("Title\n==="), [Part::Heading(1, plain("Title"))]);
        assert_eq!(parts("***"), [Part::Divider]);
        assert_eq!(parts("- a\n  ```lua title=\"a\"\n  x\n    y\n  ```")[1], Part::Code("lua".into(), "x\n  y".into()));
        assert_eq!(parts("<b>x</b>"), [Part::Raw("<b>x</b>".into())]);
        assert!(matches!(parts("---\na: 1\n---")[..], [Part::Raw(_)]));
        // Signs the editor doesn't model don't take the styles of the rest away.
        let w = words("**a** list[0] <T> ~~b~~ and [[Page|p]] `c[1]`");
        assert_eq!(w.text, "a list[0] <T> ~~b~~ and p c[1]");
        assert_eq!(w.spans.len(), 3);
        // Nothing here may panic or hang.
        for s in ["", "|", "|\n|-|", "||\n|-|", ">", &">".repeat(5000), "```", "é\n\t```\né", "   ```\n é\n", "-", "1.", "[", "[](", "`", &"[".repeat(20_000)] {
            parts(s);
        }
    }

    #[test]
    fn a_cell_is_edited_and_the_rest_stays() {
        let md = "| ID | Note |\n|--|:-:|\n| 1 | a \\| b |\n|2|x|y|\n| 3\nend";
        let at = |line, col| Cell { line, col, cols: 2 };
        assert_eq!(cell(md, at(2, 1)).unwrap(), "a | b");
        assert_eq!(cell(md, at(3, 1)).unwrap(), "x | y", "nothing written goes missing");
        assert_eq!(set_cell(md, at(2, 1), " c|d\n").unwrap(), md.replace("a \\| b", "c\\|d"));
        assert_eq!(set_cell(md, at(3, 1), "z").unwrap(), md.replace("x|y|", " z |"));
        assert_eq!(set_cell(md, at(0, 0), "No").unwrap(), md.replace("ID", "No"));
        let short = set_cell("| a | b | c |\n|--|--|--|\n| 3 |", Cell { line: 2, col: 2, cols: 3 }, "z").unwrap();
        assert!(short.ends_with("| 3 |  | z |"), "{short}");
        assert_eq!(cells("| 3 |  | z |"), ["3", "", "z"]);
        assert_eq!(add_row(md, at(2, 0)).unwrap(), md.replace("b |\n|2", "b |\n|  |  |\n|2"));
        assert_eq!(remove_row(md, at(3, 0)).unwrap(), md.replace("|2|x|y|\n", ""));
        assert!(set_cell(md, at(5, 0), "z").is_none() && set_cell("> | a |", at(0, 0), "z").is_none() && cell(md, at(9, 0)).is_none());
    }
}
