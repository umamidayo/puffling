//! What has to be looked at in Cloud: messages with their own buttons, the choice between two versions, and the
//! changes that still wait for the server.
use super::cloud::{clashed, words};
use super::menus::{self, Group, MenuId};
use super::{App, Message, Modal};
use crate::cloud::line::State;
use crate::theme::{self, MEDIUM, SEMIBOLD, SOFT, alpha, mix, on, resolve, tok, ts};
use crate::widgets::controls::{Badge, Strip, action, message_card, round, small};
use crate::widgets::live::{glyph, live};
use iced::widget::{Space, column, container, rich_text, row, span, text};
use iced::{Alignment, Border, Color, Element, Fill, Task};
use jiff::{SignedDuration, Timestamp};
use kanban_core::cloud::{Notice, Settle, Stopped, Waits, What};
use kanban_core::model::Author;
use kanban_core::store::Store;
use kanban_core::sync::fit::{Refusal, Thing};
use std::path::Path;

/// Waiting this long is worth a word.
const LONG: SignedDuration = SignedDuration::from_secs(2);
/// So many changes are named, and the rest is a number.
const NAMED: usize = 8;

/// A message as it's shown.
pub struct Said {
    pub notice: Notice,
    pub text: String,
    /// The other person, by id.
    who: Option<String>,
    /// The page it's about, while it has two versions.
    pub page: Option<String>,
}

/// The choice between one's own version and someone else's.
pub struct Versions {
    notice: String,
}

#[derive(Debug, Clone)]
pub enum Msg {
    Settle(String, Settle),
    /// Shows both versions.
    Both(String),
    /// Opens the card it's about.
    Open(String),
    /// Opens the folder of the file it's about.
    Show(String),
    TryNow,
}

fn msg(m: Msg) -> Message {
    Message::Messages(m)
}

pub fn amber() -> Color {
    resolve("#fbbf24")
}

/// What the boards list says about changes on their way. `None`: all is well.
pub fn sending(state: &State, waits: &[Waits], now: Timestamp) -> Option<String> {
    match state {
        State::Stopped(Stopped::UnknownKey) => Some("New link needed".into()),
        State::Stopped(_) => Some("Update needed".into()),
        State::Waiting { .. } => Some("Offline".into()),
        _ => waits.first().filter(|w| now.duration_since(w.at) >= LONG).map(|_| format!("{} waiting", waits.len())),
    }
}

fn look(n: &Notice) -> (&'static str, &'static str) {
    match &n.what {
        What::Clash { .. } => ("split", "#fbbf24"),
        What::Refused { why: Refusal::Gone { .. }, .. } => ("trash-2", "red"),
        What::Refused { .. } => ("triangle-alert", "red"),
        What::Replaced { .. } | What::Renamed { .. } => ("pencil", "pink"),
        What::Given { .. } => ("gift", "blue"),
        What::MovedAside { .. } | What::Unsent { .. } | What::Removed { .. } => ("file-text", "cyan"),
        What::NotShared { .. } => ("cloud-off", "slate"),
    }
}

/// The file a message is about.
fn file(n: &Notice) -> Option<&Path> {
    match &n.what {
        What::MovedAside { to, .. } | What::Unsent { to, .. } => Some(to),
        What::Removed { unsent } => unsent.as_deref(),
        _ => None,
    }
}

impl Said {
    fn of(notice: Notice, store: &Store) -> Said {
        let who = match &notice.what {
            What::Clash { change, parts } => clashed(store, notice.board.as_deref().unwrap_or_default(), change, parts.first().map(|p| &p.0)).1,
            What::Replaced { replaced, .. } => replaced.who.clone(),
            _ => None,
        };
        Said { text: words(&notice, store), who, page: None, notice }
    }

    fn buttons(&self, app: &App) -> Vec<(String, Msg)> {
        let id = &self.notice.id;
        let settle = |word: &str, how| (word.to_string(), Msg::Settle(id.clone(), how));
        match &self.notice.what {
            What::Clash { .. } => vec![("See both".into(), Msg::Both(id.clone()))],
            What::Replaced { .. } => vec![settle(&format!("Use {}", app.whose(self)), Settle::Theirs), settle("Keep mine", Settle::Mine)],
            What::Given { .. } => vec![("Open it".into(), Msg::Open(id.clone()))],
            _ if file(&self.notice).is_some() => vec![("Show it".into(), Msg::Show(id.clone()))],
            What::Refused { change, .. } => {
                let ways = self.notice.ways();
                let all = [(Settle::BringBack, "Bring it back"), (Settle::Again, if change.deletes() { "Delete it anyway" } else { "Try again" })];
                all.into_iter().filter(|w| ways.contains(&w.0)).map(|(how, word)| settle(word, how)).collect()
            }
            _ => Vec::new(),
        }
    }
}

