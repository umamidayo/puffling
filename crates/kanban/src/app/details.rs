//! A card's details (type, priority, due date, tags, color, links) and their choices, shown as
//! colored circles. The card window and the blank new card both use them.
use super::card_editor::new_entry;
use super::menus::{self, MenuId};
use super::{App, Editing, Message, Modal, PickTarget, board_view};
use crate::theme::{self, MEDIUM, SOFT, alpha, mix, resolve, tok, ts};
use crate::widgets::controls::{Badge, Strip, hint, round_in, well};
use crate::widgets::cut::cut;
use crate::widgets::live::{glyph, live};
use crate::widgets::popup::At;
use crate::widgets::roll::roll;
use crate::widgets::scroll::scroll;
use iced::widget::{Space, column, container, row, scrollable, text, text_input};
use iced::{Alignment, Border, Color, Element, Length, Point, Shadow, Task, Vector};
use jiff::ToSpan;
use jiff::civil::{Date, Weekday};
use kanban_core::model::{Author, Board, Card, Entry, EntryKind, PALETTE, is_web};
use kanban_core::ops::{CardPatch, Op};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Detail {
    Type,
    Priority,
    Tags,
    Due,
    Color,
    Links,
    /// Who it's for, on a shared board.
    People,
}

/// The details a card can have.
pub fn all(shared: bool) -> &'static [Detail] {
    const ALL: [Detail; 7] = [Detail::People, Detail::Type, Detail::Priority, Detail::Tags, Detail::Due, Detail::Links, Detail::Color];
    if shared { &ALL } else { &ALL[1..] }
}

impl Detail {

    pub fn name(self) -> &'static str {
        match self {
            Detail::Type => "Type",
            Detail::Priority => "Priority",
            Detail::Tags => "Tags",
            Detail::Due => "Due",
            Detail::Color => "Color",
            Detail::Links => "Links",
            Detail::People => "Who",
        }
    }
    fn icon(self) -> &'static str {
        match self {
            Detail::Type => "shapes",
            Detail::Priority => "flag",
            Detail::Tags => "tag",
            Detail::Due => "calendar",
            Detail::Color => "droplet",
            Detail::Links => "link",
            Detail::People => "users",
        }
    }
    /// The board's list this is picked from.
    pub fn kind(self) -> Option<EntryKind> {
        match self {
            Detail::Type => Some(EntryKind::Type),
            Detail::Priority => Some(EntryKind::Priority),
            Detail::Tags => Some(EntryKind::Tag),
            _ => None,
        }
    }
}

#[derive(Debug, Clone)]
pub enum Pick {
    Type(Option<String>),
    Priority(Option<String>),
    /// Adds the tag, or takes it off.
    Tag(String),
    Due(Option<Date>),
    Color(Option<String>),
    /// Adds the link, or takes it off: a page's title or a web address.
    Link(String),
    /// Gives the card to them, or takes them off.
    Person(String),
    /// Opens the link: a page (which leaves the card), or a web address in the browser.
    Open(String),
    /// Asks for a file, or a folder (`true`), to link to.
    Browse(bool),
    /// What was chosen, for the card with this id.
    Browsed(String, Option<std::path::PathBuf>),
    /// Any color: opens the color panel.
    AnyColor,
    /// "New…": asks for a name.
    New,
}

/// Quick due dates from `today` on.
fn quick_dates(today: Date) -> Vec<(&'static str, Date)> {
    let after = |d: i32| today.saturating_add(d.days());
    let next = |w: Weekday| (1..=7).map(after).find(|d| d.weekday() == w).unwrap_or(today);
    let mut v = vec![("Today", today), ("Tomorrow", after(1))];
    let friday = next(Weekday::Friday);
    if friday > after(1) && friday < after(7) {
        v.push(("Friday", friday));
    }
    let monday = next(Weekday::Monday);
    v.push(("Next week", if monday == after(1) { after(8) } else { monday }));
    v
}

fn ids(list: &[Entry], chosen: impl Fn(&str) -> bool) -> Vec<&Entry> {
    list.iter().filter(|e| chosen(&e.id)).collect()
}

