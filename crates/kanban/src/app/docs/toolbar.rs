//! The editor toolbar (block style, B / I / code, Insert) and the `/` menu.
use super::editor::{Editor, Msg};
use crate::app::menus::{self, MenuId};
use crate::app::{App, Message};
use crate::theme::{self, MONO, SEMIBOLD, resolve, tok, ts};
use crate::widgets::controls::{Badge, Strip, strip};
use iced::widget::{button, column, row, text};
use iced::{Alignment, Color, Element, Font, font};
use kanban_core::markdown::{CalloutKind, Kind, Style};

fn emsg(m: Msg) -> Message {
    Message::Docs(super::Msg::Editor(m))
}

/// A block style as offered in menus.
#[derive(Debug, Clone, PartialEq)]
pub struct Choice(pub &'static str, pub Kind);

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

/// The block being typed in, if its style can change.
fn focused(e: &Editor) -> Option<usize> {
    e.focus.filter(|f| e.page.blocks.get(*f).is_some_and(|b| super::editor::editable(&b.kind)))
}

fn look(kind: &Kind) -> (&'static str, Color) {
    let t = tok();
    match kind {
        Kind::Heading => ("heading-1", t.accent),
        Kind::Subheading => ("heading-2", t.accent),
        Kind::Bullet => ("list", t.accent),
        Kind::Callout { kind, .. } => match kind {
            CalloutKind::Warning => ("triangle-alert", resolve("yellow")),
            CalloutKind::Tip => ("lightbulb", resolve("green")),
            CalloutKind::Note => ("info", resolve("blue")),
            CalloutKind::Danger => ("octagon-alert", resolve("red")),
        },
        Kind::Code { .. } => ("code", resolve("violet")),
        Kind::Divider => ("minus", t.accent),
        Kind::YouTube => ("circle-play", resolve("red")),
        _ => ("type", t.accent),
    }
}

/// The Style menu (or the Insert menu) as label, icon, color, chosen, message.
pub fn strips(e: &Editor, insert: bool) -> Vec<(&'static str, &'static str, Color, bool, Message)> {
    let focus = focused(e);
    let now = focus.filter(|_| !insert).and_then(|f| current(&e.page.blocks[f].kind));
    let mut v: Vec<_> = choices()
        .into_iter()
        .filter(|c| insert || !matches!(c.1, Kind::Divider | Kind::YouTube))
        .map(|c| {
            let (icon, color) = look(&c.1);
            let m = match focus {
                Some(f) if !insert => Msg::SetKind(f, c.1.clone()),
                _ => Msg::Insert(c.1.clone()),
            };
            (c.0, icon, color, now.as_ref() == Some(&c), emsg(m))
        })
        .collect();
    if insert {
        v.push(("Code file…", "file-code", resolve("violet"), false, Message::Docs(super::Msg::PickFile(false))));
        v.push(("Media file…", "image", resolve("pink"), false, Message::Docs(super::Msg::PickFile(true))));
    }
    v
}

pub fn view<'a>(app: &'a App, e: &'a Editor) -> Element<'a, Message> {
    let focus = focused(e);
    let now = focus.map(|f| &e.page.blocks[f].kind);
    let name = now.and_then(current).map_or("Style", |c| c.0);
    let (icon, color) = now.map_or(("type", tok().accent), look);
    let tool = |label: Element<'static, Message>, s: Style| {
        button(label).padding([6, 11]).style(theme::button_ghost).on_press_maybe(focus.map(|f| emsg(Msg::Style(f, s))))
    };
    let italic = Font { style: font::Style::Italic, ..Font::with_name("Segoe UI") };
    row![
        menus::dropdown(app, MenuId::DocStyle, name.into(), icon, color, ts(160.0)),
        tool(text("B").font(SEMIBOLD).size(ts(14.0)).into(), Style::Bold),
        tool(text("I").font(italic).size(ts(14.0)).into(), Style::Italic),
        tool(text("</>").font(MONO).size(ts(12.0)).into(), Style::Code),
        menus::dropdown(app, MenuId::DocInsert, "Insert".into(), "plus", tok().accent, ts(130.0)),
    ]
    .spacing(4)
    .align_y(Alignment::Center)
    .wrap()
    .into()
}

/// The menu a lone `/` opens: pick what the block becomes.
pub fn slash_menu<'a>(i: usize) -> Element<'a, Message> {
    let mut col = column![].spacing(6).width(ts(200.0));
    for (n, c) in choices().into_iter().enumerate() {
        let (icon, color) = look(&c.1);
        col = col.push(strip(Strip::new(c.0, Badge::new(icon, color), Some(emsg(Msg::SetKind(i, c.1)))), false, n));
    }
    col.into()
}
