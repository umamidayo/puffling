//! What comes from the team's server: in words, and what it changes in the window.
use super::messages::Said;
use super::{App, Editing, Message, Modal, docs};
use iced::Task;
use crate::cloud::line::{Handle, OFFLINE, Say, State};
use kanban_core::activity::ActivityEntry;
use kanban_core::cloud::{ACCOUNT, Account, Notice, Waits, What, blank, free_file, keep, share};
use kanban_core::markdown;
use kanban_core::ops::files::list_files;
use kanban_core::ops::{CardPatch, Op};
use kanban_core::presets::Template;
use kanban_core::store::Store;
use kanban_core::sync::change::{Change, Shelved};
use kanban_core::sync::fit::{Refusal, Thing};
use kanban_core::sync::wire::Ask;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::time::Instant;

/// The boards of one's team on this computer.
pub struct Place {
    pub folder: PathBuf,
    /// Where files go that would otherwise be lost.
    pub aside: PathBuf,
    /// The running connection.
    pub line: Option<Handle>,
    pub state: State,
    /// The board that's being copied or made.
    pub coming: Option<Coming>,
    /// Newest first.
    pub notices: Vec<Said>,
    /// Oldest first.
    pub waits: Vec<Waits>,
}

/// A board on its way to the team's server.
#[derive(Debug, Clone, PartialEq)]
pub struct Coming {
    pub id: String,
    pub name: String,
    /// The local board it's a copy of. `None`: a new one, which opens once it's there.
    pub from: Option<String>,
    /// So many files stay behind.
    files: usize,
    /// The server has all of it.
    sent: bool,
}

#[derive(Debug, Clone)]
pub enum Msg {
    ToCloud(String),
    ToHere(String),
    Sent(Result<Value, String>),
    Deleted(Result<Value, String>),
}

impl Place {
    /// `None`: this computer is in no team.
    pub fn of(prefs_dir: &Path) -> Option<Place> {
        let folder = crate::paths::cloud_dir(prefs_dir);
        let stopped = folder.join(ACCOUNT).exists().then(|| account(&folder))?.and_then(|a| a.stopped);
        Some(Place { aside: crate::paths::aside_dir(prefs_dir), folder, line: None, state: stopped.map_or(State::Connecting, State::Stopped), coming: None, notices: Vec::new(), waits: Vec::new() })
    }
}

fn account(folder: &Path) -> Option<Account> {
    kanban_core::storage::load_json(&folder.join(ACCOUNT)).ok()
}

impl App {
    pub(super) fn shows_cloud(&self) -> bool {
        self.store.data_dir() == crate::paths::cloud_dir(&self.prefs_dir)
    }

    /// The boards of the profile that isn't shown.
    pub(super) fn other_store(&self) -> Option<Store> {
        let place = self.cloud.as_ref()?;
        if self.shows_cloud() {
            return Store::open(self.local_folder(), self.store.by()).ok();
        }
        if self.in_cloud() {
            return Some(self.store.clone());
        }
        Store::open_cloud(place.folder.clone(), self.store.by(), place.aside.clone()).ok()
    }

    /// The server answers right now.
    pub fn can_ask(&self) -> bool {
        self.cloud.as_ref().is_some_and(|c| c.state == State::On && c.line.is_some())
    }

    pub(super) fn ask(&self, what: Ask, then: fn(Result<Value, String>) -> Message) -> Task<Message> {
        match self.cloud.as_ref().and_then(|c| c.line.as_ref()).filter(|_| self.can_ask()) {
            Some(line) => Task::perform(line.ask(what), then),
            None => Task::done(then(Err(OFFLINE.into()))),
        }
    }