pub fn is_set(card: &Card, d: Detail) -> bool {
    match d {
        Detail::Type => card.card_type.is_some(),
        Detail::Priority => card.priority.is_some(),
        Detail::Tags => !card.tags.is_empty(),
        Detail::Due => card.due.is_some(),
        Detail::Color => card.color.is_some(),
        Detail::Links => !card.links.is_empty(),
        Detail::People => !card.people.is_empty(),
    }
}

/// The detail's badge and words; `None` when it isn't set.
fn shown(b: &Board, card: &Card, d: Detail, dir: &std::path::Path) -> Option<(Badge, String)> {
    let entries = |list, chosen: &dyn Fn(&str) -> bool| {
        let on = ids(list, chosen);
        let mut badge = Badge::entry(on.first()?, dir);
        if badge.icon.is_none() {
            badge.icon = glyph(d.icon());
        }
        Some((badge, on.iter().map(|e| e.name.as_str()).collect::<Vec<_>>().join(", ")))
    };
    let s = &b.settings;
    match d {
        Detail::Type => entries(&s.types, &|id| card.card_type.as_deref() == Some(id)),
        Detail::Priority => entries(&s.priorities, &|id| card.priority.as_deref() == Some(id)),
        Detail::Tags => entries(&s.tags, &|id| card.tags.iter().any(|t| t == id)),
        Detail::Due => card.due.map(|due| {
            let today = jiff::ZonedDateTime::now().date();
            let words = quick_dates(today).into_iter().find(|(_, q)| *q == due && *q <= today.saturating_add(1.day())).map_or_else(|| due.strftime(if due.year() == today.year() { "%b %-d" } else { "%b %-d, %Y" }).to_string(), |(n, _)| n.into());
            (Badge::new(d.icon(), board_view::due_color(due, today)), words)
        }),
        Detail::Color => card.color.as_ref().map(|c| (Badge::new(d.icon(), resolve(c)), named_color(c))),
        Detail::Links => (!card.links.is_empty()).then(|| (Badge::new(d.icon(), resolve("blue")), card.links.iter().map(|l| link_name(l)).collect::<Vec<_>>().join(", "))),
        // Their names are the team's, not the board's.
        Detail::People => None,
    }
}

/// A link as it's shown: the page's title, or the address without what every address has.
pub fn link_name(link: &str) -> String {
    if crate::linked::is_file(link) {
        return crate::linked::name(link);
    }
    if let Some(name) = crate::linked::branch(link).or(crate::linked::commit(link)) {
        return name.into();
    }
    if !is_web(link) {
        return link.into();
    }
    let s = link.split_once("://").map_or(link, |(_, s)| s);
    s.strip_prefix("www.").unwrap_or(s).trim_end_matches('/').into()
}

pub fn link_icon(link: &str) -> &'static str {
    if is_web(link) { "globe" } else if crate::linked::branch(link).is_some() { "git-branch" } else if crate::linked::commit(link).is_some() { "git-commit-horizontal" } else if crate::linked::is_file(link) { "file-symlink" } else { "file-text" }
}

/// The web address that was typed, also without its `https://`.
fn typed_address(s: &str) -> Option<String> {
    let s = s.trim();
    if is_web(s) {
        return Some(s.into());
    }
    let host = s.split(['/', '?', '#', ':']).next()?;
    let (name, end) = host.rsplit_once('.')?;
    let ok = !name.is_empty() && end.len() > 1 && end.chars().all(|c| c.is_ascii_alphabetic()) && name.chars().all(|c| c.is_alphanumeric() || "-.".contains(c));
    let full = format!("https://{s}");
    (ok && is_web(&full)).then_some(full)
}

fn named_color(c: &str) -> String {
    if c.starts_with('#') {
        return c.to_uppercase();
    }
    c.chars().take(1).flat_map(char::to_uppercase).chain(c.chars().skip(1)).collect()
}

impl App {
    /// The card whose details are being picked: the open one, or the blank.
    fn picked_card(&self) -> Option<&Card> {
        match &self.modal {
            Modal::CardEditor(s) => self.card(&s.card.id).or(Some(&s.card)),
            Modal::None if matches!(self.editing, Editing::NewCard { .. }) => Some(&self.blank),
            _ => None,
        }
    }

