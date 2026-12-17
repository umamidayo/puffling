//! The Team list: who's in, invite links, and the server. It slides in from the right, over the board.
use super::color_picker::{capital, swatch};
use super::people::face;
use super::{App, Message, Modal};
use crate::cloud::line::State as Line;
use crate::theme::{self, MEDIUM, SEMIBOLD, SOFT, alpha, mix, on, resolve, tok, ts};
use crate::widgets::controls::{Badge, Strip, action, round, strip, well};
use crate::widgets::live::{glyph, live};
use iced::widget::{Space, column, container, row, text, text_input};
use iced::{Alignment, Color, Element, Fill, Padding, Point, Task};
use jiff::{Timestamp, ZonedDateTime};
use kanban_core::cloud::{Account, address};
use kanban_core::model::{Author, PALETTE};
use kanban_core::sync::wire::{Ask, Person, Team};
use serde_json::Value;
use std::time::Instant;

#[derive(Debug, Clone, PartialEq)]
pub enum Act {
    /// One's own name and color.
    Look,
    Computers(String),
    NewLink(String),
    MakeOwner(String),
    Remove(String),
    Leave,
    DropLink(String),
    DropComputer(String),
    RestoreBoard(String),
}

/// What the quiet buttons at the bottom show.
#[derive(Debug, Clone, PartialEq)]
pub enum Part {
    Links,
    /// Whose.
    Computers(String),
    Deleted,
    Server,
}

#[derive(Debug, Default)]
pub struct State {
    /// Whose strips are out.
    pub person: Option<String>,
    pub part: Option<Part>,
    /// Who the new link is for (`None`: a new member), and the link once it's there.
    pub link: Option<(Option<String>, Option<String>)>,
    /// Clicked once; the second click does it.
    pub sure: Option<Act>,
    /// The server was asked for something.
    pub busy: bool,
    /// One's name and color while they're being changed.
    pub look: Option<(String, String)>,
    /// The server's address while it's being changed.
    pub address: String,
}

#[derive(Debug, Clone)]
pub enum Msg {
    Open,
    Person(String),
    Invite,
    Do(Act),
    Name(String),
    Color(&'static str),
    SaveLook,
    Part(Part),
    Address(String),
    Go,
    Copy,
    /// The answers of the server.
    Linked(Result<Value, String>),
    Done(Result<Value, String>),
}

fn msg(m: Msg) -> Message {
    Message::Team(m)
}

pub fn owner(team: &Team, me: &str) -> bool {
    team.people.iter().any(|p| p.id == me && p.owner)
}

/// What `me` can do with `person`.
fn acts(team: &Team, me: &str, person: &str) -> Vec<Act> {
    let p = || person.to_string();
    match (person == me, owner(team, me)) {
        // The owner has to make someone else the owner first.
        (true, true) => vec![Act::Look, Act::Computers(p())],
        (true, false) => vec![Act::Look, Act::Computers(p()), Act::Leave],
        (false, true) => vec![Act::Computers(p()), Act::NewLink(p()), Act::MakeOwner(p()), Act::Remove(p())],
        (false, false) => Vec::new(),
    }
}

/// What it asks the server, and whether a second click is needed for it.
fn asks(a: &Act) -> Option<(Ask, bool)> {
    Some(match a.clone() {
        Act::Look | Act::Computers(_) | Act::NewLink(_) => return None,
        Act::MakeOwner(to) => (Ask::HandOver { to }, true),
        Act::Remove(id) => (Ask::RemovePerson { id }, true),
        Act::Leave => (Ask::Leave, true),
        Act::DropComputer(id) => (Ask::RemoveComputer { id }, true),
        Act::DropLink(id) => (Ask::DropInvite { id }, false),
        Act::RestoreBoard(id) => (Ask::RestoreBoard { id }, false),
    })
}

fn last_here(seen: Timestamp, now: &ZonedDateTime) -> String {
    let day = seen.to_zoned_datetime(now.time_zone().clone()).date();
    match now.date().since(day).map_or(0, |s| s.get_days()) {
        ..=0 => "Last here today".into(),
        1 => "Last here yesterday".into(),
        2..=6 => format!("Last here on {}", day.strftime("%A")),
        _ => format!("Last here on {}", day.strftime("%b %-d")),
    }
}

fn role(a: &Account, p: &Person) -> String {
    let seen = a.team.computers.iter().filter(|c| c.person == p.id).filter_map(|c| c.seen).max();
    match seen.filter(|_| p.id != a.me) {
        _ if p.owner => "Owner".into(),
        Some(seen) => last_here(seen, &ZonedDateTime::now()),
        None => "Member".into(),
    }
}

impl App {
    fn team_list(&mut self) -> Option<&mut State> {
        match &mut self.modal {
            Modal::Team(s) => Some(s),
            _ => None,
        }
    }

