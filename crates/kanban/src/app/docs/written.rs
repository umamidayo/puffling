//! Draws the blocks that are kept as written (tables, numbered and nested lists, tasks, small headings, quotes) as what
//! they say, and lets their Markdown be edited in place.
use super::editor::{self, Goal, Msg};
use super::spans::{format, with_addresses};
use crate::app::{App, Message};
use crate::theme::{MONO, SEMIBOLD, SOFT, alpha, code_box, mix, on, tok, ts};
use crate::widgets::controls::round;
use crate::widgets::lead::{Lead, told};
use crate::widgets::live::{glyph, live};
use iced::widget::{Space, column, container, mouse_area, rich_text, row, span, stack, text};
use iced::{Color, Element, Fill, Font, Length, Padding, Theme, alignment};
use crate::widgets::controls::action;
use iced::widget::text_input;
use kanban_core::parts::{Align, Cell, Mark, Part, Words, parts};

fn emsg(m: Msg) -> Message {
    Message::Docs(super::Msg::Editor(m))
}

fn words<'a>(app: &'a App, w: &Words, size: f32, font: Font) -> Element<'a, Message> {
    let styles = with_addresses(&w.text, &w.spans);
    let mut cuts: Vec<usize> = styles.iter().flat_map(|s| [s.range.start, s.range.end]).chain([0, w.text.len()]).collect();
    cuts.sort_unstable();
    cuts.dedup();
    let mut out: Vec<text::Span<'a, Goal, Font>> = Vec::new();
    let mut leads: Vec<Option<Lead<'a>>> = Vec::new();
    for at in cuts.windows(2) {
        let mut to = None;
        let mut s = span(w.text[at[0]..at[1]].to_string());
        let mut f = font;
        for style in styles.iter().filter(|s| s.range.start <= at[0] && at[1] <= s.range.end) {
            let look = format(&style.style, &Theme::Dark);
            if let Some(l) = look.font {
                f = Font { family: if l.family == MONO.family || f.family == MONO.family { MONO.family } else { l.family }, weight: if l.weight == Font::DEFAULT.weight { f.weight } else { l.weight }, style: if l.style == Font::DEFAULT.style { f.style } else { l.style }, ..f };
            }
            s = s.color_maybe(look.color);
            if let Some(g) = editor::goal(&style.style).or_else(|| editor::code_goal(&w.text[style.range.clone()], &style.style)) {
                s = s.link(g.clone());
                to = Some(g);
            }
        }
        out.push(s.font(f));
        leads.push(to.map(|g| Box::new(move || app.leads_to(&g)) as Lead<'a>));
    }
    let linked = leads.iter().any(Option::is_some).then(|| out.clone());
    let shown = rich_text(out).size(ts(size)).font(font).wrapping(text::Wrapping::WordOrGlyph).on_link_click(|g| Message::Docs(super::Msg::Go(g)));
    match linked {
        Some(spans) => told(shown, spans, leads, ts(size), font),
        None => shown.into(),
    }
}

/// A column of numbers or the like has just the room it needs. The others share the rest by what their longest text
/// needs, but no more than a paragraph's line, and never less than their longest word.
fn widths(head: &[Words], rows: &[Vec<Words>]) -> Vec<Length> {
    let letters: Vec<usize> = (0..head.len())
        .map(|c| {
            let (mut long, mut word) = (0, 0);
            for w in rows.iter().map(|r| &r[c]).chain([&head[c]]) {
                long = long.max(w.text.chars().count());
                word = word.max(w.text.split_whitespace().map(|w| w.chars().count()).max().unwrap_or(0));
            }
            // The cell's own padding is about 3 letters.
            long.min(60).max(word.min(24)) + 3
        })
        .collect();
    let all_short = letters.iter().all(|n| *n <= 9);
    letters.into_iter().map(|n| if n <= 9 && !all_short { Length::Fixed(ts(n as f32 * 8.0)) } else { Length::FillPortion(n as u16) }).collect()
}

/// The cell that's typed in, and what's typed.
type Typed<'a> = Option<(Cell, &'a str)>;

fn table<'a>(app: &'a App, i: usize, first: usize, align: &[Align], head: &[Words], rows: &[Vec<Words>], typed: Typed<'_>) -> Element<'a, Message> {
    let wide = widths(head, rows);
    let line = |cells: &[Words], font: Font, line: usize| {
        row(cells.iter().enumerate().map(|(c, w)| {
            let x = match align[c] {
                Align::Left => alignment::Horizontal::Left,
                Align::Center => alignment::Horizontal::Center,
                Align::Right => alignment::Horizontal::Right,
            };
            let at = Cell { line, col: c, cols: head.len() };
            if let Some((_, v)) = typed.filter(|t| t.0 == at) {
                let input = text_input("", v).id(editor::CELL_ID).on_input(|v| emsg(Msg::CellInput(v))).on_submit(emsg(Msg::CellNext)).size(ts(13.0)).padding([5, 8]).style(crate::theme::text_input_style);
                return container(container(input).style(crate::theme::fill(crate::theme::alpha(tok().accent, 0.28), 8.0))).width(wide[c]).padding([2, 2]).into();
            }
            mouse_area(container(words(app, w, 13.0, font)).width(wide[c]).padding([7, 10]).align_x(x)).on_press(emsg(Msg::Cell(i, Some(at)))).into()
        }))
    };
    let mut col = column![container(line(head, SEMIBOLD, first)).width(Fill).style(|_| {
        let round = iced::border::radius(0.0).top_left(14.0).top_right(14.0);
        container::Style { background: Some(alpha(tok().accent, 0.16).into()), border: iced::Border { radius: round, ..Default::default() }, ..Default::default() }
    })];
    for (n, r) in rows.iter().enumerate() {
        let shade = if n % 2 == 1 { alpha(tok().text, 0.035) } else { Color::TRANSPARENT };
        col = col.push(container(line(r, Font::with_name("Segoe UI"), first + 2 + n)).width(Fill).style(move |_| container::Style { background: Some(shade.into()), ..Default::default() }));
    }
    let all = container(col).width(Fill).padding(Padding::ZERO.bottom(6)).style(|t| crate::theme::fill(tok().tool, 14.0)(t));
    let Some((at, _)) = typed.filter(|t| (first..first + 2 + rows.len()).contains(&t.0.line)) else { return all.into() };
    let tools = row![action("plus", "Add row").on_press(emsg(Msg::Row(true)))]
        .push((at.line > first).then(|| action("trash-2", "Remove row").danger().on_press(emsg(Msg::Row(false)))))
        .push(action("check", "Done").on_press(emsg(Msg::Cell(i, None))));
    column![all, tools.spacing(8)].spacing(6).into()
}