    /// As `shown`, also for the people.
    pub(super) fn set_to(&self, b: &Board, card: &Card, d: Detail) -> Option<(Badge, String)> {
        if d != Detail::People {
            return shown(b, card, d, self.store.data_dir());
        }
        let all: Vec<_> = card.people.iter().map(|p| self.who(Author::User, Some(p))).collect();
        Some((Badge::letter(all.first()?.letter.clone(), all[0].color), all.iter().map(|w| w.words()).collect::<Vec<_>>().join(", ")))
    }

    /// Whether a click can open the link: a page may be gone.
    fn link_opens(&self, link: &str) -> bool {
        is_web(link) || crate::linked::is_file(link) || crate::linked::branch(link).or(crate::linked::commit(link)).is_some() || self.page_named(link).is_some()
    }

    /// The choices for one detail; pages are strips, the rest circles.
    pub(super) fn detail_strips(&self, d: Detail) -> Vec<Strip<Message>> {
        let (Some(b), Some(card)) = (self.ctx.as_ref().map(|c| &c.board), self.picked_card()) else { return Vec::new() };
        let dir = self.store.data_dir();
        let pick = |p: Pick| menus::pick(Message::Detail(p));
        let none = |label: &str, p: Pick| Strip::new(label, Badge::new("ban", tok().muted), pick(p)).on(!is_set(card, d));
        let mut v: Vec<Strip<Message>> = Vec::new();
        if let Some(kind) = d.kind() {
            v.extend(b.settings.list(kind).iter().map(|e| {
                let id = || Some(e.id.clone());
                let (on, p) = match d {
                    Detail::Type => (card.card_type == id(), Pick::Type(id())),
                    Detail::Priority => (card.priority == id(), Pick::Priority(id())),
                    _ => (card.tags.contains(&e.id), Pick::Tag(e.id.clone())),
                };
                Strip::new(e.name.clone(), Badge::entry(e, dir), pick(p)).on(on)
            }));
        }
        match d {
            Detail::Type => v.push(none("None", Pick::Type(None))),
            Detail::Priority => v.push(none("None", Pick::Priority(None))),
            Detail::Tags => {}
            Detail::People => v.extend(self.teammates().into_iter().map(|(id, w)| {
                let on = card.people.contains(&id);
                Strip::new(w.words(), Badge::letter(w.letter, w.color), pick(Pick::Person(id))).on(on)
            })),
            Detail::Due => {
                let today = jiff::ZonedDateTime::now().date();
                v.extend(quick_dates(today).into_iter().map(|(n, day)| Strip::new(n, Badge::new("calendar", board_view::due_color(day, today)), pick(Pick::Due(Some(day)))).on(card.due == Some(day))));
                v.push(none("None", Pick::Due(None)));
            }
            Detail::Color => {
                v.extend(PALETTE.iter().map(|c| {
                    let badge = Badge { icon: None, color: resolve(c), letter: None };
                    Strip::new(named_color(c), badge, pick(Pick::Color(Some(c.to_string())))).on(card.color.as_deref() == Some(c))
                }));
                let own = card.color.as_deref().filter(|c| c.starts_with('#'));
                v.push(none("None", Pick::Color(None)));
                v.push(Strip::new("More…", Badge::new("pipette", own.map_or(tok().accent, resolve)), pick(Pick::AnyColor)).on(own.is_some()));
            }
            Detail::Links => {
                let has = |l: &str| card.links.iter().any(|c| c.eq_ignore_ascii_case(l));
                // The typed address is part of the words, so the search keeps it.
                let typed = self.menu.as_ref().filter(|o| o.id == MenuId::Detail(d)).and_then(|o| {
                    let words = o.query.trim();
                    let path = crate::linked::typed(words).map(|p| crate::linked::link_to(&p, self.project().as_deref()));
                    let commit = crate::git::is_hash(words).then(|| format!("commit:{}", words.to_lowercase()));
                    Some((words, path.or(commit).or_else(|| typed_address(words))?))
                });
                if let Some((words, address)) = typed.filter(|(_, a)| !has(a)) {
                    v.push(Strip::new(format!("Link {words}"), Badge::new("plus", tok().accent), pick(Pick::Link(address))));
                }
                // Addresses, and pages that are gone, are only in the card's own list.
                let own = card.links.iter().filter(|l| self.page_named(l).is_none());
                v.extend(own.map(|l| Strip::new(link_name(l), Badge::new(link_icon(l), resolve("blue")), pick(Pick::Link(l.clone()))).on(true)));
                for (name, icon, folder) in [("A file…", "file-symlink", false), ("A folder…", "folder-symlink", true)] {
                    v.push(Strip::new(name, Badge::new(icon, resolve("yellow")), pick(Pick::Browse(folder))));
                }
                v.extend(self.docs.pages.iter().map(|p| Strip::new(p.clone(), Badge::new("file-text", tok().accent), pick(Pick::Link(p.clone()))).on(has(p))));
                // Those the card has are above, with its other links.
                let branches = self.branches().map_or(&[][..], |r| &r.branches);
                v.extend(branches.iter().map(|b| (b, format!("branch:{}", b.name))).filter(|(_, l)| !has(l)).map(|(b, l)| Strip::new(b.name.clone(), Badge::new("git-branch", resolve("green")), pick(Pick::Link(l)))));
            }
        }
        if d.kind().is_some() {
            v.push(Strip::new("New…", Badge::new("plus", tok().accent), Some(menus::stay(Message::Detail(Pick::New)))));
        }
        v
    }