    pub(super) fn team_msg(&mut self, m: Msg) -> Task<Message> {
        if matches!(m, Msg::Open) {
            if self.finish_typing() {
                self.modal = Modal::Team(State::default());
            }
            return Task::none();
        }
        let (can, me) = (self.can_ask(), self.me().unwrap_or_default().to_string());
        let mine = self.account.as_ref().and_then(|a| a.team.people.iter().find(|p| p.id == me)).map(|p| (p.name.clone(), p.color.clone()));
        let Some(s) = self.team_list() else {
            if let Msg::Done(Err(why)) | Msg::Linked(Err(why)) = m {
                self.error(why);
            }
            return Task::none();
        };
        let free = can && !s.busy;
        match m {
            Msg::Person(p) => {
                let person = (s.person.as_ref() != Some(&p)).then_some(p);
                *s = State { person, busy: s.busy, ..State::default() };
            }
            Msg::Part(p) => {
                let part = (s.part.as_ref() != Some(&p)).then_some(p);
                *s = State { part, busy: s.busy, ..State::default() };
            }
            Msg::Do(Act::Look) => s.look = if s.look.is_some() { None } else { mine },
            Msg::Do(Act::Computers(p)) => s.part = Some(Part::Computers(p)),
            Msg::Do(Act::NewLink(p)) if free => {
                *s = State { link: Some((Some(p.clone()), None)), busy: true, ..State::default() };
                return self.ask(Ask::InviteFor { person: p }, |r| msg(Msg::Linked(r)));
            }
            Msg::Invite if free => {
                *s = State { link: Some((None, None)), busy: true, ..State::default() };
                return self.ask(Ask::Invite, |r| msg(Msg::Linked(r)));
            }
            Msg::Do(act) if free => {
                let Some((what, twice)) = asks(&act) else { return Task::none() };
                if twice && s.sure.as_ref() != Some(&act) {
                    s.sure = Some(act);
                    return Task::none();
                }
                (s.sure, s.busy) = (None, true);
                return self.ask(what, |r| msg(Msg::Done(r)));
            }
            Msg::Name(n) => {
                if let Some(l) = &mut s.look {
                    l.0 = n;
                }
            }
            Msg::Color(c) => {
                if let Some(l) = &mut s.look {
                    l.1 = c.into();
                }
            }
            Msg::SaveLook if free => {
                let Some((name, color)) = s.look.clone().filter(|l| !l.0.trim().is_empty()) else { return Task::none() };
                s.busy = true;
                return self.ask(Ask::Look { name, color }, |r| msg(Msg::Done(r)));
            }
            Msg::Address(a) => s.address = a,
            Msg::Go => match address(&s.address) {
                Ok(to) => {
                    s.address.clear();
                    if let Some(line) = self.cloud.as_ref().and_then(|c| c.line.as_ref()) {
                        line.go_to(to);
                    }
                }
                Err(why) => self.error(why),
            },
            Msg::Copy => {
                if let Some((_, Some(link))) = s.link.clone() {
                    self.toasts.push("Copied. Send it to one person".into(), None, false, Instant::now());
                    return iced::clipboard::write(link);
                }
            }
            Msg::Linked(r) => {
                s.busy = false;
                let at = self.account.as_ref().map(|a| a.address.clone()).unwrap_or_default();
                let Some(s) = self.team_list() else { return Task::none() };
                match r {
                    Ok(v) => {
                        if let Some(l) = &mut s.link {
                            l.1 = Some(format!("{at}/join/{}", v["code"].as_str().unwrap_or_default()));
                        }
                    }
                    Err(why) => {
                        s.link = None;
                        self.error(why);
                    }
                }
            }
            Msg::Done(r) => {
                s.busy = false;
                match r {
                    Ok(_) => (s.person, s.look) = (None, None),
                    Err(why) => self.error(why),
                }
            }
            _ => {}
        }
        Task::none()
    }
}

/// A line that only tells, with a small button at its end.
fn fact<'a>(icon: &str, color: Color, title: String, note: String, end: Option<Element<'a, Message>>) -> Element<'a, Message> {
    let (g, badge, pad) = (glyph(icon), ts(30.0), ts(8.0));
    let words = column![text(title).size(ts(13.0)), text(note).size(ts(11.0)).color(SOFT)].width(Fill);
    live(row![Space::new().width(badge + pad).height(ts(46.0)), words].push(end).spacing(ts(4.0)).padding([0.0, pad]).align_y(Alignment::Center), move |p, _| {
        p.fill(p.bounds, ts(15.0), tok().strip);
        let at = Point::new(p.bounds.x + pad + badge / 2.0, p.bounds.center_y());
        p.circle(at, badge, color);
        p.icon(&g, at, badge * 0.54, on(color), 0.0);
    })
    .into()
}

