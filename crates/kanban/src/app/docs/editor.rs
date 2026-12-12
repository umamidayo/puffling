//! The page editor: one iced text editor per text block, with inline styles drawn by `SpanHl`.
use super::spans::{SpanHl, format, line_spans};
use crate::app::Message;
use crate::icons;
use crate::theme::{MONO, SEMIBOLD, SOFT, alpha, resolve, tok, ts};
use iced::widget::{Space, column, container, row, text, text_editor, text_input};
use iced::{Alignment, Border, Color, Element, Fill, Font, Padding, Theme};
use kanban_core::markdown::{self, Block, CalloutKind, Kind, Page};
use std::time::Instant;

pub struct Editor {
    pub title: String,
    pub page: Page,
    /// One per block, same order; only text-like blocks are shown with theirs.
    pub contents: Vec<text_editor::Content>,
    pub focus: Option<usize>,
    /// When unsaved typing started; autosave runs once it's old enough.
    pub dirty_at: Option<Instant>,
    /// The page as it now is on disk, when that changed under unsaved typing.
    #[allow(dead_code)] // read by the conflict bar (task 6)
    pub conflict: Option<String>,
}

#[derive(Debug, Clone)]
pub enum Msg {
    Edit(usize, text_editor::Action),
    CalloutTitle(usize, String),
}

fn emsg(m: Msg) -> Message {
    Message::Docs(super::Msg::Editor(m))
}

impl Editor {
    pub fn load(title: &str, text: &str) -> Editor {
        let page = markdown::parse(text);
        let contents = page.blocks.iter().map(|b| text_editor::Content::with_text(&b.text)).collect();
        Editor { title: title.into(), page, contents, focus: None, dirty_at: None, conflict: None }
    }

    fn touch(&mut self, i: usize) {
        self.page.blocks[i].source = None;
        self.dirty_at.get_or_insert_with(Instant::now);
    }

    pub fn update(&mut self, m: Msg) {
        match m {
            Msg::Edit(i, action) => {
                let Some(content) = self.contents.get_mut(i) else { return };
                self.focus = Some(i);
                content.perform(action);
            }
            Msg::CalloutTitle(i, v) => {
                if let Some(Kind::Callout { title, .. }) = self.page.blocks.get_mut(i).map(|b| &mut b.kind) {
                    *title = v;
                    self.touch(i);
                }
            }
        }
    }
}

fn plain(_: &Theme, _: text_editor::Status) -> text_editor::Style {
    let t = tok();
    text_editor::Style { background: Color::TRANSPARENT.into(), border: Border::default(), placeholder: t.muted, value: t.text, selection: alpha(t.accent, 0.4) }
}

fn boxed(bg: Color, line: Color) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style { background: Some(bg.into()), border: Border { color: line, width: 1.0, radius: 8.0.into() }, ..Default::default() }
}

fn edit(e: &Editor, i: usize, size: f32, font: Font) -> Element<'_, Message> {
    let b = &e.page.blocks[i];
    text_editor(&e.contents[i])
        .on_action(move |a| emsg(Msg::Edit(i, a)))
        .highlight_with::<SpanHl>(line_spans(&b.text, &b.spans), format)
        .font(font)
        .size(ts(size))
        .padding([2, 4])
        .style(plain)
        .into()
}

fn callout_look(k: CalloutKind) -> (&'static str, Color) {
    match k {
        CalloutKind::Warning => ("triangle-alert", resolve("yellow")),
        CalloutKind::Tip => ("lightbulb", resolve("green")),
        CalloutKind::Note => ("info", resolve("blue")),
        CalloutKind::Danger => ("octagon-alert", resolve("red")),
    }
}

/// Embeds and bare video links are kept as written until media blocks exist.
fn is_media(raw: &str) -> bool {
    let t = raw.trim();
    t.starts_with("![[") || (t.starts_with("http") && (t.contains("youtube.com/") || t.contains("youtu.be/")))
}

fn block_view<'a>(e: &'a Editor, i: usize, b: &'a Block) -> Element<'a, Message> {
    let body = Font::with_name("Segoe UI");
    match &b.kind {
        Kind::Text => edit(e, i, 14.0, body),
        Kind::Heading => container(edit(e, i, 21.0, SEMIBOLD)).padding(Padding::ZERO.top(8)).into(),
        Kind::Subheading => container(edit(e, i, 17.0, SEMIBOLD)).padding(Padding::ZERO.top(4)).into(),
        Kind::Bullet => row![text("•").size(ts(14.0)).color(SOFT), edit(e, i, 14.0, body)].spacing(6).padding(Padding::ZERO.left(8)).into(),
        Kind::Callout { kind, title } => {
            let (icon, color) = callout_look(*kind);
            let title = text_input("Title", title)
                .on_input(move |v| emsg(Msg::CalloutTitle(i, v)))
                .font(SEMIBOLD)
                .size(ts(14.0))
                .padding([2, 4])
                .style(move |_, _| text_input::Style {
                    background: Color::TRANSPARENT.into(),
                    border: Border::default(),
                    icon: color,
                    placeholder: tok().muted,
                    value: color,
                    selection: alpha(tok().accent, 0.4),
                });
            container(row![icons::ui(icon, 16.0, color), column![title, edit(e, i, 14.0, body)].spacing(2).width(Fill)].spacing(10))
                .padding([10, 12])
                .style(boxed(alpha(color, 0.10), alpha(color, 0.35)))
                .into()
        }
        Kind::Code { lang, file } => {
            let label = file.clone().unwrap_or_else(|| if lang.is_empty() { "Code".into() } else { lang.clone() });
            let code = text_editor(&e.contents[i]).on_action(move |a| emsg(Msg::Edit(i, a))).font(MONO).size(ts(13.0)).padding([2, 4]).style(plain);
            container(column![text(label).font(MONO).size(ts(11.0)).color(tok().muted), code].spacing(6))
                .padding([10, 12])
                .style(boxed(tok().panel, tok().line))
                .into()
        }
        Kind::Divider => container(Space::new().height(1).width(Fill)).padding([10, 0]).style(|_| container::Style { background: Some(tok().line.into()), ..Default::default() }).height(21).into(),
        Kind::Markdown if b.text.trim().is_empty() => Space::new().height(0).into(),
        Kind::Markdown => {
            let label = if is_media(&b.text) { "Media (coming soon)" } else { "Markdown (kept as written)" };
            container(column![text(label).size(ts(11.0)).color(tok().muted), text(b.text.as_str()).font(MONO).size(ts(12.0)).color(SOFT)].spacing(6))
                .padding([10, 12])
                .width(Fill)
                .style(boxed(tok().panel, tok().line))
                .into()
        }
    }
}

pub fn view(e: &Editor) -> Element<'_, Message> {
    let mut col = column![].spacing(6).width(Fill).align_x(Alignment::Start);
    for (i, b) in e.page.blocks.iter().enumerate() {
        col = col.push(block_view(e, i, b));
    }
    col.into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editor_builds_one_content_per_block() {
        let e = Editor::load("P", "# Title\n\nSome **bold**\nline two\n\n| t |\n");
        assert_eq!(e.contents.len(), e.page.blocks.len());
        assert_eq!(e.contents.len(), 3);
        assert_eq!(e.contents[1].text(), "Some bold\nline two");
        assert!(e.focus.is_none() && e.dirty_at.is_none() && e.conflict.is_none());
    }
}