    pub(super) fn detail_msg(&mut self, p: Pick) -> Task<Message> {
        match p {
            Pick::New => {
                if let Some(o) = &mut self.menu {
                    o.naming = true;
                }
                return iced::widget::operation::focus(menus::SEARCH);
            }
            Pick::AnyColor => {
                if let Modal::CardEditor(s) = &self.modal {
                    self.open_picker(PickTarget::Card(s.card.id.clone()));
                }
            }
            Pick::Browse(folder) => {
                let Some(id) = self.picked_card().map(|c| c.id.clone()) else { return Task::none() };
                return super::docs::pick_path(folder, self.project(), move |p| Message::Detail(Pick::Browsed(id.clone(), p)));
            }
            Pick::Browsed(id, path) => {
                let link = path.map(|p| crate::linked::link_to(&p, self.project().as_deref()));
                // Another card may be open by now, and a link it already has must not go.
                if let Some(link) = link.filter(|l| self.picked_card().is_some_and(|c| c.id == id && !c.links.contains(l))) {
                    return self.detail_msg(Pick::Link(link));
                }
            }
            Pick::Open(link) if crate::linked::is_file(&link) => self.open_linked(&link),
            Pick::Open(link) if crate::linked::branch(&link).or(crate::linked::commit(&link)).is_some() => return self.update(Message::Branches(super::branches::look(&link))),
            Pick::Open(link) if is_web(&link) => return self.update(Message::Docs(super::docs::Msg::OpenLink(link))),
            Pick::Open(title) => {
                let closed = self.update(Message::CloseModal);
                // Typing that couldn't be saved keeps the card open.
                if matches!(self.modal, Modal::CardEditor(_)) {
                    return closed;
                }
                return Task::batch([closed, self.update(Message::Docs(super::docs::Msg::Open(title)))]);
            }
            p => {
                let links = matches!(p, Pick::Link(_));
                if let Modal::CardEditor(s) = &self.modal {
                    let id = s.card.id.clone();
                    // A tag goes on or off the newest saved list, so Claude's tags aren't lost.
                    if let Some(card) = self.newest_card(&id) {
                        let mut to = card.clone();
                        put(&mut to, p);
                        if let Some(op) = diff(&card, &to) {
                            self.run_op(op);
                        }
                    }
                } else {
                    put(&mut self.blank, p);
                    if !links {
                        return iced::widget::operation::focus(board_view::EDIT_ID);
                    }
                }
                // The search starts over for the next link.
                if let Some(o) = self.menu.as_mut().filter(|_| links) {
                    (o.query, o.at) = (String::new(), None);
                    return iced::widget::operation::focus(menus::SEARCH);
                }
            }
        }
        Task::none()
    }