    /// Why no board can be sent to the team right now.
    pub fn cant_bring(&self) -> Option<&'static str> {
        match &self.cloud {
            None => Some("Join a team first"),
            Some(_) if !self.can_ask() => Some(OFFLINE),
            Some(c) if c.coming.is_some() => Some("Another board is on its way"),
            Some(_) => None,
        }
    }

    /// `asks` came from `share` or `blank`.
    fn bring(&mut self, asks: Vec<Ask>, from: Option<String>, files: usize) -> Task<Message> {
        if let Some(why) = self.cant_bring() {
            self.error(why);
            return Task::none();
        }
        let (Some(Ask::StartBoard { board, .. }), Some(place)) = (asks.first(), &mut self.cloud) else { return Task::none() };
        place.coming = Some(Coming { id: board.board.id.clone(), name: board.board.name.clone(), from, files, sent: false });
        let Some(line) = place.line.clone() else { return Task::none() };
        Task::perform(line.ask_all(asks), |r| Message::Copies(Msg::Sent(r)))
    }

    /// A new board in Cloud.
    pub(super) fn new_shared(&mut self, name: &str, t: Template) -> Task<Message> {
        self.bring(blank(name, t), None, 0)
    }

    pub(super) fn copies_msg(&mut self, m: Msg) -> Task<Message> {
        match m {
            Msg::ToCloud(id) => {
                if !self.leave_doc() {
                    return Task::none();
                }
                let files = list_files(&self.store.board_dir(&id).join("docs")).len();
                match share(&self.store, &id) {
                    Ok(asks) => return self.bring(asks, Some(id), files),
                    Err(why) => self.error(why),
                }
            }
            Msg::ToHere(id) => {
                if !self.leave_doc() {
                    return Task::none();
                }
                let kept = Store::open(self.local_folder(), self.store.by()).and_then(|to| keep(&self.store, &id, &to));
                match kept {
                    Ok(_) => {
                        let name = self.boards.iter().find(|b| b.0 == id).map_or("", |b| &b.1);
                        self.toasts.push(format!("“{name}” is on this computer too now. The copy is only yours."), None, false, Instant::now());
                    }
                    Err(e) => self.error(e),
                }
            }
            Msg::Sent(r) => {
                let Some(place) = &mut self.cloud else { return Task::none() };
                match r {
                    Ok(_) => {
                        let Some(c) = &mut place.coming else { return Task::none() };
                        c.sent = true;
                        if c.from.is_some() {
                            let files = match c.files {
                                0 => String::new(),
                                1 => " Its file stays on this computer for now.".into(),
                                n => format!(" Its {n} files stay on this computer for now."),
                            };
                            self.toasts.push(format!("Your team has a copy now.{files}"), None, false, Instant::now());
                        }
                        self.settle_coming();
                    }
                    Err(why) => {
                        if let Some(c) = place.coming.take() {
                            self.error(format!("“{}” didn't get to your team: {why}", c.name));
                        }
                    }
                }
            }
            Msg::Deleted(Err(why)) => self.error(why),
            Msg::Deleted(Ok(_)) => {}
        }
        Task::none()
    }

    /// The board that was on its way is there.
    pub(super) fn settle_coming(&mut self) {
        let shown = self.shows_cloud();
        let Some(place) = &mut self.cloud else { return };
        let there = |c: &Coming| c.sent && (!shown || self.boards.iter().any(|b| b.0 == c.id));
        let Some(c) = place.coming.take_if(|c| there(c)) else { return };
        // Not over something that's being written.
        if shown && c.from.is_none() && matches!(self.modal, Modal::None) && self.editing == Editing::None {
            self.select_board(c.id);
        }
    }

    pub(super) fn read_account(&mut self) {
        if let Some(a) = account(&crate::paths::cloud_dir(&self.prefs_dir)) {
            self.account = Some(a);
        }
    }

    pub(super) fn cloud_msg(&mut self, say: Say) {
        let now = Instant::now();
        match say {
            Say::Line(line) => {
                if let Some(place) = &mut self.cloud {
                    place.line = Some(line);
                }
                self.here.untold();
            }
            Say::State(new) => {
                self.read_account();
                let Some(place) = &mut self.cloud else { return };
                // Trying again doesn't mean that the reason is gone.
                let still = match place.state {
                    State::Stopped(_) => matches!(new, State::Connecting | State::Waiting { .. }),
                    State::Waiting { .. } => new == State::Connecting,
                    _ => false,
                };
                // Asked once, not at every try.
                let asks = !still && new != place.state;
                if !still {
                    place.state = new;
                }
                if asks || !self.shows_cloud() {
                    self.settle_join();
                }
                self.read_waits();
            }
            Say::Notices(new) => {
                let Some(place) = &self.cloud else { return };
                let store = if self.shows_cloud() { Ok(self.store.clone()) } else { Store::open_cloud(place.folder.clone(), self.store.by(), place.aside.clone()) };
                let Ok(store) = store else { return };
                for n in new {
                    let text = words(&n, &store);
                    let given = matches!(n.what, What::Given { .. });
                    if let (What::Given { card, .. }, Some(board)) = (&n.what, &n.board) {
                        let name = store.load_board(board).map(|c| c.board.name).unwrap_or_default();
                        self.given_note(board, card, text.clone(), name);
                    }
                    self.toasts.push(text, None, !given, now);
                }
                self.read_messages();
            }
            Say::Here(all) => self.they_are(all),
            Say::Gone(unsent) => {
                let shown = self.shows_cloud();
                let typed = shown && self.put_typing_aside();
                (self.cloud, self.account) = (None, None);
                self.they_are(Vec::new());
                if shown {
                    self.modal = Modal::None;
                    self.show_local();
                    self.save_prefs();
                }
                let rest = if typed || unsent.is_some() { " What wasn't sent is in Documents." } else { "" };
                self.toasts.push(format!("You're no longer in this team.{rest}"), None, true, now);
            }
        }
    }

    /// The board that's showing is gone.
    pub(super) fn board_gone(&mut self) {
        if self.shows_cloud() && self.put_typing_aside() {
            self.error("This board was deleted. What you were typing is in Documents.");
        }
        self.select_fallback();
    }

    /// What's typed in the open page and card goes to files, and they close. `false`: there's nothing.
    fn put_typing_aside(&mut self) -> bool {
        let Some(aside) = self.cloud.as_ref().map(|c| c.aside.clone()) else { return false };
        let page = self.docs.open.as_ref().filter(|o| o.dirty_at.is_some()).map(|o| (o.title.clone(), markdown::serialize(&o.page)));
        let card = self.sheet().and_then(|s| s.unsaved());
        let new = match &self.editing {
            super::Editing::NewCard { value, .. } if !value.trim().is_empty() => Some(("New card".to_string(), value.clone())),
            _ => None,
        };
        let (has_page, has_card, has_new) = (page.is_some(), card.is_some(), new.is_some());
        for (name, text) in page.into_iter().chain(card).chain(new) {
            if let Err(e) = free_file(&aside, &format!("{name}.md")).and_then(|f| std::fs::write(f, text)) {
                self.error(e);
                return false;
            }
        }
        if has_page {
            self.docs.open = None;
        }
        if has_card {
            self.modal = Modal::None;
        }
        if has_new {
            self.editing = super::Editing::None;
        }
        has_page || has_card || has_new
    }

    /// The open page of a shared board is the same one under any name.
    pub(super) fn follow_doc(&mut self) {
        let (Some(board), Some(open)) = (&self.current, &mut self.docs.open) else { return };
        let Some(id) = &open.id else { return };
        // One that can't be looked up right now is there.
        let Ok(name) = self.store.page_called(board, id) else { return };
        match name {
            Some(name) if name != open.title => {
                if let Some((from, _)) = self.docs.rename.as_mut().filter(|r| r.0 == open.title) {
                    from.clone_from(&name);
                }
                open.title = name;
            }
            Some(_) => {}
            // Deleted: the typing makes it a new page.
            None if open.dirty_at.is_some() => {
                (open.id, open.conflict) = (None, None);
                open.saved_text.clear();
                open.title = docs::free_name(&self.docs.pages, &open.title);
            }
            None => {
                self.docs.open = None;
                docs::close_page_menu(&mut self.menu);
            }
        }
    }
}