impl App {
    /// The messages of the shown profile, newest first.
    pub fn said(&self) -> &[Said] {
        self.cloud.as_ref().filter(|_| self.shows_cloud()).map_or(&[], |c| &c.notices)
    }

    pub fn waits(&self) -> &[Waits] {
        self.cloud.as_ref().filter(|_| self.shows_cloud()).map_or(&[], |c| &c.waits)
    }

    /// "Sam's", or "theirs" when it isn't known whose.
    fn whose(&self, s: &Said) -> String {
        s.who.as_ref().map_or_else(|| "theirs".into(), |w| format!("{}'s", self.who(Author::User, Some(w)).name))
    }

    /// Reads again what there's to say and what waits.
    pub(super) fn read_messages(&mut self) {
        if !self.shows_cloud() {
            return;
        }
        self.read_waits();
        let (Some(place), Ok(all)) = (&mut self.cloud, self.store.notices()) else { return };
        let mut old = std::mem::take(&mut place.notices);
        let store = &self.store;
        let said = |n: Notice| match old.iter().position(|s| s.notice.id == n.id) {
            Some(i) => old.swap_remove(i),
            None => Said::of(n, store),
        };
        place.notices = all.into_iter().rev().map(said).collect();
        for s in &mut place.notices {
            // It may have been renamed.
            if let (What::Clash { parts, .. }, Some(board)) = (&s.notice.what, &s.notice.board)
                && let Some((Thing::Page(id), _)) = parts.first()
            {
                s.page = store.page_called(board, id).ok().flatten();
            }
        }
        if let Modal::Versions(v) = &self.modal
            && !self.said().iter().any(|s| s.notice.id == v.notice)
        {
            self.shut();
        }
        if self.said().is_empty() && self.menu_open(&MenuId::Messages) {
            self.menu = None;
        }
    }

    pub(super) fn read_waits(&mut self) {
        if !self.shows_cloud() {
            return;
        }
        if let (Some(place), Ok(waits)) = (&mut self.cloud, self.store.waiting()) {
            place.waits = waits;
        }
    }

    /// Something is on its way, and nothing else tells when it has arrived.
    pub(super) fn on_its_way(&self) -> bool {
        !self.waits().is_empty() && self.cloud.as_ref().is_some_and(|c| matches!(c.state, State::On | State::Connecting | State::Off))
    }

    fn settle(&mut self, id: &str, how: Settle) {
        if !self.leave_doc() {
            return;
        }
        let Some(s) = self.said().iter().find(|s| s.notice.id == id) else { return };
        let (notice, theirs, clash) = (s.notice.clone(), self.whose(s), matches!(s.notice.what, What::Clash { .. }));
        if let Err(e) = self.store.settle(id, how) {
            self.error(e);
            return;
        }
        if matches!(self.modal, Modal::Versions(_)) {
            self.shut();
        }
        self.reload();
        self.read_messages();
        let done = match how {
            Settle::BringBack => "It's back, with your change",
            Settle::Mine if clash => "Your version is there now",
            Settle::Both => "Both are there now",
            Settle::Theirs if clash => {
                // One's own words are only in the message.
                let said = if theirs == "theirs" { "Theirs stays".into() } else { format!("{theirs} stays") };
                self.toasts.push(said, Some(super::UndoTarget::Choice(Box::new(notice))), false, std::time::Instant::now());
                return;
            }
            _ => return,
        };
        self.toasts.push(done.into(), None, false, std::time::Instant::now());
    }