    /// Enter in the pop-up's text box: a date, or the name of a new type, priority or tag.
    pub(super) fn detail_typed(&mut self, d: Detail) -> Task<Message> {
        let Some(o) = &mut self.menu else { return Task::none() };
        let typed = o.query.trim().to_string();
        let Some(kind) = d.kind() else {
            let Ok(date) = typed.parse::<Date>() else {
                o.bad = true;
                return Task::none();
            };
            self.menu = None;
            return self.detail_msg(Pick::Due(Some(date)));
        };
        if typed.is_empty() {
            o.naming = false;
            return Task::none();
        }
        let Some(list) = self.ctx.as_ref().map(|c| c.board.settings.list(kind).to_vec()) else { return Task::none() };
        // An existing name is picked instead of added twice.
        let found = list.iter().find(|e| e.name.eq_ignore_ascii_case(&typed)).map(|e| e.id.clone());
        let id = match found {
            Some(id) => id,
            None => {
                let entry = new_entry(&list, &typed);
                let id = entry.id.clone();
                if self.run_op(Op::AddEntry { kind, entry, index: list.len(), restore_on: Vec::new() }).is_none() {
                    return Task::none();
                }
                id
            }
        };
        if d == Detail::Tags {
            if let Some(o) = &mut self.menu {
                (o.naming, o.query) = (false, String::new());
            }
            if self.picked_card().is_some_and(|c| c.tags.contains(&id)) {
                return Task::none();
            }
            return self.detail_msg(Pick::Tag(id));
        }
        self.menu = None;
        self.detail_msg(if d == Detail::Type { Pick::Type(Some(id)) } else { Pick::Priority(Some(id)) })
    }

    /// The open pop-up: circles with names, and a text box where one is needed.
    pub(super) fn circles<'a>(&'a self, d: Detail, o: &'a menus::Open) -> Element<'a, Message> {
        let strips = self.detail_strips(d);
        let field = match d {
            Detail::Due => Some("Any date, like 2027-01-31"),
            _ if o.naming => Some("Name, then Enter"),
            _ => None,
        };
        let find = field.map(|hint| {
            let input = text_input(hint, &o.query).id(menus::SEARCH).on_input(|q| Message::Menu(menus::Msg::Query(q))).size(ts(13.0)).padding([8, 12]).style(theme::text_input_style);
            container(well(input, o.bad)).width(ts(220.0))
        });
        ring(strips, o.at, find.map(Into::into))
    }

    /// One detail of `card` as a piece to click: badge, small name and value; a faint outline when not set.
    pub(super) fn detail<'a>(&'a self, b: &'a Board, card: &Card, d: Detail, keyed: bool) -> Element<'a, Message> {
        let id = MenuId::Detail(d);
        let open = self.menu_open(&id);
        let toggle = Message::Menu(menus::Msg::Toggle(id.clone()));
        if d != Detail::Links || card.links.is_empty() {
            return self.with_menu(id, At::Below, piece(d.name(), self.set_to(b, card, d), open, keyed, true).on_press(toggle));
        }
        // A click opens a link, so changing them has a button of its own.
        let all = card.links.iter().map(|l| {
            let web = is_web(l);
            let now = (Badge::new(link_icon(l), resolve("blue")), link_name(l));
            let opens = self.link_opens(l);
            let file = crate::linked::is_file(l);
            if let Some(b) = crate::linked::branch(l) {
                let (words, color) = self.branch_stands(b).unwrap_or_else(|| (String::new(), resolve("blue")));
                let p = piece("Branch", Some((Badge::new("git-branch", color), link_name(l))), open, keyed, false).on_press(Message::Detail(Pick::Open(l.clone())));
                return hint(p, if words.is_empty() { "See its work".into() } else { format!("{words}: see its work") }, iced::widget::tooltip::Position::Bottom);
            }
            if crate::linked::commit(l).is_some() {
                let p = piece("Commit", Some(now), open, keyed, false).on_press(Message::Detail(Pick::Open(l.clone())));
                return hint(p, "See what it changed", iced::widget::tooltip::Position::Bottom);
            }
            let p = piece(if web { "Web page" } else if file { "Linked file" } else { "Linked page" }, Some(now), open, keyed, false).on_press(if opens { Message::Detail(Pick::Open(l.clone())) } else { toggle.clone() });
            hint(p, self.link_told(l), iced::widget::tooltip::Position::Bottom)
        });
        let change = round_in("pencil", "Change the links", SOFT, 26.0, Some(toggle.clone()));
        self.with_menu(id, At::Below, row(all).push(change).align_y(Alignment::Center).wrap())
    }