fn quiet<'a>(icon: &str, color: Color, word: &'a str, open: bool, part: Part) -> Element<'a, Message> {
    let (g, badge, pad) = (glyph(icon), ts(28.0), ts(5.0));
    let body = container(text(word).size(ts(13.0))).padding(Padding::ZERO.left(badge + pad * 2.5).right(ts(12.0))).center_y(ts(38.0));
    live(body, move |p, l| {
        p.fill(p.bounds, ts(17.0), alpha(tok().text, 0.06 * l.hover.max(l.on)));
        let at = Point::new(p.bounds.x + pad + badge / 2.0, p.bounds.center_y());
        p.circle(at, badge, color);
        p.icon(&g, at, badge * 0.5, on(color), 0.0);
    })
    .ink(|l| mix(SOFT, tok().text, l.hover.max(l.on)))
    .on(open)
    .on_press(msg(Msg::Part(part)))
    .into()
}

fn name_of<'a>(a: &'a Account, id: &str) -> &'a str {
    a.team.people.iter().find(|p| p.id == id).map_or("someone", |p| &p.name)
}

fn act_strip(a: &Account, s: &State, act: Act, free: bool) -> Strip<Message> {
    let sure = s.sure.as_ref() == Some(&act);
    let (icon, color, label, note) = match &act {
        Act::Look => ("pencil", "blue", "Change my name or color".to_string(), ""),
        Act::Computers(p) if *p == a.me => ("monitor", "cyan", "My computers".into(), ""),
        Act::Computers(p) => ("monitor", "cyan", format!("{}'s computers", name_of(a, p)), ""),
        Act::NewLink(p) => ("key-round", "violet", format!("New link for {}", name_of(a, p)), ""),
        Act::MakeOwner(p) if sure => ("crown", "orange", format!("Make {} the owner?", name_of(a, p)), "You'll be a member then"),
        Act::MakeOwner(_) => ("crown", "orange", "Make owner".into(), ""),
        Act::Remove(p) if sure => ("log-out", "red", format!("Remove {}?", name_of(a, p)), "Their boards go from their computer"),
        Act::Remove(_) => ("log-out", "red", "Remove from team".into(), ""),
        Act::Leave if sure => ("log-out", "red", "Leave this team?".into(), "Its boards go from your computers"),
        _ => ("log-out", "red", "Leave this team".into(), ""),
    };
    // The first two need no server.
    let press = (free || matches!(act, Act::Look | Act::Computers(_))).then(|| msg(Msg::Do(act)));
    let strip = Strip::new(label, Badge::new(icon, resolve(color)), press).note(note.into()).on(sure);
    if color == "red" { strip.danger() } else { strip }
}

