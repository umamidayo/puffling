//! The Docs tab: the board's pages and the page editor.

pub mod editor;
pub mod pages;
pub mod spans;
pub mod toolbar;

use super::{App, Message};
use iced::Task;
use kanban_core::ops::Op;
use kanban_core::ops::docs::{list_docs, read_doc};

pub const RENAME_ID: &str = "doc-rename";

#[derive(Default)]
pub struct State {
    /// Page names (file names without `.md`), sorted.
    pub pages: Vec<String>,
    pub open: Option<editor::Editor>,
    /// (page being renamed, the new name typed so far).
    pub rename: Option<(String, String)>,
    pub delete_ask: Option<String>,
}

#[derive(Debug, Clone)]
pub enum Msg {
    Open(String),
    New,
    StartRename(String),
    RenameInput(String),
    CommitRename,
    AskDelete(String),
    Delete,
    CancelDelete,
    /// Typing in the page title at the top of the editor (renames on Enter).
    TitleInput(String),
    Editor(editor::Msg),
}

fn msg(m: Msg) -> Message {
    Message::Docs(m)
}

/// `base`, or `base (2)`, `base (3)`… whichever no page uses yet (Windows names ignore case).
fn free_name(pages: &[String], base: &str) -> String {
    let taken = |n: &str| pages.iter().any(|p| p.eq_ignore_ascii_case(n));
    let mut name = base.to_string();
    let mut n = 2;
    while taken(&name) {
        name = format!("{base} ({n})");
        n += 1;
    }
    name
}

impl App {
    /// Re-reads the page list; closes the open page if its file is gone.
    pub(super) fn refresh_docs(&mut self) {
        let Some(ctx) = &self.ctx else { return };
        self.docs.pages = list_docs(&ctx.docs_dir).unwrap_or_default();
        if self.docs.open.as_ref().is_some_and(|e| !self.docs.pages.contains(&e.title)) {
            self.docs.open = None;
        }
    }

    fn open_doc(&mut self, title: &str) {
        let Some(ctx) = &self.ctx else { return };
        match read_doc(&ctx.docs_dir, title) {
            Ok(text) => self.docs.open = Some(editor::Editor::load(title, &text)),
            Err(e) => self.error(e),
        }
    }

