//! What changes a page's look: the bar over selected text, the round choices of `/`, and a box's badge.
use super::editor::{Editor, Msg};
use super::spans::byte_range;
use crate::app::menus::{self, MenuId};
use crate::app::{App, Message};
use crate::theme::{self, SEMIBOLD, alpha, mix, resolve, tok, ts};
use crate::widgets::above::above;
use crate::widgets::controls::{Badge, Hint, Strip, hint};
use crate::widgets::live::{glyph, live};
use crate::widgets::popup::At;
use iced::widget::{Space, container, row, text, tooltip::Position};
use iced::{Alignment, Color, Element, Font, Point, Rectangle, Size, font};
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
        Choice("YouTube", Kind::YouTube),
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

pub fn look(kind: &Kind) -> (&'static str, Color) {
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

/// What a menu of round choices is for; the number is the block.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Menu {
    /// `/` on an empty line: everything a line can become.
    Slash(usize),
    /// The bar's "More kinds".
    Kind(usize),
    /// The badge of a Tip, Warning, Note or Danger box.
    Box(usize),
}

/// The menu's choices; none once its block is something else.
pub fn strips(e: &Editor, menu: Menu) -> Vec<Strip<Message>> {
    let (Menu::Slash(i) | Menu::Kind(i) | Menu::Box(i)) = menu;
    let Some(b) = e.page.blocks.get(i) else { return Vec::new() };
    let boxed = matches!(b.kind, Kind::Callout { .. });
    if matches!(menu, Menu::Slash(_)) && e.slash != Some(i) || matches!(menu, Menu::Box(_)) && !boxed || !super::editor::editable(&b.kind) {
        return Vec::new();
    }
    let now = current(&b.kind);
    let mut v: Vec<_> = choices()
        .into_iter()
        .filter(|c| match menu {
            Menu::Slash(_) => true,
            Menu::Kind(_) => !matches!(c.1, Kind::Divider | Kind::YouTube),
            Menu::Box(_) => matches!(c.1, Kind::Callout { .. }),
        })
        .map(|c| {
            let (icon, color) = look(&c.1);
            let on = !matches!(menu, Menu::Slash(_)) && now.as_ref() == Some(&c);
            Strip::new(c.0, Badge::new(icon, color), menus::pick(emsg(Msg::SetKind(i, c.1)))).on(on)
        })
        .collect();
    if matches!(menu, Menu::Slash(_)) {
        let write = |md| menus::pick(emsg(Msg::Write(i, md)));
        v.push(Strip::new("Table", Badge::new("table", resolve("green")), write("| Name | Notes |\n|---|---|\n|  |  |")));
        v.push(Strip::new("To-do", Badge::new("list-checks", resolve("green")), write("- [ ] ")));
        v.push(Strip::new("Card or page", Badge::new("link", resolve("blue")), menus::pick(Message::Docs(super::Msg::AskMention(i)))));
        for (name, icon, folder) in [("Link a file", "file-symlink", false), ("Link a folder", "folder-symlink", true)] {
            v.push(Strip::new(name, Badge::new(icon, resolve("blue")), menus::pick(Message::Docs(super::Msg::PickLink(folder)))));
        }
        for (name, icon, color, media) in [("Code file", "file-code", "violet", false), ("Media file", "image", "pink", true)] {
            v.push(Strip::new(name, Badge::new(icon, resolve(color)), menus::pick(Message::Docs(super::Msg::PickFile(media)))));
        }
    }
    v
}

/// One round button of the bar.
fn tool<'a>(face: Result<&'static str, text::Text<'a>>, name: impl Into<Hint<'a>>, on: bool, m: Message) -> Element<'a, Message> {
    let d = ts(32.0);
    let icon = face.as_ref().ok().and_then(|i| glyph(i));
    let words = face.err().map_or_else(|| Space::new().into(), Element::from);
    let b = live(container(words).center(d), move |p, l| {
        let t = tok();
        let at = p.bounds.center();
        p.circle(at, d * (1.0 + 0.08 * l.hover), if on { mix(t.accent, Color::WHITE, 0.12 * l.hover) } else { alpha(t.text, 0.16 * l.hover) });
        p.icon(&icon, at, d * 0.5, if on { theme::on(t.accent) } else { t.text }, 0.0);
    })
    .ink(|_| tok().text)
    .on_press(m);
    hint(b, name, Position::Bottom)
}

