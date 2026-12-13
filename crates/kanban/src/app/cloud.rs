//! What comes from the team's server: in words, and what it changes in the window.
use super::{App, Modal, docs};
use crate::cloud::line::Say;
use kanban_core::activity::ActivityEntry;
use kanban_core::cloud::{Notice, What, free_file};
use kanban_core::markdown;
use kanban_core::ops::{CardPatch, Op};
use kanban_core::store::Store;
use kanban_core::sync::change::{Change, Shelved};
use kanban_core::sync::fit::{Refusal, Thing};
use std::path::PathBuf;
use std::time::Instant;

/// The boards of one's team on this computer.
pub struct Place {
    pub folder: PathBuf,
    /// Where files go that would otherwise be lost.
    pub aside: PathBuf,
}

impl App {
    pub(super) fn shows_cloud(&self) -> bool {
        self.cloud.as_ref().is_some_and(|c| c.folder == self.store.data_dir())
    }

    pub(super) fn cloud_msg(&mut self, say: Say) {
        let now = Instant::now();
        match say {
            // The window has no place for it yet.
            Say::State(_) => {}
            Say::Notices(new) => {
                let Some(place) = &self.cloud else { return };
                let store = if self.shows_cloud() { Ok(self.store.clone()) } else { Store::open_cloud(place.folder.clone(), self.store.by(), place.aside.clone()) };
                let Ok(store) = store else { return };
                for n in new {
                    self.toasts.push(words(&n, &store), None, true, now);
                }
            }
            Say::Gone(unsent) => {
                let shown = self.shows_cloud();
                let typed = shown && self.put_typing_aside();
                if shown {
                    let home = crate::paths::resolve_data_dir(None, &self.prefs_dir).0;
                    self.modal = Modal::None;
                    self.show_folder(home);
                }
                self.cloud = None;
                let rest = if typed || unsent.is_some() { " What wasn't sent is in Documents." } else { "" };
                self.toasts.push(format!("You're no longer in this team.{rest}"), None, true, now);
            }
        }
    }

    /// The board that's showing is gone: what's typed in its page goes to a file. `false`: there's nothing.
    pub(super) fn put_typing_aside(&mut self) -> bool {
        let (Some(place), Some(open)) = (&self.cloud, &self.docs.open) else { return false };
        if open.dirty_at.is_none() {
            return false;
        }
        let file = free_file(&place.aside, &format!("{}.md", open.title));
        match file.and_then(|f| std::fs::write(f, markdown::serialize(&open.page))) {
            Ok(()) => true,
            Err(e) => {
                self.error(e);
                false
            }
        }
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

fn deletes(op: &Op) -> bool {
    match op {
        Op::RemoveCard { .. } | Op::PurgeArchived { .. } | Op::RemoveColumn { .. } | Op::RemoveFile { .. } | Op::WriteDoc { text: None, .. } => true,
        Op::Batch { ops } => ops.iter().any(deletes),
        _ => false,
    }
}

/// `store`: the cloud folder.
fn words(n: &Notice, store: &Store) -> String {
    let account = store.account().ok().flatten();
    let name = |who: Option<&str>| account.as_ref().map_or_else(|| "Someone".into(), |a| a.name(who));
    match &n.what {
        What::Refused { change, why, .. } => {
            let reason = account.as_ref().map_or_else(|| "It was too late".into(), |a| first_big(&a.reason(why)));
            match why {
                Refusal::ChangedSince { .. } if change.undoes.is_some() => format!("{reason}, so it wasn't undone."),
                Refusal::ChangedSince { .. } if deletes(&change.op) => format!("{reason}, so it wasn't deleted."),
                _ => format!("{reason}. Your change wasn't saved."),
            }
        }
        What::Replaced { replaced, title } => format!("{} also changed the {} of “{title}”.", name(replaced.who.as_deref()), parts(&replaced.value)),
        What::Clash { change, parts } => {
            let (what, who) = clashed(store, n.board.as_deref().unwrap_or_default(), change, parts.first().map(|p| &p.0));
            let what = what.map_or_else(|| "something".into(), |t| format!("“{t}”"));
            format!("{} changed the same part of {what}. Your version is kept.", name(who.as_deref()))
        }
        What::Renamed { from, to } => format!("“{from}” is now called “{to}”, as there was one already."),
        What::MovedAside { name, .. } => format!("“{name}” was changed outside Puffling. That version is now in Documents."),
        What::Unsent { name, .. } => format!("“{name}” was deleted a month ago. What you hadn't sent is in Documents."),
        What::NotShared { name } => format!("Your team's server doesn't know “{name}” any more. Your copy stays."),
        What::Removed { .. } => "You're no longer in this team.".into(),
    }
}

/// What `thing` is called, and who else changed it last.
fn clashed(store: &Store, board: &str, change: &Change, thing: Option<&Thing>) -> (Option<String>, Option<String>) {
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
mod tests;
