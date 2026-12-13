//! The editor toolbar (block style, B / I / code, + Insert) and the `/` menu.
use super::editor::{Editor, Msg};
use crate::app::Message;
use crate::theme::{self, MONO, SEMIBOLD, alpha, tok, ts};
use iced::widget::{button, column, container, pick_list, row, text};
use iced::{Alignment, Border, Element, Font, font};
use kanban_core::markdown::{CalloutKind, Kind, Style};
use std::fmt;

fn emsg(m: Msg) -> Message {
    Message::Docs(super::Msg::Editor(m))
}

/// A block style as offered in menus.
#[derive(Debug, Clone, PartialEq)]
pub struct Choice(pub &'static str, pub Kind);

impl fmt::Display for Choice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)
    }
}

pub fn choices() -> Vec<Choice> {
    let callout = |kind| Kind::Callout { kind, title: String::new() };
    vec![
        Choice("Text", Kind::Text),
        Choice("Heading", Kind::Heading),
        Choice("Subheading", Kind::Subheading),
        Choice("Bullet list", Kind::Bullet),
        Choice("Warning", callout(CalloutKind::Warning)),
        Choice("Tip", callout(CalloutKind::Tip)),
        Choice("Note", callout(CalloutKind::Note)),
        Choice("Danger", callout(CalloutKind::Danger)),
        Choice("Code", Kind::Code { lang: String::new(), file: None }),
        Choice("Divider", Kind::Divider),
        Choice("YouTube link", Kind::YouTube),
    ]
}

/// The menu entry for a block's current kind (callout titles and code languages don't matter).
fn current(kind: &Kind) -> Option<Choice> {
    choices().into_iter().find(|c| match (&c.1, kind) {
        (Kind::Callout { kind: a, .. }, Kind::Callout { kind: b, .. }) => a == b,
        (Kind::Code { .. }, Kind::Code { .. }) => true,
        (a, b) => a == b,
    })
}

pub fn view(e: &Editor) -> Element<'_, Message> {
    let focus = e.focus.filter(|f| e.page.blocks.get(*f).is_some_and(|b| super::editor::editable(&b.kind)));
    let styles: Vec<Choice> = choices().into_iter().filter(|c| !matches!(c.1, Kind::Divider | Kind::YouTube)).collect();
    let selected = focus.and_then(|f| current(&e.page.blocks[f].kind));
    let style = pick_list(styles, selected, move |c: Choice| match focus {
        Some(f) => emsg(Msg::SetKind(f, c.1)),
        None => emsg(Msg::Insert(c.1)),
    })
    .placeholder("Style")
    .text_size(ts(13.0))
    .padding([4, 8])
    .width(140);
    let tool = |label: Element<'static, Message>, s: Style| {
        button(label).padding([4, 10]).style(theme::button_ghost).on_press_maybe(focus.map(|f| emsg(Msg::Style(f, s))))
    };
    let italic = Font { style: font::Style::Italic, ..Font::with_name("Segoe UI") };
    const CODE_FILE: &str = "Code file…";
    const MEDIA_FILE: &str = "Media file…";
    let mut inserts = choices();
    inserts.push(Choice(CODE_FILE, Kind::Code { lang: String::new(), file: None }));
    inserts.push(Choice(MEDIA_FILE, Kind::Embed));
    let insert = pick_list(inserts, None::<Choice>, |c: Choice| match c.0 {
        CODE_FILE => Message::Docs(super::Msg::PickFile(false)),
        MEDIA_FILE => Message::Docs(super::Msg::PickFile(true)),
        _ => emsg(Msg::Insert(c.1)),
    })
    .placeholder("+ Insert")
    .text_size(ts(13.0))
    .padding([4, 8])
    .width(120);
    container(
        row![
            style,
            tool(text("B").font(SEMIBOLD).size(ts(14.0)).into(), Style::Bold),
            tool(text("I").font(italic).size(ts(14.0)).into(), Style::Italic),
            tool(text("</>").font(MONO).size(ts(12.0)).into(), Style::Code),
            insert,
        ]
        .spacing(4)
        .align_y(Alignment::Center),
    )
    .padding([4, 6])
    .style(|_| container::Style { background: Some(tok().panel.into()), border: Border { color: tok().line, width: 1.0, radius: 8.0.into() }, ..Default::default() })
    .into()
}

/// The menu a lone `/` opens: pick what the block becomes.
pub fn slash_menu<'a>(i: usize) -> Element<'a, Message> {
    let mut col = column![].spacing(1);
    for c in choices() {
        col = col.push(button(text(c.0).size(ts(13.0))).width(200).padding([4, 10]).style(theme::button_ghost).on_press(emsg(Msg::SetKind(i, c.1))));
    }
    container(col)
        .padding(4)
        .style(|_| container::Style { background: Some(tok().panel.into()), border: Border { color: alpha(tok().accent, 0.5), width: 1.0, radius: 8.0.into() }, ..Default::default() })
        .into()
}
