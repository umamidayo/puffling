//! Inline styles in the editor: per-line highlights for iced's text editor.

use crate::theme::{MONO, resolve};
use iced::advanced::text::highlighter::{self, Highlighter};
use iced::{Font, Theme, font};
use kanban_core::markdown::{Span, Style, web_addresses};
use iced::widget::text_editor::{Cursor, Position};
use std::cmp::Reverse;
use std::ops::Range;

/// Highlights as (line, byte range within the line, style).
pub type LineSpans = Vec<(usize, Range<usize>, Style)>;

/// Splits block-wide spans into per-line pieces, the way iced's editor asks for them.
pub fn line_spans(text: &str, spans: &[Span]) -> LineSpans {
    let mut out = Vec::new();
    let mut start = 0;
    for (n, line) in text.split('\n').enumerate() {
        let end = start + line.len();
        for s in spans {
            let (a, b) = (s.range.start.max(start), s.range.end.min(end));
            if a < b {
                out.push((n, a - start..b - start, s.style.clone()));
            }
        }
        start = end + 1;
    }
    out
}

/// `spans`, and as links the addresses that are just written out.
pub fn with_addresses(text: &str, spans: &[Span]) -> Vec<Span> {
    let mut all = spans.to_vec();
    let taken = |r: &Range<usize>| spans.iter().any(|s| !matches!(s.style, Style::Bold | Style::Italic) && s.range.start < r.end && s.range.end > r.start);
    all.extend(web_addresses(text).into_iter().filter(|r| !taken(r)).map(|range| Span { style: Style::Link(text[range.clone()].into()), range }));
    all
}

/// Puts `new` in place of `range`; spans around it follow, and those within end with it.
pub fn replace(text: &mut String, spans: &mut Vec<Span>, range: Range<usize>, new: &str) {
    text.replace_range(range.clone(), new);
    let to = |x: usize| if x >= range.end { x - range.end + range.start + new.len() } else { x.min(range.start + new.len()) };
    for s in spans.iter_mut() {
        s.range = to(s.range.start)..to(s.range.end);
    }
    spans.retain(|s| s.range.start < s.range.end);
}

/// Feeds a block's spans to iced's text editor, line by line.
pub struct SpanHl {
    spans: LineSpans,
    line: usize,
}

impl Highlighter for SpanHl {
    type Settings = LineSpans;
    type Highlight = Style;
    type Iterator<'a> = std::vec::IntoIter<(Range<usize>, Style)>;

    fn new(settings: &LineSpans) -> Self {
        SpanHl { spans: settings.clone(), line: 0 }
    }

    fn update(&mut self, settings: &LineSpans) {
        self.spans = settings.clone();
        self.line = 0;
    }

    fn change_line(&mut self, line: usize) {
        self.line = self.line.min(line);
    }

    fn highlight_line(&mut self, _line: &str) -> Self::Iterator<'_> {
        let n = self.line;
        self.line += 1;
        self.spans.iter().filter(|(l, ..)| *l == n).map(|(_, r, s)| (r.clone(), s.clone())).collect::<Vec<_>>().into_iter()
    }

    fn current_line(&self) -> usize {
        self.line
    }
}

pub fn format(style: &Style, _: &Theme) -> highlighter::Format<Font> {
    let base = Font::with_name("Segoe UI");
    let (font, color) = match style {
        Style::Bold => (Font { weight: font::Weight::Bold, ..base }, None),
        Style::Italic => (Font { style: font::Style::Italic, ..base }, None),
        Style::Code => (MONO, Some(resolve("orange"))),
        Style::Link(_) | Style::Page(_) => (base, Some(resolve("blue"))),
    };
    highlighter::Format { color, font: Some(font) }
}

/// Moves spans to follow an edit from `old` to `new` (found by common prefix and suffix).
/// Typing right after bold or italic text continues it; links and code don't grow.
pub fn adjust(spans: &mut Vec<Span>, old: &str, new: &str) {
    let mut p = old.bytes().zip(new.bytes()).take_while(|(a, b)| a == b).count();
    while !old.is_char_boundary(p) {
        p -= 1;
    }
    let max = old.len().min(new.len()) - p;
    let mut suf = old.bytes().rev().zip(new.bytes().rev()).take_while(|(a, b)| a == b).count().min(max);
    while !old.is_char_boundary(old.len() - suf) {
        suf -= 1;
    }
    let (rem_end, ins) = (old.len() - suf, new.len() - suf - p);
    let shift = |x: usize| x - rem_end + p + ins;
    for s in spans.iter_mut() {
        let (a, b) = (s.range.start, s.range.end);
        let start = if a < p { a } else if a >= rem_end { shift(a) } else { p + ins };
        let grows = b == p && rem_end == p && matches!(s.style, Style::Bold | Style::Italic);
        let end = if grows { b + ins } else if b <= p { b } else if b >= rem_end { shift(b) } else { p };
        s.range = start..end;
    }
    spans.retain(|s| s.range.start < s.range.end);
}