    pub(super) fn messages_msg(&mut self, m: Msg) -> Task<Message> {
        match m {
            Msg::Settle(id, how) => self.settle(&id, how),
            Msg::Both(id) => {
                self.menu = None;
                self.modal = Modal::Versions(Versions { notice: id });
            }
            Msg::Open(id) => {
                let Some(n) = self.said().iter().find(|s| s.notice.id == id).map(|s| s.notice.clone()) else { return Task::none() };
                let (What::Given { card, .. }, Some(board)) = (n.what, n.board) else { return Task::none() };
                if !self.leave_doc() {
                    return Task::none();
                }
                self.menu = None;
                let there = self.show_board(&board);
                if self.current.as_ref() == Some(&board) && self.card(&card).is_some() {
                    self.tab = super::BoardTab::Board;
                    self.open_card(card);
                } else {
                    self.error("That card isn't on the board any more");
                }
                self.settle(&id, Settle::Drop);
                return there;
            }
            Msg::Show(id) => {
                let folder = self.said().iter().find(|s| s.notice.id == id).and_then(|s| file(&s.notice)?.parent().map(Path::to_path_buf));
                match folder.map(|f| crate::media::open(f.as_os_str())) {
                    Some(Ok(())) => self.settle(&id, Settle::Drop),
                    Some(Err(e)) => self.error(e),
                    None => {}
                }
            }
            Msg::TryNow => {
                if let Some(line) = self.cloud.as_ref().and_then(|c| c.line.as_ref()) {
                    line.try_now();
                }
            }
        }
        Task::none()
    }

    /// For the keyboard: a message's first button.
    pub(super) fn message_groups(&self) -> Vec<Group> {
        let strip = |s: &Said| {
            let press = s.buttons(self).into_iter().next().map(|b| b.1).unwrap_or_else(|| Msg::Settle(s.notice.id.clone(), Settle::Drop));
            Strip::new(s.text.clone(), Badge::new(look(&s.notice).0, amber()), Some(msg(press)))
        };
        let mut strips: Vec<_> = self.said().iter().map(strip).collect();
        if strips.is_empty() {
            strips.push(Strip::new("Nothing to look at", Badge::new("check", resolve("green")), None));
        }
        vec![Group { title: "", strips }]
    }

    /// `at`: the one the keyboard is on.
    pub(super) fn message_list(&self, at: Option<usize>) -> Element<'_, Message> {
        let cards = self.said().iter().enumerate().map(|(i, s)| {
            let (icon, color) = look(&s.notice);
            let buttons = s.buttons(self);
            let acts = (!buttons.is_empty()).then(|| row(buttons.into_iter().map(|(word, m)| small(word, Some(msg(m))))).spacing(6).into());
            let close = s.notice.ways().contains(&Settle::Drop).then(|| msg(Msg::Settle(s.notice.id.clone(), Settle::Drop)));
            message_card(icon, resolve(color), &s.text, acts, close, at == Some(i))
        });
        column(cards).spacing(6).into()
    }

    /// The changes that wait, in words, over "Try now".
    pub(super) fn waits_list(&self) -> Option<Element<'_, Message>> {
        let all = self.waits();
        let why = match self.cloud.as_ref()?.state {
            State::Stopped(s) => s.words(),
            State::Waiting { .. } if all.is_empty() => "There's no connection to your team's server",
            State::Waiting { .. } => "These go to your team once you're connected:",
            _ => "On their way to your team:",
        };
        let line = |t: String| text(t).size(ts(12.0)).color(SOFT);
        let more = all.len().checked_sub(NAMED).filter(|n| *n > 0).map(|n| line(format!("and {n} more")));
        let lines = column![text(why).size(ts(13.0))].extend(all.iter().take(NAMED).map(|w| line(w.text.clone()).into())).push(more).spacing(5);
        Some(container(lines).width(Fill).padding([10, 14]).style(theme::fill(tok().strip, 16.0)).into())
    }
}

pub(super) fn waits_groups(app: &App) -> Vec<Group> {
    let strip = if app.forgotten() {
        Strip::new("Use a new link", Badge::new("log-in", tok().accent), menus::pick(Message::Profile(super::profile::Msg::NewLink)))
    } else {
        Strip::new("Try now", Badge::new("refresh-cw", tok().accent), menus::pick(msg(Msg::TryNow)))
    };
    vec![Group { title: "", strips: vec![strip] }]
}