fn first_big(s: &str) -> String {
    let mut c = s.chars();
    c.next().map_or_else(String::new, |f| f.to_uppercase().chain(c).collect())
}

/// What `p` is about, such as "title and priority".
fn parts(p: &CardPatch) -> String {
    let all = [
        ("title", p.title.is_some()), ("description", p.description.is_some()), ("type", p.card_type.is_some()), ("priority", p.priority.is_some()),
        ("color", p.color.is_some()), ("linked pages", p.links.is_some()), ("tags", p.tags.is_some()), ("due date", p.due.is_some()),
        ("checklist", p.checklist.is_some()), ("people", p.people.is_some()),
    ];
    let named: Vec<&str> = all.into_iter().filter(|a| a.1).map(|a| a.0).collect();
    match named.split_last() {
        Some((last, [])) => (*last).into(),
        Some((last, rest)) => format!("{} and {last}", rest.join(", ")),
        None => "details".into(),
    }
}

/// `store`: the cloud folder.
pub(super) fn words(n: &Notice, store: &Store) -> String {
    let account = store.account().ok().flatten();
    let name = |who: Option<&str>| account.as_ref().map_or_else(|| "Someone".into(), |a| a.name(who));
    match &n.what {
        What::Refused { change, why, .. } => {
            let reason = account.as_ref().map_or_else(|| "It was too late".into(), |a| first_big(&a.reason(why)));
            match why {
                Refusal::ChangedSince { .. } if change.undoes.is_some() => format!("{reason}, so it wasn't undone."),
                Refusal::ChangedSince { .. } if change.deletes() => format!("{reason}, so it wasn't deleted."),
                _ => format!("{reason}. Your change wasn't saved."),
            }
        }
        What::Replaced { replaced, title } => format!("{} also changed the {} of “{title}”.", name(replaced.who.as_deref()), parts(&replaced.value)),
        What::Clash { change, parts } => {
            let (what, who) = clashed(store, n.board.as_deref().unwrap_or_default(), change, parts.first().map(|p| &p.0));
            let what = what.map_or_else(|| "something".into(), |t| format!("“{t}”"));
            format!("{} changed the same part of {what}. Your version is kept.", name(who.as_deref()))
        }
        What::Given { title, by, ai, .. } => format!("{}{} gave you “{title}”", name(by.as_deref()), if *ai { "'s AI" } else { "" }),
        What::Renamed { from, to } => format!("“{from}” is now called “{to}”, as there was one already."),
        What::MovedAside { name, .. } => format!("“{name}” was changed outside Puffling. That version is now in Documents."),
        What::Unsent { name, .. } => format!("“{name}” was deleted a month ago. What you hadn't sent is in Documents."),
        What::NotShared { name } => format!("Your team's server doesn't know “{name}” any more. Your copy stays."),
        What::Removed { unsent } => {
            let rest = if unsent.is_some() { " What you hadn't sent is in Documents." } else { "" };
            format!("You're in another team now. The boards from before are gone from this computer.{rest}")
        }
    }
}