    pub(super) fn docs_msg(&mut self, m: Msg) -> Task<Message> {
        match m {
            Msg::Open(title) => self.open_doc(&title),
            Msg::New => {
                let name = free_name(&self.docs.pages, "Untitled");
                if self.run_op(Op::WriteDoc { title: name.clone(), text: Some(String::new()) }).is_some() {
                    self.open_doc(&name);
                }
            }
            Msg::StartRename(title) => {
                self.docs.rename = Some((title.clone(), title));
                return iced::widget::operation::focus(RENAME_ID);
            }
            Msg::RenameInput(v) => {
                if let Some(r) = &mut self.docs.rename {
                    r.1 = v;
                }
            }
            Msg::CommitRename => {
                let Some((from, to)) = self.docs.rename.take() else { return Task::none() };
                if to.trim().is_empty() || to == from {
                    return Task::none();
                }
                // Held aside: the reload inside run_op would close a page whose old name is gone.
                let mut held = self.docs.open.take_if(|e| e.title == from);
                let entry = self.run_op(Op::RenameDoc { from, to });
                // The inverse names the page's new file (sanitized, maybe with a suffix).
                if let (Some(open), Some(Op::RenameDoc { from: new, .. })) = (held.as_mut(), entry.and_then(|e| e.inverse)) {
                    open.title = new;
                }
                if held.is_some() {
                    self.docs.open = held;
                }
            }
            Msg::TitleInput(v) => {
                if let Some(open) = &self.docs.open {
                    self.docs.rename = Some((open.title.clone(), v));
                }
            }
            Msg::Editor(m) => {
                let asks_link = matches!(m, editor::Msg::LinkAsk(_));
                if let Some(open) = &mut self.docs.open {
                    let focus = open.update(m);
                    if asks_link && open.link.is_some() {
                        return iced::widget::operation::focus(editor::LINK_ID);
                    }
                    if let Some(i) = focus {
                        return iced::widget::operation::focus(editor::block_id(i));
                    }
                }
            }
            Msg::AskDelete(title) => self.docs.delete_ask = Some(title),
            Msg::CancelDelete => self.docs.delete_ask = None,
            Msg::Delete => {
                let Some(title) = self.docs.delete_ask.take() else { return Task::none() };
                if self.docs.open.as_ref().is_some_and(|e| e.title == title) {
                    self.docs.open = None;
                }
                self.run_op(Op::WriteDoc { title, text: None });
            }
        }
        Task::none()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::tests::test_app;
    use crate::app::{BoardTab, Message};
    use kanban_core::ops::Op;

    fn write(app: &mut crate::app::App, title: &str, text: &str) {
        app.run_op(Op::WriteDoc { title: title.into(), text: Some(text.into()) }).unwrap();
    }

    #[test]
    fn docs_tab_lists_pages() {
        let (_d, mut app) = test_app();
        write(&mut app, "b guide", "x");
        write(&mut app, "A intro", "y");
        let _ = app.update(Message::Tab(BoardTab::Docs));
        assert_eq!(app.docs.pages, vec!["A intro".to_string(), "b guide".to_string()]);
        let _ = app.update(Message::Docs(Msg::Open("A intro".into())));
        assert_eq!(app.docs.open.as_ref().map(|e| e.title.as_str()), Some("A intro"));
    }

    #[test]
    fn new_and_renamed_pages_get_safe_unique_files() {
        let (d, mut app) = test_app();
        let _ = app.update(Message::Tab(BoardTab::Docs));
        let _ = app.update(Message::Docs(Msg::New));
        let _ = app.update(Message::Docs(Msg::New));
        assert_eq!(app.docs.pages, vec!["Untitled".to_string(), "Untitled (2)".to_string()]);
        assert_eq!(app.docs.open.as_ref().unwrap().title, "Untitled (2)");
        let _ = app.update(Message::Docs(Msg::StartRename("Untitled (2)".into())));
        let _ = app.update(Message::Docs(Msg::RenameInput("a/b:c".into())));
        let _ = app.update(Message::Docs(Msg::CommitRename));
        let dir = app.ctx.as_ref().unwrap().docs_dir.clone();
        assert!(dir.join("a-b-c.md").is_file(), "{:?}", std::fs::read_dir(&dir).unwrap().collect::<Vec<_>>());
        assert_eq!(app.docs.open.as_ref().unwrap().title, "a-b-c");
        // Renaming onto a taken name gets a suffix.
        let _ = app.update(Message::Docs(Msg::StartRename("a-b-c".into())));
        let _ = app.update(Message::Docs(Msg::RenameInput("Untitled".into())));
        let _ = app.update(Message::Docs(Msg::CommitRename));
        assert_eq!(app.docs.pages, vec!["Untitled".to_string(), "Untitled (2)".to_string()]);
        assert!(app.docs.rename.is_none());
        drop(d);
    }

    #[test]
    fn delete_asks_then_is_undoable() {
        let (_d, mut app) = test_app();
        write(&mut app, "Guide", "keep me\n");
        let _ = app.update(Message::Tab(BoardTab::Docs));
        let _ = app.update(Message::Docs(Msg::Open("Guide".into())));
        let _ = app.update(Message::Docs(Msg::AskDelete("Guide".into())));
        assert_eq!(app.docs.delete_ask.as_deref(), Some("Guide"));
        assert_eq!(app.docs.pages.len(), 1);
        let _ = app.update(Message::Docs(Msg::Delete));
        assert!(app.docs.pages.is_empty());
        assert!(app.docs.open.is_none());
        let _ = app.update(Message::Key(crate::app::keys::Action::Undo));
        assert_eq!(app.docs.pages, vec!["Guide".to_string()]);
        let dir = app.ctx.as_ref().unwrap().docs_dir.clone();
        assert_eq!(std::fs::read_to_string(dir.join("Guide.md")).unwrap(), "keep me\n");
    }
}
