//! Inline styles in the editor: per-line highlights for iced's text editor.

use crate::theme::{MONO, resolve};
use iced::advanced::text::highlighter::{self, Highlighter};
use iced::{Font, Theme, font};
use kanban_core::markdown::{Span, Style};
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
        Style::Link(_) => (base, Some(resolve("blue"))),
    };
    highlighter::Format { color, font: Some(font) }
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
}