/// How many words of `a` and `b` are the same at the start and at the end.
fn alike(a: &str, b: &str) -> (usize, usize) {
    let (x, y): (Vec<_>, Vec<_>) = (a.split_whitespace().collect(), b.split_whitespace().collect());
    let head = x.iter().zip(&y).take_while(|(m, n)| m == n).count();
    let most = x.len().min(y.len()) - head;
    let tail = x.iter().rev().zip(y.iter().rev()).take(most).take_while(|(m, n)| m == n).count();
    (head, tail)
}

/// Where what's between the first `head` and the last `tail` words of `t` is.
fn between(t: &str, (head, tail): (usize, usize)) -> (usize, usize) {
    let words: Vec<(usize, usize)> = t.split_whitespace().map(|w| { let at = w.as_ptr() as usize - t.as_ptr() as usize; (at, at + w.len()) }).collect();
    match words.get(head..words.len() - tail) {
        Some([first, .., last]) => (first.0, last.1),
        Some([one]) => *one,
        _ => (t.len(), t.len()),
    }
}

/// `t` with what differs lit.
fn lit<'a>(t: &'a str, same: (usize, usize), color: Color) -> Element<'a, Message> {
    if t.is_empty() {
        return text("Nothing: it was removed").size(ts(14.0)).color(SOFT).into();
    }
    let (a, b) = between(t, same);
    let changed = span(&t[a..b]).background(alpha(color, 0.3)).border(Border { radius: 4.0.into(), ..Default::default() });
    rich_text::<(), _, _, _>([span(&t[..a]), changed, span(&t[b..])]).size(ts(14.0)).line_height(1.5).into()
}

/// Both versions side by side. A click keeps one.
pub fn versions<'a>(app: &'a App, v: &'a Versions) -> Element<'a, Message> {
    let Some(s) = app.said().iter().find(|s| s.notice.id == v.notice) else { return Space::new().into() };
    let What::Clash { parts, change } = &s.notice.what else { return Space::new().into() };
    let title = clashed(&app.store, s.notice.board.as_deref().unwrap_or_default(), change, parts.first().map(|p| &p.0)).0;
    let settle = |how| msg(Msg::Settle(v.notice.clone(), how));
    let side = |is_mine: bool| {
        let me = app.account.as_ref().map(|a| a.me.as_str());
        let w = app.who(Author::User, if is_mine { me } else { s.who.as_deref() });
        let color = w.color;
        let name = if is_mine { "Yours".to_string() } else if s.who.is_some() { format!("{}'s, there now", w.name) } else { "Theirs, there now".into() };
        let head = row![super::people::face(&w, ts(28.0)), text(name).size(ts(14.0)).font(SEMIBOLD)].spacing(9).align_y(Alignment::Center);
        let all = parts.iter().map(|(_, c)| lit(if is_mine { &c.mine } else { &c.theirs }, alike(&c.mine, &c.theirs), color));
        live(container(column![head, column(all).spacing(12)].spacing(9)).padding(13).width(Fill), move |p, l| {
            let border = Border { color: alpha(color, l.hover), width: 2.0 * l.hover, radius: ts(18.0).into() };
            p.quad(p.bounds, border, Default::default(), mix(tok().strip, color, 0.06 * l.hover).into());
        })
        .on_press(settle(if is_mine { Settle::Mine } else { Settle::Theirs }))
    };
    let g = glyph("split");
    let badge = live(Space::new().width(ts(34.0)).height(ts(34.0)), move |p, _| {
        p.circle(p.bounds.center(), p.bounds.width, amber());
        p.icon(&g, p.bounds.center(), p.bounds.width * 0.54, on(amber()), 0.0);
    });
    let ask = title.map_or_else(|| "Which one stays?".into(), |t| format!("{t}: which one stays?"));
    let head = row![badge, text(ask).size(ts(18.0)).font(SEMIBOLD).width(Fill), round("x", "Close", Some(Message::CloseModal))].spacing(11).align_y(Alignment::Center);
    let both = action("rows-2", "Keep both").on_press(settle(Settle::Both));
    let foot = row![text("Click the one to keep. You can undo it.").size(ts(12.0)).font(MEDIUM).color(SOFT).width(Fill), both].align_y(Alignment::Center);
    column![head, row![side(false), side(true)].spacing(10), foot].spacing(14).padding(20).into()
}

#[cfg(test)]
#[path = "messages_tests.rs"]
mod tests;