fn tick<'a>(i: usize, done: bool, line: usize) -> Element<'a, Message> {
    let (d, g) = (ts(18.0), glyph("check"));
    live(Space::new().width(d).height(d), move |p, l| {
        let (t, at) = (tok(), p.bounds.center());
        p.circle(at, d, if done { t.accent } else { mix(t.muted, t.accent, l.hover) });
        if done {
            p.icon(&g, at, d * 0.66, on(t.accent), 0.0);
        } else {
            p.circle(at, d - 4.0, t.panel);
        }
    })
    .on_press(emsg(Msg::Tick(i, line)))
    .into()
}

fn part<'a>(app: &'a App, i: usize, p: &Part, typed: Typed<'_>) -> Element<'a, Message> {
    let body = Font::with_name("Segoe UI");
    match p {
        Part::Heading(level, w) => container(words(app, w, [21.0, 17.0, 15.0][usize::from(*level - 1).min(2)], SEMIBOLD)).padding(Padding::new(2.0).top(6).left(4)).into(),
        Part::Text(w) => container(words(app, w, 14.0, body)).padding([2, 4]).into(),
        Part::Item { depth, mark, words: w } => {
            let sign: Element<'a, Message> = match mark {
                Mark::Dot => text(if depth % 2 == 0 { "•" } else { "◦" }).size(ts(14.0)).color(SOFT).into(),
                Mark::Number(n) => text(n.clone()).size(ts(14.0)).color(SOFT).into(),
                Mark::Task { done, line } => tick(i, *done, *line),
            };
            row![sign, container(words(app, w, 14.0, body)).width(Fill)].spacing(8).padding(Padding::new(2.0).left(8.0 + 22.0 * (*depth).min(8) as f32)).into()
        }
        Part::Quote(inner) => {
            let bar = container(Space::new().width(3).height(Fill)).style(|t| crate::theme::fill(alpha(tok().accent, 0.6), 2.0)(t));
            // The bar is as high as the words, which lay the stack out.
            let words = container(all(app, i, inner, None)).width(Fill).padding(Padding::ZERO.left(14));
            container(stack![words, bar]).padding(Padding::new(4.0).left(6)).into()
        }
        Part::Table { line, align, head, rows } => table(app, i, *line, align, head, rows, typed),
        Part::Divider => container(container(Space::new().height(3).width(Fill)).style(|t| crate::theme::fill(tok().line, 2.0)(t))).padding([9, 4]).into(),
        Part::Code(lang, s) => container(crate::code::read_only(s, crate::code::lang_for(lang, s), usize::MAX)).padding([10, 12]).width(Fill).style(code_box).into(),
        Part::Raw(s) => container(text(s.clone()).font(MONO).size(ts(12.0)).color(SOFT)).padding([10, 12]).width(Fill).style(code_box).into(),
    }
}

fn all<'a>(app: &'a App, i: usize, parts: &[Part], typed: Typed<'_>) -> Element<'a, Message> {
    column(parts.iter().map(|p| part(app, i, p, typed))).spacing(4).width(Fill).into()
}

/// Block `i` as it reads. A click on its words edits them, like the page's other text, and one on a cell of a table
/// types in it; `typed` is that cell. A pencil shows a table's Markdown.
pub fn view<'a>(app: &'a App, i: usize, md: &str, typed: Typed<'_>) -> Element<'a, Message> {
    let parts = parts(md);
    let big = parts.iter().any(|p| matches!(p, Part::Table { .. } | Part::Raw(_) | Part::Code(..)));
    let shown = all(app, i, &parts, typed);
    if !big {
        return mouse_area(shown).on_press(emsg(Msg::Raw(i))).into();
    }
    let pencil = round("pencil", "Edit as Markdown", Some(emsg(Msg::Raw(i))));
    row![shown, pencil].spacing(4).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn narrow_columns_stay_narrow() {
        let w = |s: &str| Words { text: s.into(), spans: Vec::new() };
        let long = "word ".repeat(100);
        assert_eq!(widths(&[w("ID"), w("What")], &[vec![w("12"), w(&long)]]), [Length::Fixed(ts(40.0)), Length::FillPortion(63)]);
        assert_eq!(widths(&[w("A"), w("B")], &[]), [Length::FillPortion(4); 2], "short ones alone fill the page");
    }
}