fn sort(spans: &mut [Span]) {
    spans.sort_by_key(|s| (s.range.start, Reverse(s.range.end)));
}

/// Turns `style` on over `range`, or off if all of the range already has it.
pub fn toggle(spans: &mut Vec<Span>, range: Range<usize>, style: Style) {
    if range.is_empty() {
        return;
    }
    let mut mine: Vec<Range<usize>> = spans.iter().filter(|s| s.style == style).map(|s| s.range.clone()).collect();
    mine.sort_by_key(|r| r.start);
    let mut at = range.start;
    for r in &mine {
        if r.start <= at && r.end > at {
            at = r.end;
        }
    }
    let covered = at >= range.end;
    let mut out = Vec::new();
    for s in spans.drain(..) {
        if s.style != style || s.range.end <= range.start || s.range.start >= range.end {
            out.push(s);
            continue;
        }
        if s.range.start < range.start {
            out.push(Span { range: s.range.start..range.start, style: s.style.clone() });
        }
        if s.range.end > range.end {
            out.push(Span { range: range.end..s.range.end, style: s.style });
        }
    }
    if !covered {
        out.push(Span { range, style: style.clone() });
        // Join touching pieces of this style.
        let (mut same, rest): (Vec<Span>, Vec<Span>) = out.into_iter().partition(|s| s.style == style);
        same.sort_by_key(|s| s.range.start);
        let mut joined: Vec<Span> = Vec::new();
        for s in same {
            match joined.last_mut() {
                Some(l) if s.range.start <= l.range.end => l.range.end = l.range.end.max(s.range.end),
                _ => joined.push(s),
            }
        }
        out = rest.into_iter().chain(joined).collect();
    }
    sort(&mut out);
    *spans = out;
}

/// Sets a link over `range`, replacing any link it overlaps; an empty url removes them.
pub fn set_link(spans: &mut Vec<Span>, range: Range<usize>, url: &str) {
    spans.retain(|s| !(matches!(s.style, Style::Link(_)) && s.range.start < range.end && s.range.end > range.start));
    if !url.trim().is_empty() && !range.is_empty() {
        spans.push(Span { range, style: Style::Link(url.trim().into()) });
    }
    sort(spans);
}

/// The first `**word**` or `*word*` typed as text becomes bold or italic. Returns where the word now ends.
pub fn convert_markers(text: &mut String, spans: &mut Vec<Span>) -> Option<usize> {
    let star = |i: usize| text.as_bytes().get(i) == Some(&b'*');
    let mut found = None;
    'outer: for (m, style) in [(2usize, Style::Bold), (1, Style::Italic)] {
        let marker = &"**"[..m];
        let mut from = 0;
        while let Some(off) = text[from..].find(marker) {
            let i = from + off;
            from = i + 1;
            if (i > 0 && star(i - 1)) || star(i + m) && m == 1 {
                continue;
            }
            let Some(len) = text[i + m..].find(marker) else { continue };
            let c = i + m + len;
            let inner = &text[i + m..c];
            let edged = |ch: Option<char>| ch.is_none_or(char::is_whitespace);
            if inner.is_empty() || inner.contains('*') || edged(inner.chars().next()) || edged(inner.chars().last()) || star(c + m) {
                continue;
            }
            found = Some((i, c, m, style));
            break 'outer;
        }
    }
    let (i, c, m, style) = found?;
    let mut without_close = text.clone();
    without_close.replace_range(c..c + m, "");
    adjust(spans, text, &without_close);
    let mut without_both = without_close.clone();
    without_both.replace_range(i..i + m, "");
    adjust(spans, &without_close, &without_both);
    *text = without_both;
    toggle(spans, i..c - m, style);
    Some(c - m)
}

/// The byte offset of a cursor position in `text`.
pub fn offset_of(text: &str, p: Position) -> usize {
    let mut start = 0;
    for (n, line) in text.split('\n').enumerate() {
        if n == p.line {
            // iced breaks lines at a few rare characters that `\n` doesn't cover; never land inside a letter.
            return start + (0..=p.column.min(line.len())).rev().find(|c| line.is_char_boundary(*c)).unwrap_or(0);
        }
        start += line.len() + 1;
    }
    text.len()
}

pub fn position_of(text: &str, offset: usize) -> Position {
    let before = &text[..offset.min(text.len())];
    let line = before.matches('\n').count();
    Position { line, column: before.len() - before.rfind('\n').map_or(0, |n| n + 1) }
}

/// The selected bytes of `text`, if anything is selected.
pub fn byte_range(text: &str, cursor: Cursor) -> Option<Range<usize>> {
    let (a, b) = (offset_of(text, cursor.position), offset_of(text, cursor.selection?));
    (a != b).then(|| a.min(b)..a.max(b))
}