/// What `thing` is called, and who else changed it last.
pub(super) fn clashed(store: &Store, board: &str, change: &Change, thing: Option<&Thing>) -> (Option<String>, Option<String>) {
    let (log, me) = (store.activity(board).unwrap_or_default(), store.me().ok().flatten());
    let last = |about: &dyn Fn(&ActivityEntry) -> bool| log.iter().rev().find(|e| e.who != me && about(e)).and_then(|e| e.who.clone());
    match thing {
        Some(Thing::Card(id)) => {
            let ctx = store.load_board(board).ok();
            let title = ctx.and_then(|c| c.board.find_card(id).map(|(col, k)| c.board.columns[col].cards[k].title.clone()));
            (title, last(&|e| e.card_id.as_ref() == Some(id)))
        }
        Some(Thing::Page(id) | Thing::File(id)) => {
            let then = change.names.iter().find(|x| x.kind == Shelved::Page && x.id == *id).map(|x| x.name.clone());
            let title = store.page_called(board, id).ok().flatten().or(then);
            let who = last(&|e| matches!(&e.op, Op::WriteDoc { title: t, .. } if Some(t) == title.as_ref()));
            (title, who)
        }
        None => (None, None),
    }
}

#[cfg(test)]
#[path = "cloud_tests.rs"]
pub mod tests;