fn link_box<'a>(a: &'a Account, whose: Option<&str>, link: Option<&'a str>) -> Element<'a, Message> {
    let head = whose.map(|p| {
        let title = if p == a.me { "A link for your other computer".into() } else { format!("A new link for {}", name_of(a, p)) };
        column![text(title).size(ts(13.0)).font(SEMIBOLD), text("For a new computer, or if the old one is lost.").size(ts(11.0)).color(SOFT)].spacing(3)
    });
    let code = container(text(link.unwrap_or("Making a link…")).size(ts(12.0)).font(theme::MONO).wrapping(text::Wrapping::None)).width(Fill).clip(true).padding(Padding::ZERO.left(14));
    let line = row![code, action("copy", "Copy").main().done("Copied").on_press_maybe(link.map(|_| msg(Msg::Copy)))].spacing(8).align_y(Alignment::Center);
    let once = if whose.is_some() { "Works once, for a day." } else { "Works once, for 7 days. Send it to one person." };
    column![].push(head).push(well(line, false)).push(text(once).size(ts(11.0)).color(SOFT)).spacing(8).into()
}

fn look_box<'a>(look: &'a (String, String), free: bool) -> Element<'a, Message> {
    let name = text_input("Your name", &look.0).size(ts(13.0)).padding([9, 12]).style(theme::text_input_style).on_input(|n| msg(Msg::Name(n))).on_submit(msg(Msg::SaveLook));
    let colors = PALETTE.map(|c| swatch(resolve(c), look.1 == c, capital(c), msg(Msg::Color(c))));
    let save = action("check", "Save").main().on_press_maybe((free && !look.0.trim().is_empty()).then(|| msg(Msg::SaveLook)));
    column![well(name, false), row(colors).spacing(8).wrap(), save].spacing(10).padding([6, 0]).into()
}

fn part<'a>(app: &'a App, a: &'a Account, s: &'a State, part: &'a Part, free: bool) -> Element<'a, Message> {
    let day = |t: Timestamp| t.to_zoned_datetime(jiff::tz::TimeZone::system()).strftime("%b %-d").to_string();
    let press = |act: Act| free.then(|| msg(Msg::Do(act)));
    let boss = owner(&a.team, &a.me);
    let none = |words: &'static str| vec![container(text(words).size(ts(12.0)).color(SOFT)).center_x(Fill).padding(8).into()];
    let list: Vec<Element<'a, Message>> = match part {
        Part::Links if a.team.invites.is_empty() => none("No link is waiting to be used"),
        Part::Links => (a.team.invites.iter())
            .map(|i| {
                let title = i.person.as_ref().map_or_else(|| "For a new member".into(), |p| format!("For {}", if *p == a.me { "your other computer" } else { name_of(a, p) }));
                let end = round("x", "Stop this link", press(Act::DropLink(i.id.clone())));
                fact("key-round", resolve("orange"), title, format!("Not used yet, works until {}", day(i.until)), Some(end))
            })
            .collect(),
        Part::Computers(p) => (a.team.computers.iter().filter(|c| c.person == *p))
            .map(|c| {
                let act = Act::DropComputer(c.id.clone());
                let sure = s.sure.as_ref() == Some(&act);
                let note = if sure { "Click again: its cloud boards go from it".into() } else { c.seen.map_or_else(|| "Never here yet".into(), |t| last_here(t, &ZonedDateTime::now())) };
                let end = round(if sure { "trash-2" } else { "x" }, "Remove this computer", press(act));
                fact("monitor", resolve(if sure { "red" } else { "cyan" }), c.name.clone(), note, Some(end))
            })
            .chain((*p == a.me).then(|| strip(Strip::new("Add another computer", Badge::new("plus", resolve("violet")), press(Act::NewLink(a.me.clone()))), false, 0)))
            .collect(),
        Part::Deleted if a.team.deleted.is_empty() => none("No board was deleted"),
        Part::Deleted => (a.team.deleted.iter())
            .map(|b| {
                let end = boss.then(|| round("rotate-ccw", "Bring back", press(Act::RestoreBoard(b.id.clone()))));
                fact("trash-2", resolve("red"), b.name.clone(), format!("Deleted on {}", day(b.at)), end)
            })
            .collect(),
        Part::Server => {
            let state = match app.cloud.as_ref().map(|c| c.state) {
                Some(Line::On) => "Connected.",
                Some(Line::Off) => "Another Puffling on this computer is connected.",
                Some(Line::Stopped(why)) => why.words(),
                Some(Line::Waiting { .. }) => "You're offline. Puffling tries again by itself.",
                _ => "Connecting…",
            };
            let host = a.address.split_once("://").map_or(a.address.as_str(), |h| h.1);
            let new = text_input("It moved? Its new address", &s.address).size(ts(13.0)).padding([9, 12]).style(theme::text_input_style).on_input(|t| msg(Msg::Address(t))).on_submit(msg(Msg::Go));
            let go = action("arrow-right", "Go there").on_press_maybe((!s.address.trim().is_empty()).then(|| msg(Msg::Go)));
            vec![
                fact("server", resolve("violet"), host.into(), format!("{state} Whoever runs it can read these boards."), None),
                row![container(well(new, false)).width(Fill), go].spacing(8).align_y(Alignment::Center).into(),
            ]
        }
    };
    column(list).spacing(6).into()
}

