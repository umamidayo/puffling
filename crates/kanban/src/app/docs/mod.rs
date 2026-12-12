//! The Docs tab: the board's pages and the page editor.

pub mod editor;
pub mod pages;
pub mod spans;
pub mod toolbar;

use super::{App, Message};
use iced::Task;
use kanban_core::markdown;
use kanban_core::ops::Op;
use kanban_core::ops::docs::{list_docs, read_doc};
use std::time::{Duration, Instant};

/// Typing is saved this long after it stops.
pub const AUTOSAVE: Duration = Duration::from_millis(500);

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
    /// The conflict bar: save over the outside change, or show it (saving mine first so undo reaches it).
    KeepMine,
    ShowTheirs,
    /// Ctrl+Z / Ctrl+Y inside a page: one save back or forward.
    Undo(bool),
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
    /// Re-reads the page list and notices outside changes to the open page: reloads it, or with
    /// unsaved typing keeps the typing and shows the conflict bar. A page deleted under unsaved
    /// typing stays open and is written again on the next save.
    pub(super) fn refresh_docs(&mut self) {
        let Some(ctx) = &self.ctx else { return };
        self.docs.pages = list_docs(&ctx.docs_dir).unwrap_or_default();
        let Some(open) = &mut self.docs.open else { return };
        let dirty = open.dirty_at.is_some();
        if !self.docs.pages.contains(&open.title) {
            if !dirty {
                self.docs.open = None;
            }
            return;
        }
        if let Ok(disk) = read_doc(&ctx.docs_dir, &open.title)
            && disk != open.saved_text
        {
            if dirty {
                open.conflict = Some(disk);
            } else {
                *open = editor::Editor::load(&open.title, &disk);
            }
        }
    }

    /// Writes `text` as the open page without a toast (the activity log still records it, for undo).
    fn save_doc(&mut self, title: &str, text: String) {
        let Some(id) = self.current.clone() else { return };
        if let Some(open) = self.docs.open.as_mut().filter(|e| e.title == title) {
            // Set first, so the reload below doesn't take our own write for an outside change.
            open.saved_text = text.clone();
            open.dirty_at = None;
        }
        let result = self.store.execute(&id, Op::WriteDoc { title: title.into(), text: Some(text) });
        self.reload();
        if let Err(e) = result {
            // Keeps the typing and tries again a little later.
            if let Some(open) = self.docs.open.as_mut() {
                open.dirty_at = Some(Instant::now() + Duration::from_secs(2));
            }
            self.error(e);
        }
    }

    /// Saves unsaved typing now (before switching page, tab or board, and before closing).
    pub(super) fn flush_doc(&mut self) {
        let Some(open) = self.docs.open.as_ref().filter(|e| e.dirty_at.is_some() && e.conflict.is_none()) else { return };
        let (title, text) = (open.title.clone(), markdown::serialize(&open.page));
        self.save_doc(&title, text);
    }

    /// Autosave once typing has paused.
    pub(super) fn docs_tick(&mut self, now: Instant) {
        if self.docs.open.as_ref().is_some_and(|e| e.dirty_at.is_some_and(|t| now.saturating_duration_since(t) >= AUTOSAVE)) {
            self.flush_doc();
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
            // Also how a card's linked-doc icon gets here, from the Board tab.
            Msg::Open(title) => {
                self.flush_doc();
                self.tab = super::BoardTab::Docs;
                self.filter_open = false;
                self.layout_open = false;
                self.open_doc(&title);
            }
            Msg::New => {
                self.flush_doc();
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
                // Saved under the old name first; the rename then moves it.
                self.flush_doc();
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
            Msg::KeepMine => {
                if let Some(open) = &mut self.docs.open {
                    open.conflict = None;
                }
                self.flush_doc();
            }
            Msg::ShowTheirs => {
                let Some(open) = &mut self.docs.open else { return Task::none() };
                let Some(theirs) = open.conflict.take() else { return Task::none() };
                let (title, mine) = (open.title.clone(), markdown::serialize(&open.page));
                self.save_doc(&title, mine);
                self.save_doc(&title, theirs.clone());
                self.docs.open = Some(editor::Editor::load(&title, &theirs));
            }
            Msg::Undo(redo) => {
                let focus = self.docs.open.as_ref().and_then(|e| e.focus);
                self.flush_doc();
                self.undo_last(redo);
                // The reload replaced the editor; keep typing where you were.
                if let (Some(open), Some(f)) = (self.docs.open.as_mut(), focus)
                    && f < open.page.blocks.len()
                {
                    open.focus = Some(f);
                    return iced::widget::operation::focus(editor::block_id(f));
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

    use super::editor::Msg as E;
    use crate::app::titlebar;
    use crate::app::watch::DiskEvent;
    use iced::widget::text_editor::{Action, Edit, Motion};
    use std::time::{Duration, Instant};

    fn file(app: &crate::app::App, title: &str) -> String {
        std::fs::read_to_string(app.ctx.as_ref().unwrap().docs_dir.join(format!("{title}.md"))).unwrap()
    }

    /// Opens `title` and types `s` at the end of its first block.
    fn type_into(app: &mut crate::app::App, title: &str, s: &str) {
        if app.docs.open.as_ref().is_none_or(|e| e.title != title) {
            let _ = app.update(Message::Docs(Msg::Open(title.into())));
        }
        let _ = app.update(Message::Docs(Msg::Editor(E::Edit(0, Action::Move(Motion::DocumentEnd)))));
        for c in s.chars() {
            let _ = app.update(Message::Docs(Msg::Editor(E::Edit(0, Action::Edit(Edit::Insert(c))))));
        }
    }

    fn claude_writes(app: &mut crate::app::App, title: &str, text: &str) {
        let id = app.current.clone().unwrap();
        let claude = kanban_core::store::Store::open(app.store.data_dir().to_path_buf(), kanban_core::model::Author::Claude).unwrap();
        claude.execute(&id, Op::WriteDoc { title: title.into(), text: Some(text.into()) }).unwrap();
        let _ = app.update(Message::Disk(vec![DiskEvent::Board(id)]));
    }

    #[test]
    fn autosave_after_debounce_writes_markdown() {
        let (_d, mut app) = test_app();
        write(&mut app, "Guide", "a **b**\n");
        let _ = app.update(Message::Tab(BoardTab::Docs));
        type_into(&mut app, "Guide", "!");
        let _ = app.update(Message::Tick(Instant::now()));
        assert_eq!(file(&app, "Guide"), "a **b**\n", "not before the pause");
        let _ = app.update(Message::Tick(Instant::now() + Duration::from_millis(600)));
        assert_eq!(file(&app, "Guide"), "a **b!**\n");
        assert!(app.docs.open.as_ref().unwrap().dirty_at.is_none());
        // Ctrl+Z in the page steps back one save and shows it.
        let _ = app.update(Message::Docs(Msg::Undo(false)));
        assert_eq!(file(&app, "Guide"), "a **b**\n");
        assert_eq!(app.docs.open.as_ref().unwrap().page.blocks[0].text, "a b");
    }

    #[test]
    fn pending_save_flushes_on_page_switch_and_close() {
        let triggers: [fn(&mut crate::app::App); 4] = [
            |app| drop(app.update(Message::Docs(Msg::Open("B".into())))),
            |app| drop(app.update(Message::Tab(BoardTab::Board))),
            |app| {
                let _ = app.update(Message::AddBoard);
                let _ = app.update(Message::Key(crate::app::keys::Action::Escape));
            },
            |app| drop(app.update(Message::Window(titlebar::Msg::Close))),
        ];
        for (n, trigger) in triggers.into_iter().enumerate() {
            let (_d, mut app) = test_app();
            write(&mut app, "A", "one\n");
            write(&mut app, "B", "two\n");
            let _ = app.update(Message::Tab(BoardTab::Docs));
            type_into(&mut app, "A", " more");
            let dir = app.ctx.as_ref().unwrap().docs_dir.clone();
            trigger(&mut app);
            assert_eq!(std::fs::read_to_string(dir.join("A.md")).unwrap(), "one more\n", "trigger {n}");
        }
    }

    #[test]
    fn disk_change_with_unsaved_typing_shows_conflict_bar() {
        let (_d, mut app) = test_app();
        write(&mut app, "A", "v1\n");
        let _ = app.update(Message::Tab(BoardTab::Docs));
        type_into(&mut app, "A", "x");
        claude_writes(&mut app, "A", "claude\n");
        let open = app.docs.open.as_ref().unwrap();
        assert_eq!(open.conflict.as_deref(), Some("claude\n"));
        assert_eq!(open.page.blocks[0].text, "v1x", "typing kept");
        let _ = app.update(Message::Tick(Instant::now() + Duration::from_secs(1)));
        assert_eq!(file(&app, "A"), "claude\n", "no autosave over it while the bar shows");
    }

    #[test]
    fn disk_change_without_edits_reloads_quietly() {
        let (_d, mut app) = test_app();
        write(&mut app, "A", "v1\n");
        let _ = app.update(Message::Tab(BoardTab::Docs));
        let _ = app.update(Message::Docs(Msg::Open("A".into())));
        claude_writes(&mut app, "A", "claude **wrote**\n");
        let open = app.docs.open.as_ref().unwrap();
        assert!(open.conflict.is_none());
        assert_eq!(open.page.blocks[0].text, "claude wrote");
    }

    #[test]
    fn keep_mine_and_show_theirs() {
        let (_d, mut app) = test_app();
        write(&mut app, "A", "v1\n");
        let _ = app.update(Message::Tab(BoardTab::Docs));
        type_into(&mut app, "A", "x");
        claude_writes(&mut app, "A", "claude\n");
        let _ = app.update(Message::Docs(Msg::KeepMine));
        assert_eq!(file(&app, "A"), "v1x\n");
        assert!(app.docs.open.as_ref().unwrap().conflict.is_none());

        type_into(&mut app, "A", "y");
        claude_writes(&mut app, "A", "claude 2\n");
        let _ = app.update(Message::Docs(Msg::ShowTheirs));
        assert_eq!(file(&app, "A"), "claude 2\n");
        assert_eq!(app.docs.open.as_ref().unwrap().page.blocks[0].text, "claude 2");
        // Mine was saved first, so undo brings it back.
        let _ = app.update(Message::Docs(Msg::Undo(false)));
        assert_eq!(file(&app, "A"), "v1xy\n");
    }
}