    /// What one of a card's links leads to.
    pub(super) fn link_told(&self, l: &str) -> String {
        use super::docs::editor::Goal;
        let goal = match () {
            _ if is_web(l) => Goal::Web(l.into()),
            _ if crate::linked::is_file(l) => Goal::File(l.into()),
            _ if let Some(b) = crate::linked::branch(l) => Goal::Branch(b.into()),
            _ if let Some(c) = crate::linked::commit(l) => Goal::Commit(c.into()),
            _ => Goal::Page(l.into()),
        };
        self.leads_to(&goal).1
    }

    /// A small round button for a detail of the blank card.
    pub(super) fn detail_dot<'a>(&'a self, b: &'a Board, d: Detail) -> Element<'a, Message> {
        let across = ts(26.0);
        let now = self.set_to(b, &self.blank, d);
        let color = now.as_ref().map(|n| n.0.color);
        let icon = now.map_or_else(|| glyph(d.icon()), |(b, _)| b.icon);
        let id = MenuId::Detail(d);
        let l = live(Space::new().width(across).height(across), move |p, l| {
            let t = tok();
            let lit = l.hover.max(l.on);
            let at = p.bounds.center();
            p.circle(at, across, color.map_or(mix(t.badge, t.text, 0.15 * lit), |c| mix(mix(t.card, c, 0.6), t.text, 0.12 * lit)));
            p.icon(&icon, at, across * 0.54, if color.is_some() { Color::WHITE } else { mix(SOFT, t.text, lit) }, 0.0);
        })
        .on(self.menu_open(&id))
        .on_press(Message::Menu(menus::Msg::Toggle(id.clone())));
        let named = hint(l, d.name(), iced::widget::tooltip::Position::Bottom);
        self.with_menu(id, At::Below, named)
    }
}

/// A piece to click: badge, small name and value; a faint outline when not set. `changes`: a click changes it.
fn piece<'a>(name: &'static str, now: Option<(Badge, String)>, open: bool, keyed: bool, changes: bool) -> crate::widgets::live::Live<'a, Message> {
    let badge = ts(30.0);
    let pad = ts(7.0);
    let value = now.as_ref().map_or(String::new(), |n| n.1.clone());
    let words: Element<'a, Message> = match &now {
        Some((_, v)) => column![text(name).size(ts(11.0)).color(SOFT), roll(v.clone(), 13.0, MEDIUM, tok().text)].into(),
        None => text(name).size(ts(13.0)).color(SOFT).into(),
    };
    let letter = now.as_ref().and_then(|n| n.0.letter.clone()).map(|l| text(l).size(badge * 0.43).font(MEDIUM).color(Color::WHITE));
    let body = row![container(column![].push(letter)).center(badge), cut(container(words).max_width(ts(250.0)).clip(true), value.clone(), ts(13.0), MEDIUM)].spacing(ts(9.0)).align_y(Alignment::Center);
    let (color, icon) = now.map_or((None, glyph("plus")), |(b, _)| (Some(b.color), b.icon));
    let pen = glyph("pencil");
    live(container(body).padding([pad, ts(11.0)]).style(|_| Default::default()), move |p, l| {
        let t = tok();
        let lit = l.hover.max(l.on);
        p.fill(p.bounds, ts(15.0), alpha(t.text, 0.075 * lit));
        let at = Point::new(p.bounds.x + ts(11.0) + badge / 2.0, p.bounds.center_y());
        // A new value makes the badge bounce once.
        let bump = l.click.map_or(0.0, |s| ((s / 0.21).min(1.0) * std::f32::consts::PI).sin() * 0.22);
        match color {
            Some(c) => {
                p.circle(at, badge * (1.0 + bump), mix(t.dialog, c, 0.5));
                p.icon(&icon, at, badge * 0.52 * (1.0 + bump), Color::WHITE, 0.0);
            }
            None => {
                let edge = iced::Rectangle::new(Point::new(at.x - badge / 2.0, at.y - badge / 2.0), iced::Size::new(badge, badge));
                p.quad(edge, Border { color: mix(t.muted, t.text, 0.3 * lit), width: 1.5, radius: (badge / 2.0).into() }, Shadow::default(), Color::TRANSPARENT.into());
                p.icon(&icon, at, badge * 0.5, mix(SOFT, t.text, lit), 0.0);
            }
        }
        if color.is_some() && changes {
            pencil(p, &pen, l.hover);
        }
        super::card_editor::rim(p, ts(15.0), keyed);
    })
    .on(open)
    .pulse(value, 0.21)
}