pub fn view<'a>(app: &'a App, s: &'a State) -> Element<'a, Message> {
    let Some(a) = &app.account else { return Space::new().into() };
    let boss = owner(&a.team, &a.me);
    let free = app.can_ask() && !s.busy;
    let invite = boss.then(|| action("user-plus", "Invite").main().on_press_maybe(free.then(|| msg(Msg::Invite))));
    let head = row![text("Team").size(ts(18.0)).font(SEMIBOLD).width(Fill)].push(invite).push(round("x", "Close", Some(Message::CloseModal))).spacing(10).align_y(Alignment::Center);
    let offline = (!app.can_ask()).then(|| text("You're offline").size(ts(12.0)).color(resolve("orange")));
    let link = s.link.as_ref().map(|(whose, link)| link_box(a, whose.as_deref(), link.as_deref()));

    let mut people = column![].spacing(2);
    let mut here: Vec<&Person> = a.team.people.iter().filter(|p| !p.gone).collect();
    here.sort_by_key(|p| p.id != a.me);
    for p in here {
        let all = acts(&a.team, &a.me, &p.id);
        let who = app.who(Author::User, Some(&p.id));
        let dots = glyph("ellipsis");
        let can = !all.is_empty();
        let words = column![text(who.words()).size(ts(14.0)).font(MEDIUM), text(if app.others().any(|(_, o)| o.person == p.id) { "Here now".into() } else { role(a, p) }).size(ts(11.0)).color(SOFT)].width(Fill);
        let line = live(row![face(&who, ts(38.0)), words, Space::new().width(ts(24.0))].spacing(12).padding([7, 8]).align_y(Alignment::Center), move |p, l| {
            if can {
                let lit = l.hover.max(l.on);
                p.fill(p.bounds, 16.0, alpha(tok().text, 0.05 * lit));
                p.icon(&dots, Point::new(p.bounds.x + p.bounds.width - ts(20.0), p.bounds.center_y()), ts(17.0), alpha(SOFT, 0.45 + 0.55 * lit), 0.0);
            }
        })
        .on(s.person.as_ref() == Some(&p.id))
        .on_press_maybe(can.then(|| msg(Msg::Person(p.id.clone()))));
        people = people.push(line);
        if s.person.as_ref() == Some(&p.id) {
            let strips = all.into_iter().enumerate().map(|(i, act)| strip(act_strip(a, s, act, free), false, i));
            people = people.push(column(strips).push(s.look.as_ref().map(|l| look_box(l, free))).spacing(6).padding(Padding::new(4.0).left(ts(50.0))));
        }
    }

    let quiets = [
        ("key-round", "orange", "Open links", Part::Links),
        ("monitor", "cyan", "My computers", Part::Computers(a.me.clone())),
        ("trash-2", "red", "Deleted boards", Part::Deleted),
        ("server", "violet", "Server", Part::Server),
    ];
    let quiets = quiets.map(|(icon, color, word, p)| quiet(icon, resolve(color), word, s.part.as_ref() == Some(&p), p));
    let more = s.part.as_ref().map(|p| part(app, a, s, p, free));
    column![head].push(offline).push(link).push(people).push(row(quiets).spacing(4).wrap()).push(more).spacing(14).padding(18).into()
}

#[cfg(test)]
#[path = "team_tests.rs"]
pub mod tests;