/// The bar above selected text: bold, italic and code, and what kind of line it is.
fn bar<'a>(e: &Editor, i: usize) -> Option<Element<'a, Message>> {
    let b = e.page.blocks.get(i).filter(|b| e.focus == Some(i) && super::editor::editable(&b.kind))?;
    byte_range(&b.text, e.contents[i].cursor())?;
    let italic = Font { style: font::Style::Italic, ..Font::with_name("Segoe UI") };
    let mut r = row![].spacing(2).align_y(Alignment::Center);
    // Code has no bold or italic, but it can be turned into something else.
    if !matches!(b.kind, Kind::Code { .. }) {
        let word = |s, f: Font| Err(text(s).font(f).size(ts(15.0)));
        for (face, name, style) in [(word("B", SEMIBOLD), ("Bold", "Ctrl+B"), Style::Bold), (word("I", italic), ("Italic", "Ctrl+I"), Style::Italic), (Ok("code"), ("Code", "Ctrl+E"), Style::Code)] {
            r = r.push(tool(face, name, false, emsg(Msg::Style(i, style))));
        }
        let gap = live(Space::new().width(9).height(ts(20.0)), |p, _| p.fill(Rectangle::new(Point::new(p.bounds.center_x() - 1.0, p.bounds.y), Size::new(2.0, p.bounds.height)), 1.0, alpha(tok().text, 0.16)));
        r = r.push(gap);
    }
    let now = current(&b.kind);
    for want in ["Text", "Heading", "Bullet list", "Tip"] {
        let Some(c) = choices().into_iter().find(|c| c.0 == want) else { continue };
        r = r.push(tool(Ok(look(&c.1).0), want, now.as_ref() == Some(&c), emsg(Msg::SetKind(i, c.1))));
    }
    r = r.push(tool(Ok("ellipsis"), "More kinds", false, Message::Menu(menus::Msg::Toggle(MenuId::Doc(Menu::Kind(i))))));
    let back = live(container(r).padding(ts(5.0)).id(BAR), |p, l| {
        let t = tok();
        p.raised(p.bounds, ts(21.0), alpha(mix(t.strip, t.text, 0.08), l.enter), 0.6 * l.enter);
    })
    .enter(0, 110);
    Some(back.into())
}

/// The widget id of the bar, for tests.
pub const BAR: &str = "doc-bar";

/// Block `i` with what pops up at it: the bar over its selected text, or a menu of kinds under it.
pub fn with_tools<'a>(app: &'a App, e: &'a Editor, i: usize, block: Element<'a, Message>) -> Element<'a, Message> {
    let more = MenuId::Doc(Menu::Kind(i));
    let mention = MenuId::Mention(i);
    let id = if app.menu_open(&more) { more } else if app.menu_open(&mention) { mention } else { MenuId::Doc(Menu::Slash(i)) };
    let bar = if app.menu.is_none() && !app.list_over_page() { bar(e, i) } else { None };
    app.with_menu(id, At::Below, above(block, bar))
}

/// The round badge on a box's top left corner, which changes its kind.
pub fn box_badge<'a>(app: &'a App, i: usize, kind: &Kind) -> Element<'a, Message> {
    let (icon, color) = look(kind);
    let (g, d, id) = (glyph(icon), ts(BADGE), MenuId::Doc(Menu::Box(i)));
    let b = live(Space::new().width(d).height(d), move |p, l| {
        let at = p.bounds.center();
        let across = d * (1.0 + 0.1 * l.hover.max(l.on));
        // A rim in the page's color sets it off from the box.
        p.circle(at, across + 10.0, tok().panel);
        p.circle(at, across, color);
        p.icon(&g, at, across * 0.52, theme::on(color), 0.0);
    })
    .on(app.menu_open(&id))
    .on_press(Message::Menu(menus::Msg::Toggle(id.clone())));
    app.with_menu(id, At::Below, hint(b, "Change the kind of box", Position::Bottom))
}

pub const BADGE: f32 = 36.0;