/// The circles of a pop-up, and what goes under them.
pub(super) fn ring<'a>(strips: Vec<Strip<Message>>, at: Option<usize>, below: Option<Element<'a, Message>>) -> Element<'a, Message> {
    let per = if strips.len() > 12 { 5.0 } else { strips.len().min(6) as f32 };
    let all = row(strips.into_iter().enumerate().map(|(n, s)| circle(s, at == Some(n), n))).spacing(ts(4.0));
    let all = container(all.wrap().vertical_spacing(ts(4.0))).max_width(per * ts(66.0) + (per - 1.0) * ts(4.0) + 1.0);
    let body = column![all].push(below).spacing(ts(8.0)).align_x(Alignment::Center);
    let back = container(body).padding([ts(10.0), ts(12.0)]);
    let back: Element<'a, Message> = live(scroll(scrollable(back)), |p, l| {
        let t = tok();
        p.raised(p.bounds, ts(22.0), alpha(mix(t.strip, t.text, 0.06), l.enter), 0.6 * l.enter);
    })
    .enter(0, 90)
    .into();
    // Room for the shadow.
    container(back).padding(2).into()
}

/// The sign that a piece can be changed, in its top right corner.
pub fn pencil(p: &mut crate::widgets::live::Paint<'_>, pen: &Option<crate::icons::IconHandle>, t: f32) {
    let across = ts(21.0) * crate::app::anim::pop(t);
    if t > 0.0 {
        let at = Point::new(p.bounds.x + p.bounds.width - ts(7.0), p.bounds.y + ts(7.0));
        p.circle(at, across, tok().accent);
        p.icon(pen, at, across * 0.52, theme::on(tok().accent), 0.0);
    }
}

fn put(c: &mut Card, p: Pick) {
    match p {
        Pick::Type(t) => c.card_type = t,
        Pick::Priority(t) => c.priority = t,
        Pick::Tag(t) => match c.tags.iter().position(|x| *x == t) {
            Some(i) => {
                c.tags.remove(i);
            }
            None => c.tags.push(t),
        },
        Pick::Due(d) => c.due = d,
        Pick::Color(v) => c.color = v,
        Pick::Link(l) => match c.links.iter().position(|x| x.eq_ignore_ascii_case(&l)) {
            Some(i) => {
                c.links.remove(i);
            }
            None => c.links.push(l),
        },
        Pick::Person(p) => match c.people.iter().position(|x| *x == p) {
            Some(i) => {
                c.people.remove(i);
            }
            None => c.people.push(p),
        },
        Pick::AnyColor | Pick::New | Pick::Open(_) | Pick::Browse(_) | Pick::Browsed(..) => {}
    }
}

/// One `UpdateCard` holding only the fields that differ, so undo refuses only on real conflicts.
pub fn diff(from: &Card, to: &Card) -> Option<Op> {
    fn d<T: PartialEq + Clone>(a: &T, b: &T) -> Option<T> {
        (a != b).then(|| b.clone())
    }
    let patch = CardPatch {
        title: d(&from.title, &to.title),
        description: d(&from.description, &to.description),
        card_type: d(&from.card_type, &to.card_type),
        priority: d(&from.priority, &to.priority),
        color: d(&from.color, &to.color),
        links: d(&from.links, &to.links),
        tags: d(&from.tags, &to.tags),
        due: d(&from.due, &to.due),
        checklist: d(&from.checklist, &to.checklist),
        people: d(&from.people, &to.people),
    };
    (patch != CardPatch::default()).then(|| Op::UpdateCard { card_id: from.id.clone(), patch })
}

