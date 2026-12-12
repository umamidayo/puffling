//! The page editor: one iced text editor per text block, with inline styles drawn by `SpanHl`.
use super::spans::{self, SpanHl, format, line_spans};
use crate::app::Message;
use crate::icons;
use crate::theme::{MONO, SEMIBOLD, SOFT, alpha, resolve, tok, ts};
use iced::widget::{Space, column, container, row, text, text_editor, text_input};
use iced::{Alignment, Border, Color, Element, Fill, Font, Padding, Theme};
use kanban_core::markdown::{self, Block, CalloutKind, Kind, Page, Style};
use std::ops::Range;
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
    /// Ctrl+K: (block, selected bytes, url typed so far).
    pub link: Option<(usize, Range<usize>, String)>,
}

pub const LINK_ID: &str = "doc-link";

#[derive(Debug, Clone)]
pub enum Msg {
    Edit(usize, text_editor::Action),
    CalloutTitle(usize, String),
    /// Ctrl+B / Ctrl+I / Ctrl+E (and the toolbar) on the block's selection.
    Style(usize, Style),
    LinkAsk(usize),
    LinkInput(String),
    LinkCommit,
}

fn emsg(m: Msg) -> Message {
    Message::Docs(super::Msg::Editor(m))
}

impl Editor {
    pub fn load(title: &str, text: &str) -> Editor {
        let page = markdown::parse(text);
        let contents = page.blocks.iter().map(|b| text_editor::Content::with_text(&b.text)).collect();
        Editor { title: title.into(), page, contents, focus: None, dirty_at: None, conflict: None, link: None }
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
                let is_edit = action.is_edit();
                content.perform(action);
                if !is_edit {
                    return;
                }
                let b = &mut self.page.blocks[i];
                let new = content.text().replace("\r\n", "\n");
                spans::adjust(&mut b.spans, &b.text, &new);
                b.text = new;
                if !matches!(b.kind, Kind::Code { .. })
                    && let Some(end) = spans::convert_markers(&mut b.text, &mut b.spans)
                {
                    *content = text_editor::Content::with_text(&b.text);
                    content.move_to(text_editor::Cursor { position: spans::position_of(&b.text, end), selection: None });
                }
                self.touch(i);
            }
            Msg::Style(i, style) => {
                let (Some(b), Some(c)) = (self.page.blocks.get_mut(i), self.contents.get(i)) else { return };
                if let Some(range) = spans::byte_range(&b.text, c.cursor()) {
                    spans::toggle(&mut b.spans, range, style);
                    self.touch(i);
                }
            }
            Msg::LinkAsk(i) => {
                let (Some(b), Some(c)) = (self.page.blocks.get(i), self.contents.get(i)) else { return };
                if let Some(range) = spans::byte_range(&b.text, c.cursor()) {
                    let url = b.spans.iter().find_map(|s| match &s.style {
                        Style::Link(u) if s.range.start < range.end && s.range.end > range.start => Some(u.clone()),
                        _ => None,
                    });
                    self.link = Some((i, range, url.unwrap_or_default()));
                }
            }
            Msg::LinkInput(v) => {
                if let Some(l) = &mut self.link {
                    l.2 = v;
                }
            }
            Msg::LinkCommit => {
                let Some((i, range, url)) = self.link.take() else { return };
                if let Some(b) = self.page.blocks.get_mut(i).filter(|b| range.end <= b.text.len()) {
                    spans::set_link(&mut b.spans, range, &url);
                    self.touch(i);
                }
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
        .key_binding(move |k| shortcut(i, k))
        .into()
}

/// Ctrl+B / I / E toggle a style and Ctrl+K asks for a link; other keys do what they normally do.
fn shortcut(i: usize, k: text_editor::KeyPress) -> Option<text_editor::Binding<Message>> {
    let style = match k.key.as_ref() {
        iced::keyboard::Key::Character(c) if k.modifiers.command() => match c.to_ascii_lowercase().as_str() {
            "b" => Some(Msg::Style(i, Style::Bold)),
            "i" => Some(Msg::Style(i, Style::Italic)),
            "e" => Some(Msg::Style(i, Style::Code)),
            "k" => Some(Msg::LinkAsk(i)),
            _ => None,
        },
        _ => None,
    };
    match style {
        Some(m) => Some(text_editor::Binding::Custom(emsg(m))),
        None => text_editor::Binding::from_key_press(k),
    }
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
        if let Some((_, _, url)) = e.link.as_ref().filter(|l| l.0 == i) {
            let input = text_input("Paste a link and press Enter (empty removes it)", url)
                .id(LINK_ID)
                .on_input(|v| emsg(Msg::LinkInput(v)))
                .on_submit(emsg(Msg::LinkCommit))
                .size(ts(13.0))
                .padding([5, 8])
                .style(crate::theme::text_input_style);
            col = col.push(container(input).max_width(480));
        }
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

    #[test]
    fn typing_follows_spans_and_keys_toggle_styles() {
        use iced::widget::text_editor::{Action, Edit, Motion};
        use kanban_core::markdown::{Span, Style};
        let mut e = Editor::load("P", "say **hi**\n");
        e.update(Msg::Edit(0, Action::Move(Motion::DocumentEnd)));
        assert!(e.dirty_at.is_none(), "moving the caret isn't an edit");
        e.update(Msg::Edit(0, Action::Edit(Edit::Insert('!'))));
        let b = &e.page.blocks[0];
        assert_eq!(b.text, "say hi!");
        assert_eq!(b.spans, vec![Span { range: 4..7, style: Style::Bold }]);
        assert!(b.source.is_none() && e.dirty_at.is_some());
        e.update(Msg::Edit(0, Action::SelectAll));
        e.update(Msg::Style(0, Style::Italic));
        assert!(e.page.blocks[0].spans.contains(&Span { range: 0..7, style: Style::Italic }));
        // Typed markers turn into a style and the text loses them.
        for c in " *ok*".chars() {
            e.update(Msg::Edit(0, Action::Move(Motion::DocumentEnd)));
            e.update(Msg::Edit(0, Action::Edit(Edit::Insert(c))));
        }
        assert_eq!(e.page.blocks[0].text, "say hi! ok");
        assert_eq!(e.contents[0].text(), "say hi! ok");
        // Ctrl+K: link the selection.
        e.update(Msg::Edit(0, Action::SelectAll));
        e.update(Msg::LinkAsk(0));
        e.update(Msg::LinkInput("https://x.y".into()));
        e.update(Msg::LinkCommit);
        assert!(e.page.blocks[0].spans.iter().any(|s| s.style == Style::Link("https://x.y".into()) && s.range == (0..10)));
        assert!(e.link.is_none());
    }
}