#[cfg(test)]
mod tests {
    use super::*;
    use kanban_core::markdown::{Span, Style};

    #[test]
    fn line_spans_split_across_lines() {
        let spans = [Span { range: 1..4, style: Style::Bold }, Span { range: 4..5, style: Style::Italic }];
        assert_eq!(line_spans("ab\ncd", &spans), vec![(0, 1..2, Style::Bold), (1, 0..1, Style::Bold), (1, 1..2, Style::Italic)]);
    }

    #[test]
    fn replacing_words_moves_the_spans_around_them() {
        let mut text = "a Fix · Doing b".to_string();
        let r = 2..text.len() - 2;
        let link = Style::Link("card:x".into());
        let mut spans = vec![bold(0..text.len()), Span { range: r.clone(), style: link.clone() }];
        replace(&mut text, &mut spans, r, "Fix · Done and dusted");
        assert_eq!(text, "a Fix · Done and dusted b");
        assert_eq!(spans, vec![bold(0..text.len()), Span { range: 2..text.len() - 2, style: link }]);
    }

    fn bold(r: std::ops::Range<usize>) -> Span {
        Span { range: r, style: Style::Bold }
    }

    #[test]
    fn spans_follow_edits_with_multibyte_text() {
        let cases = [
            ("Xé bc 😀", vec![bold(4..6)]), // before
            ("é bZc 😀", vec![bold(3..6)]), // inside
            ("é bcX 😀", vec![bold(3..6)]), // typed at its end: extends
            ("é bc Y😀", vec![bold(3..5)]), // after
            ("üé bc 😀", vec![bold(5..7)]), // multi-byte before
            ("é bc 😀😀", vec![bold(3..5)]),
        ];
        for (new, want) in cases {
            let mut spans = vec![bold(3..5)];
            adjust(&mut spans, "é bc 😀", new);
            assert_eq!(spans, want, "{new}");
        }
        // A link doesn't grow when typing at its end.
        let mut spans = vec![Span { range: 0..2, style: Style::Link("u".into()) }];
        adjust(&mut spans, "ab", "abc");
        assert_eq!(spans[0].range, 0..2);
    }

    #[test]
    fn deleting_across_a_span_trims_it() {
        let mut spans = vec![bold(3..5)];
        adjust(&mut spans, "ab cd ef", "ad ef");
        assert_eq!(spans, vec![bold(1..2)]);
        let mut spans = vec![bold(3..5)];
        adjust(&mut spans, "ab cd ef", "ab  ef");
        assert!(spans.is_empty());
        let mut spans = vec![bold(3..5)];
        adjust(&mut spans, "ab cd ef", "");
        assert!(spans.is_empty());
    }

    #[test]
    fn toggle_bold_on_and_off() {
        let mut spans = Vec::new();
        toggle(&mut spans, 0..3, Style::Bold);
        assert_eq!(spans, vec![bold(0..3)]);
        toggle(&mut spans, 1..2, Style::Bold);
        assert_eq!(spans, vec![bold(0..1), bold(2..3)]);
        toggle(&mut spans, 0..3, Style::Bold);
        assert_eq!(spans, vec![bold(0..3)]);
        toggle(&mut spans, 0..3, Style::Italic);
        assert_eq!(spans.len(), 2);
    }

    #[test]
    fn typed_markers_convert() {
        let (mut t, mut s) = ("say **hi** now".to_string(), Vec::new());
        assert_eq!(convert_markers(&mut t, &mut s), Some(6));
        assert_eq!((t.as_str(), s), ("say hi now", vec![bold(4..6)]));
        let (mut t, mut s) = ("é *it*".to_string(), Vec::new());
        assert_eq!(convert_markers(&mut t, &mut s), Some(5));
        assert_eq!((t.as_str(), s), ("é it", vec![Span { range: 3..5, style: Style::Italic }]));
        for plain in ["2 * 3 * 4", "**", "* x*", "a ** b"] {
            let (mut t, mut s) = (plain.to_string(), Vec::new());
            assert_eq!(convert_markers(&mut t, &mut s), None, "{plain}");
            assert_eq!(t, plain);
        }
    }

    #[test]
    fn selection_to_byte_range_handles_multiline() {
        use iced::widget::text_editor::{Cursor, Position};
        let c = Cursor { position: Position { line: 2, column: 1 }, selection: Some(Position { line: 1, column: 1 }) };
        assert_eq!(byte_range("ab\ncdé\nf", c), Some(4..9));
        assert_eq!(position_of("ab\ncdé\nf", 9), Position { line: 2, column: 1 });
        let none = Cursor { position: Position { line: 0, column: 1 }, selection: None };
        assert_eq!(byte_range("ab", none), None);
    }
}