/// One choice: a colored circle with its name under it.
fn circle<'a>(s: Strip<Message>, lit: bool, nth: usize) -> Element<'a, Message> {
    let (across, wide) = (ts(36.0), ts(66.0));
    let letter = s.badge.letter.clone().map(|l| text(l).size(across * 0.43).font(MEDIUM).color(theme::on(s.badge.color)));
    let body = column![container(column![].push(letter)).center_y(across + ts(8.0)), text(s.label).size(ts(12.0)).width(Length::Fill).align_x(Alignment::Center)].width(wide).align_x(Alignment::Center).padding(iced::Padding::ZERO.bottom(ts(4.0)));
    let (on_now, b) = (s.on, s.badge);
    live(body, move |p, l| {
        let t = tok();
        let hover = l.hover.max(if lit { 1.0 } else { 0.0 });
        p.fill(p.bounds, ts(14.0), alpha(t.text, 0.07 * hover));
        let at = Point::new(p.bounds.center_x(), p.bounds.y + ts(4.0) + across / 2.0);
        let d = across * (0.4 + 0.6 * crate::app::anim::pop(l.enter));
        if on_now {
            p.circle(at, d + ts(7.0), Color::WHITE);
            p.circle(at, d + ts(3.0), mix(t.strip, t.text, 0.06));
        }
        let d = d * (1.0 + 0.12 * hover * if on_now { 0.0 } else { 1.0 });
        p.circle(at, d, alpha(b.color, l.enter));
        p.icon(&b.icon, at, d * 0.5, alpha(theme::on(b.color), l.enter), 0.0);
    })
    .ink(|l| alpha(tok().text, l.enter))
    .shift(|l| Vector::new(0.0, 4.0 * (1.0 - l.enter)))
    .enter(16 * nth.min(14) as u64, 160)
    .on_press_maybe(s.press)
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::date;

    #[test]
    fn quick_dates_never_repeat_a_day() {
        // Saturday: Friday is six days off.
        assert_eq!(quick_dates(date(2026, 12, 12)).iter().map(|d| d.0).collect::<Vec<_>>(), ["Today", "Tomorrow", "Friday", "Next week"]);
        for d in 0..7 {
            let days: Vec<_> = quick_dates(date(2026, 12, 7).saturating_add(d.days()));
            let mut seen: Vec<_> = days.iter().map(|d| d.1).collect();
            seen.sort();
            seen.dedup();
            assert_eq!(seen.len(), days.len(), "{days:?}");
        }
    }

    #[test]
    fn addresses_are_known_and_shown_short() {
        for (typed, want) in [("docs.rs/iced", Some("https://docs.rs/iced")), (" http://a.b ", Some("http://a.b")), ("a.b.co:80?x", Some("https://a.b.co:80?x")), ("Trip guide", None), ("v1.2", None), ("file:///c:/x.com", None), ("a b.com", None), ("", None)] {
            assert_eq!(typed_address(typed).as_deref(), want, "{typed}");
        }
        assert_eq!(link_name("https://www.example.com/docs/"), "example.com/docs");
        assert_eq!(link_name("Guide"), "Guide");
        assert_eq!(link_name("file:src/main%20loop.rs"), "main loop.rs");
    }

    #[test]
    fn a_change_holds_only_what_changed() {
        let a = Card::new("T", jiff::Timestamp::now());
        let mut b = a.clone();
        assert!(diff(&a, &b).is_none());
        put(&mut b, Pick::Tag("x".into()));
        let Some(Op::UpdateCard { patch, .. }) = diff(&a, &b) else { panic!() };
        assert_eq!(patch, CardPatch { tags: Some(vec!["x".into()]), ..Default::default() });
        put(&mut b, Pick::Tag("x".into()));
        assert!(diff(&a, &b).is_none());
    }
}
