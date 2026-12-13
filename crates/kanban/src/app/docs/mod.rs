//! The Docs tab: the board's pages and the page editor.

pub mod audio;
pub mod editor;
pub mod media_view;
pub mod pages;
pub mod spans;
pub mod toolbar;

use super::anim::Glide;
use super::menus::MenuId;
use super::{App, BoardTab, Message, Modal, blocking};
use crate::code::{self, Lang};
use crate::media::{self, Loaded, Paste, Shape};
use iced::Task;
use kanban_core::model::Author;
use kanban_core::markdown::{self, Kind, MediaKind, embed_file, media_kind, youtube_id};
use kanban_core::ops::Op;
use kanban_core::ops::docs::{list_docs, read_doc};
use kanban_core::ops::files::{files_dir, list_files};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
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
    /// The board's attachments, sorted.
    pub files: Vec<String>,
    /// Pictures, clips and thumbnails on the open page, by path. `None` while loading.
    pub media: HashMap<PathBuf, Option<Loaded>>,
    pub audio: Option<audio::Playing>,
    /// The shape being dragged along: which clip, and where to (seconds).
    pub scrub: Option<(PathBuf, f32)>,
    /// The shapes of the sounds seen so far, kept while the app runs. `None` while it's worked out, or
    /// when it can't be.
    pub shapes: HashMap<PathBuf, Option<Shape>>,
    /// The page is moved aside, so the list shows.
    pub list_open: bool,
    /// The light in the list on its way to the open page, in rows. `None`: no page is open.
    pub lit: Option<Glide>,
}

impl State {
    /// Windows names ignore case.
    pub fn has_file(&self, name: &str) -> bool {
        self.files.iter().any(|f| f.eq_ignore_ascii_case(name))
    }

    /// For another board: only the sounds' shapes are still good.
    pub fn fresh(&mut self) -> State {
        State { shapes: std::mem::take(&mut self.shapes), ..State::default() }
    }

    /// How long a sound is: what the file says, or else what playing it through showed.
    pub fn length(&self, path: &Path) -> Option<Duration> {
        match self.media.get(path) {
            Some(Some(Loaded::Clip(t))) => t.or_else(|| Some(self.shapes.get(path)?.as_ref()?.length)),
            _ => None,
        }
    }

    /// Sends the light in the list to the open page.
    pub fn follow(&mut self, now: Instant) {
        let row = self.open.as_ref().and_then(|e| self.pages.iter().position(|p| *p == e.title));
        self.lit = row.map(|r| {
            let mut g = self.lit.unwrap_or_default();
            g.go(r as f32, if self.lit.is_some() { 200 } else { 0 }, now);
            g
        });
    }
}

fn thumb_path(docs_dir: &Path, id: &str) -> PathBuf {
    files_dir(docs_dir).join(".thumbs").join(format!("{id}.jpg"))
}

#[derive(Debug, Clone)]
pub enum Msg {
    Open(String),
    New,
    /// Moves the page aside, or back over the list.
    List(bool),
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
    /// Insert → Code file, or a media file (`true`), and the file picked for that page (by title).
    PickFile(bool),
    FilePicked(String, Option<PathBuf>),
    /// A file dropped on the window.
    Dropped(PathBuf),
    /// Ctrl+V with a picture or files on the clipboard.
    PasteMedia(Paste),
    /// A media file was copied into `dir` for the page `title`; `spot` is where the typing was at the start.
    Imported { title: String, dir: PathBuf, spot: editor::Spot, result: Result<String, String> },
    Loaded(PathBuf, Loaded),
    Shaped(PathBuf, Option<Shape>),
    /// Opens an attachment, or a YouTube link, outside the app.
    OpenFile(String),
    OpenLink(String),
    /// Moves an attachment to the Recycle Bin (the toast can undo it).
    RemoveFile(String),
    /// Plays a clip, or pauses and continues it.
    Play(PathBuf),
    Scrub(PathBuf, f32),
    ScrubDone,
    /// Moves the seek bar along.
    AudioTick,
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
        self.docs.files = list_files(&ctx.docs_dir);
        let dir = files_dir(&ctx.docs_dir);
        // A file that's gone may come back different, and an unreadable one may have been half copied.
        // Thumbnails aren't in the list and stay.
        let d = &mut self.docs;
        d.media.retain(|p, m| p.parent() != Some(&dir) || !matches!(m, Some(Loaded::Broken(_))) && p.file_name().is_some_and(|n| d.files.iter().any(|f| f.eq_ignore_ascii_case(&n.to_string_lossy()))));
        d.shapes.retain(|p, _| p.parent() != Some(&dir) || p.file_name().is_some_and(|n| d.files.iter().any(|f| f.eq_ignore_ascii_case(&n.to_string_lossy()))));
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
    /// On failure nothing on screen changes: the typing stays and is tried again a little later.
    fn save_doc(&mut self, title: &str, text: String) -> bool {
        let Some(id) = self.current.clone() else { return false };
        match self.store.execute(&id, Op::WriteDoc { title: title.into(), text: Some(text.clone()) }) {
            Ok(_) => {
                if let Some(open) = self.docs.open.as_mut().filter(|e| e.title == title) {
                    // Before the reload, so it doesn't take our own write for an outside change.
                    open.saved_text = text;
                    open.dirty_at = None;
                }
                self.reload();
                true
            }
            Err(e) => {
                if let Some(open) = self.docs.open.as_mut().filter(|e| e.title == title) {
                    open.dirty_at = Some(Instant::now() + Duration::from_secs(2));
                }
                self.error(e);
                false
            }
        }
    }

    /// Saves unsaved typing now. `false` while typing is still unsaved: the write failed, or the
    /// page changed on disk since it was loaded (that raises the conflict bar instead of writing).
    pub(super) fn flush_doc(&mut self) -> bool {
        let Some(ctx) = &self.ctx else { return true };
        let Some(open) = self.docs.open.as_mut().filter(|e| e.dirty_at.is_some()) else { return true };
        if open.conflict.is_some() {
            return false;
        }
        // The watcher can lag behind autosave, so look before writing over someone else's change.
        if let Ok(disk) = read_doc(&ctx.docs_dir, &open.title)
            && disk != open.saved_text
        {
            open.conflict = Some(disk);
            return false;
        }
        let (title, text) = (open.title.clone(), markdown::serialize(&open.page));
        self.save_doc(&title, text)
    }

    /// Saves before leaving the open page; `false` (with a toast) when that would drop typing.
    pub(super) fn leave_doc(&mut self) -> bool {
        let ok = self.flush_doc();
        if !ok && self.docs.open.as_ref().is_some_and(|e| e.conflict.is_some()) {
            self.error("Claude changed this page: pick a version in the bar first");
        }
        ok
    }

    /// Autosave once typing has paused.
    pub(super) fn docs_tick(&mut self, now: Instant) {
        if self.docs.open.as_ref().is_some_and(|e| e.conflict.is_none() && e.dirty_at.is_some_and(|t| now.saturating_duration_since(t) >= AUTOSAVE)) {
            self.flush_doc();
        }
    }

    fn open_doc(&mut self, title: &str) {
        let Some(ctx) = &self.ctx else { return };
        self.docs.media.clear();
        match read_doc(&ctx.docs_dir, title) {
            Ok(text) => self.docs.open = Some(editor::Editor::load(title, &text)),
            Err(e) => self.error(e),
        }
    }

    /// Starts loading what the open page shows and doesn't have yet.
    pub(super) fn load_media(&mut self) -> Task<Message> {
        let (BoardTab::Docs, Some(ctx), Some(open)) = (self.tab, &self.ctx, &self.docs.open) else { return Task::none() };
        let mut tasks = Vec::new();
        for b in &open.page.blocks {
            let (path, load): (PathBuf, fn(&Path) -> Loaded) = match b.kind {
                Kind::Embed => match embed_file(&b.text) {
                    Some(f) if self.docs.has_file(f) && media_kind(f) != Some(MediaKind::Video) => (files_dir(&ctx.docs_dir).join(f), media::load),
                    _ => continue,
                },
                Kind::YouTube => match youtube_id(&b.text) {
                    Some(id) => (thumb_path(&ctx.docs_dir, id), media::thumbnail),
                    None => continue,
                },
                _ => continue,
            };
            if b.kind == Kind::Embed && media_kind(&path.to_string_lossy()) == Some(MediaKind::Audio) && !self.docs.shapes.contains_key(&path) {
                self.docs.shapes.insert(path.clone(), None);
                let from = path.clone();
                // shortcut: a very long recording is read to its end even if its page is closed meanwhile; stop it then once that is noticeable.
                tasks.push(Task::perform(blocking(move || media::shape(&from).ok()), {
                    let path = path.clone();
                    move |s| msg(Msg::Shaped(path.clone(), s.flatten()))
                }));
            }
            if !self.docs.media.contains_key(&path) {
                self.docs.media.insert(path.clone(), None);
                let from = path.clone();
                tasks.push(Task::perform(blocking(move || load(&from)), move |l| {
                    msg(Msg::Loaded(path.clone(), l.unwrap_or_else(|| Loaded::Broken("it's damaged".into()))))
                }));
            }
        }
        if tasks.is_empty() { Task::none() } else { Task::batch(tasks) }
    }

    /// Whether the open page still shows this clip. Leaving it stops the sound.
    fn keeps_playing(&self, path: &Path) -> bool {
        let (BoardTab::Docs, Some(ctx), Some(open)) = (self.tab, &self.ctx, &self.docs.open) else { return false };
        let dir = files_dir(&ctx.docs_dir);
        open.page.blocks.iter().any(|b| b.kind == Kind::Embed && embed_file(&b.text).is_some_and(|f| self.docs.has_file(f) && dir.join(f) == path))
    }

    pub(super) fn stop_stale_audio(&mut self) {
        if self.docs.audio.as_ref().is_some_and(|a| a.ended() || !self.keeps_playing(&a.path)) {
            self.docs.audio = None;
        }
    }

    /// Starts a clip in place of the one that's playing. If it can't, that one plays on.
    fn play(&mut self, path: &Path, at: Duration, paused: bool) {
        match audio::Playing::start(path, at, paused) {
            Ok(clip) => self.docs.audio = Some(clip),
            Err(e) => self.error(format!("Couldn't play “{}”: {e}", path.file_name().unwrap_or_default().to_string_lossy())),
        }
    }

    /// Copies a media file into the board in the background; `Imported` then puts it on the page.
    fn import(&self, copy: impl FnOnce(&Path) -> Result<String, String> + Send + 'static) -> Task<Message> {
        let (Some(ctx), Some(open)) = (&self.ctx, &self.docs.open) else { return Task::none() };
        let (title, dir, spot) = (open.title.clone(), files_dir(&ctx.docs_dir), open.spot());
        let to = dir.clone();
        Task::perform(blocking(move || copy(&to)), move |r| {
            msg(Msg::Imported { title: title.clone(), dir: dir.clone(), spot: spot.clone(), result: r.unwrap_or_else(|| Err("Couldn't add that file: it's damaged".into())) })
        })
    }

    /// Adds a file to the open page: media is copied into the board, text becomes a named snippet.
    fn add_file(&mut self, path: PathBuf) -> Task<Message> {
        if media_kind(&path.to_string_lossy()).is_some() {
            return self.import(move |dir| media::import(&path, dir));
        }
        self.add_code_file(&path);
        Task::none()
    }

    fn add_code_file(&mut self, path: &Path) {
        let Some(open) = &mut self.docs.open else { return };
        match code::read_file(path) {
            Ok(text) => {
                let ext = path.extension().unwrap_or_default().to_string_lossy();
                let lang = Lang::from_tag(&ext).unwrap_or_else(|| code::detect(&text));
                let file = path.file_name().map(|f| f.to_string_lossy().into_owned());
                if let Some(i) = open.insert_code(text, lang.tag().into(), file) {
                    // Nobody is typing in it yet, so a long file starts folded.
                    open.expanded[i] = false;
                }
            }
            Err(e) => self.error(e),
        }
    }

    pub(super) fn docs_msg(&mut self, m: Msg) -> Task<Message> {
        match m {
            // Also how a card's linked-doc icon gets here, from the Board tab.
            Msg::Open(title) => {
                if !self.leave_doc() {
                    return Task::none();
                }
                self.tab = BoardTab::Docs;
                self.menu = None;
                self.docs.list_open = false;
                self.open_doc(&title);
            }
            Msg::List(open) => {
                self.docs.list_open = open;
                self.docs.delete_ask = None;
            }
            Msg::New => {
                if !self.leave_doc() {
                    return Task::none();
                }
                let name = free_name(&self.docs.pages, "Untitled");
                if self.run_op(Op::WriteDoc { title: name.clone(), text: Some(String::new()) }).is_some() {
                    self.docs.list_open = false;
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
                if !self.leave_doc() {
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
            Msg::Editor(editor::Msg::Copy(i)) => {
                if let Some(b) = self.docs.open.as_ref().and_then(|e| e.page.blocks.get(i)) {
                    return iced::clipboard::write(b.text.clone());
                }
            }
            Msg::Editor(m) => {
                let asks_link = matches!(m, editor::Msg::LinkAsk(_));
                if let Some(open) = &mut self.docs.open {
                    let was = open.slash;
                    let focus = open.update(m);
                    // `/` on an empty line opens its menu; typing on closes it.
                    if open.slash != was {
                        let slash = open.slash.map(|i| MenuId::Doc(toolbar::Menu::Slash(i)));
                        if let Some(id) = slash {
                            return self.open_menu(id);
                        } else if matches!(&self.menu, Some(o) if matches!(o.id, MenuId::Doc(toolbar::Menu::Slash(_)))) {
                            self.menu = None;
                        }
                    }
                    let Some(open) = &mut self.docs.open else { return Task::none() };
                    if asks_link && open.link.is_some() {
                        return iced::widget::operation::focus(editor::LINK_ID);
                    }
                    if let Some(i) = focus {
                        return iced::widget::operation::focus(editor::block_id(i));
                    }
                }
            }
            Msg::KeepMine => {
                if let Some(open) = &mut self.docs.open
                    && let Some(theirs) = open.conflict.take()
                {
                    // Seen and overruled: mine is written over it (theirs stays in undo).
                    open.saved_text = theirs;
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
                let Some(open) = &self.docs.open else { return Task::none() };
                let (focus, title) = (open.focus, open.title.clone());
                if !self.leave_doc() {
                    return Task::none();
                }
                let Some(board) = self.current.clone() else { return Task::none() };
                let found = if redo { self.store.last_redoable(&board, Author::User, None) } else { self.store.last_undoable(&board, Author::User, None) };
                // Only this page's own saves: a card move or another page is the board's Ctrl+Z.
                match found {
                    Ok(Some(e)) if matches!(&e.op, Op::WriteDoc { title: t, .. } if *t == title) => self.undo_entry(board, e.id),
                    Ok(_) => self.error(if redo { "Nothing to redo on this page" } else { "Nothing to undo on this page" }),
                    Err(e) => self.error(e),
                }
                // The reload replaced the editor; keep typing where you were, or just above if that's gone.
                // With no block focused, the next Ctrl+Z would be the board's.
                if let (Some(open), Some(f)) = (self.docs.open.as_mut(), focus)
                    && let Some(f) = (0..open.page.blocks.len().min(f + 1)).rev().find(|j| editor::editable(&open.page.blocks[*j].kind))
                        .or_else(|| open.page.blocks.iter().position(|b| editor::editable(&b.kind)))
                {
                    open.focus = Some(f);
                    open.expanded[f] = true;
                    return iced::widget::operation::focus(editor::block_id(f));
                }
            }
            Msg::PickFile(media) => {
                let Some(open) = &mut self.docs.open else { return Task::none() };
                open.clear_slash();
                let title = open.title.clone();
                let dialog = rfd::AsyncFileDialog::new();
                let dialog = if media {
                    dialog.set_title("Choose a picture, video or audio file").add_filter("Pictures, video and audio", &markdown::MEDIA_EXTENSIONS)
                } else {
                    dialog.set_title("Choose a code or text file")
                };
                return Task::perform(dialog.pick_file(), move |f| msg(Msg::FilePicked(title.clone(), f.map(|f| f.path().to_path_buf()))));
            }
            Msg::FilePicked(_, None) => {}
            Msg::FilePicked(title, Some(path)) => {
                if self.docs.open.as_ref().is_some_and(|e| e.title == title) {
                    return self.add_file(path);
                } else {
                    self.error(format!("“{title}” isn't open any more, so the file wasn't added"));
                }
            }
            Msg::Dropped(path) => {
                if self.tab == BoardTab::Docs && self.docs.open.is_some() && matches!(self.modal, Modal::None) {
                    return self.add_file(path);
                } else {
                    self.error("Open a page in Docs to add this file");
                }
            }
            Msg::PasteMedia(Paste::Picture) => return self.import(media::import_clipboard),
            Msg::PasteMedia(Paste::Files) => return Task::batch(media::clipboard_files().into_iter().map(|f| self.add_file(f)).collect::<Vec<_>>()),
            Msg::Imported { result: Err(e), .. } => self.error(e),
            Msg::Imported { title, dir, spot, result: Ok(name) } => {
                self.refresh_docs();
                let here = self.ctx.as_ref().is_some_and(|c| files_dir(&c.docs_dir) == dir);
                match self.docs.open.as_mut().filter(|e| here && e.title == title) {
                    Some(open) => {
                        // A name being typed keeps the keyboard.
                        if let Some(i) = open.insert_import(name, &spot)
                            && self.docs.rename.is_none()
                        {
                            return iced::widget::operation::focus(editor::block_id(i));
                        }
                    }
                    None => self.error(format!("“{title}” isn't open any more; the file is in Files")),
                }
            }
            Msg::Loaded(path, loaded) => {
                // Only what's still waited for: the page may have changed meanwhile.
                if let Some(waiting @ None) = self.docs.media.get_mut(&path) {
                    *waiting = Some(loaded);
                }
            }
            Msg::Shaped(path, shape) => {
                self.docs.shapes.insert(path, shape);
            }
            Msg::OpenFile(name) => {
                let path = self.ctx.as_ref().filter(|_| self.docs.has_file(&name) && media_kind(&name).is_some()).map(|c| files_dir(&c.docs_dir).join(&name));
                match path.map(|p| media::open(p.as_os_str())) {
                    Some(Ok(())) => {}
                    Some(Err(e)) => self.error(e),
                    None => self.error(format!("“{name}” isn't a media file of this board")),
                }
            }
            Msg::RemoveFile(name) => {
                // Windows can't move a file that's in use.
                if self.docs.audio.as_ref().is_some_and(|a| a.path.file_name().is_some_and(|f| f.eq_ignore_ascii_case(&name))) {
                    self.docs.audio = None;
                }
                self.run_op(Op::RemoveFile { name });
            }
            Msg::Play(path) => match self.docs.audio.as_ref().filter(|a| a.path == path) {
                Some(clip) => clip.toggle(),
                None => self.play(&path, Duration::ZERO, false),
            },
            Msg::Scrub(path, at) => self.docs.scrub = Some((path, at)),
            Msg::ScrubDone => {
                let Some((path, at)) = self.docs.scrub.take() else { return Task::none() };
                let total = self.docs.length(&path);
                let paused = self.docs.audio.as_ref().is_some_and(|a| a.path == path && a.paused());
                self.play(&path, audio::seek_target(at, total), paused);
            }
            Msg::AudioTick => {}
            Msg::OpenLink(url) => {
                if youtube_id(&url).is_none() {
                    self.error("That isn't a link to a YouTube video");
                } else if let Err(e) = media::open(url.as_ref()) {
                    self.error(e);
                }
            }
            Msg::AskDelete(title) => self.docs.delete_ask = Some(title),
            Msg::CancelDelete => self.docs.delete_ask = None,
            Msg::Delete => {
                let Some(title) = self.docs.delete_ask.take() else { return Task::none() };
                if self.docs.open.as_ref().is_some_and(|e| e.title == title) {
                    self.docs.open = None;
                }
                // With no page left to read, the others are what's wanted.
                self.docs.list_open = true;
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
    use crate::app::{App, BoardTab, Message};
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
                crate::app::tests::new_board(app);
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

    /// Finding: a failed save must keep the typing, and the page must not reload over it.
    #[test]
    fn failed_save_keeps_typing_and_retries() {
        let (_d, mut app) = test_app();
        write(&mut app, "A", "v1\n");
        let _ = app.update(Message::Tab(BoardTab::Docs));
        type_into(&mut app, "A", "x");
        let path = app.ctx.as_ref().unwrap().docs_dir.join("A.md");
        let mut perm = std::fs::metadata(&path).unwrap().permissions();
        perm.set_readonly(true);
        std::fs::set_permissions(&path, perm.clone()).unwrap();
        let _ = app.update(Message::Tick(Instant::now() + Duration::from_millis(600)));
        assert_eq!(file(&app, "A"), "v1\n", "the write was refused");
        let open = app.docs.open.as_ref().unwrap();
        assert_eq!(open.page.blocks[0].text, "v1x", "typing kept");
        assert!(open.dirty_at.is_some(), "still unsaved");
        #[allow(clippy::permissions_set_readonly_false)]
        perm.set_readonly(false);
        // The failed save's backup copied the read-only flag (a real lock wouldn't); clear it too.
        for p in [path.clone(), path.with_extension("md.bak")] {
            if p.exists() {
                std::fs::set_permissions(&p, perm.clone()).unwrap();
            }
        }
        let _ = app.update(Message::Tick(Instant::now() + Duration::from_secs(5)));
        assert_eq!(file(&app, "A"), "v1x\n", "saved on the retry");
    }

    /// Finding: Claude's write can land before the watcher reports it; autosave must not overwrite it.
    #[test]
    fn autosave_notices_an_unreported_outside_write() {
        let (_d, mut app) = test_app();
        write(&mut app, "A", "v1\n");
        let _ = app.update(Message::Tab(BoardTab::Docs));
        type_into(&mut app, "A", "x");
        let id = app.current.clone().unwrap();
        let claude = kanban_core::store::Store::open(app.store.data_dir().to_path_buf(), kanban_core::model::Author::Claude).unwrap();
        claude.execute(&id, Op::WriteDoc { title: "A".into(), text: Some("claude\n".into()) }).unwrap();
        let _ = app.update(Message::Tick(Instant::now() + Duration::from_millis(600)));
        assert_eq!(file(&app, "A"), "claude\n");
        let open = app.docs.open.as_ref().unwrap();
        assert_eq!(open.conflict.as_deref(), Some("claude\n"));
        assert_eq!(open.page.blocks[0].text, "v1x");
    }

    /// Finding: while the conflict bar shows, leaving the page must not drop the typing.
    #[test]
    fn leaving_a_conflicted_page_keeps_the_typing() {
        let leave: [fn(&mut crate::app::App); 3] = [
            |app| drop(app.update(Message::Docs(Msg::Open("B".into())))),
            |app| drop(app.update(Message::Docs(Msg::New))),
            |app| {
                crate::app::tests::new_board(app);
                let _ = app.update(Message::Key(crate::app::keys::Action::Escape));
            },
        ];
        for (n, go) in leave.into_iter().enumerate() {
            let (_d, mut app) = test_app();
            write(&mut app, "A", "v1\n");
            write(&mut app, "B", "two\n");
            let _ = app.update(Message::Tab(BoardTab::Docs));
            type_into(&mut app, "A", "x");
            claude_writes(&mut app, "A", "claude\n");
            go(&mut app);
            let open = app.docs.open.as_ref().expect("page stays open");
            assert_eq!((open.title.as_str(), open.page.blocks[0].text.as_str()), ("A", "v1x"), "case {n}");
            assert!(open.conflict.is_some(), "case {n}");
        }
    }

    /// Finding: autosave waits for typing to stop, not for it to start.
    #[test]
    fn autosave_waits_until_typing_stops() {
        let (_d, mut app) = test_app();
        write(&mut app, "A", "v1\n");
        let _ = app.update(Message::Tab(BoardTab::Docs));
        type_into(&mut app, "A", "x");
        std::thread::sleep(Duration::from_millis(350));
        type_into(&mut app, "A", "y");
        let _ = app.update(Message::Tick(Instant::now() + Duration::from_millis(300)));
        assert_eq!(file(&app, "A"), "v1\n", "still typing");
        let _ = app.update(Message::Tick(Instant::now() + Duration::from_millis(600)));
        assert_eq!(file(&app, "A"), "v1xy\n");
    }

    /// Finding: Ctrl+Z in a page undoes that page's saves only, never an unrelated board change.
    #[test]
    fn page_undo_leaves_board_changes_alone() {
        let (_d, mut app) = test_app();
        write(&mut app, "A", "v1\n");
        let _ = app.update(Message::Tab(BoardTab::Docs));
        let _ = app.update(Message::Docs(Msg::Open("A".into())));
        crate::app::tests::add_card(&mut app, 0, "card");
        let _ = app.update(Message::Docs(Msg::Undo(false)));
        assert_eq!(crate::app::tests::board(&app).columns[0].cards.len(), 1, "card stays");
        assert_eq!(file(&app, "A"), "v1\n");
    }

    #[test]
    fn dropped_file_becomes_a_named_code_block() {
        let (d, mut app) = test_app();
        write(&mut app, "A", "intro\n");
        let ps = d.path().join("install.ps1");
        std::fs::write(&ps, "Get-Date\r\n").unwrap();
        // No page open: say so, change nothing.
        let _ = app.update(Message::Docs(Msg::Dropped(ps.clone())));
        assert!(app.toasts.items.last().unwrap().text.contains("Open a page"));
        let _ = app.update(Message::Tab(BoardTab::Docs));
        let _ = app.update(Message::Docs(Msg::Open("A".into())));
        let _ = app.update(Message::Docs(Msg::Dropped(ps.clone())));
        let _ = app.update(Message::Tick(Instant::now() + Duration::from_secs(1)));
        assert_eq!(file(&app, "A"), "intro\n\n```powershell title=\"install.ps1\"\nGet-Date\n```\n");
        // A program is refused with a message.
        let exe = d.path().join("x.exe");
        std::fs::write(&exe, b"MZ\0\0").unwrap();
        let _ = app.update(Message::Docs(Msg::Dropped(exe)));
        assert!(app.toasts.items.last().unwrap().text.contains("isn't a text file"));
        // The page changed while the file dialog was open: don't put it on the wrong page.
        let _ = app.update(Message::Docs(Msg::FilePicked("B".into(), Some(ps))));
        assert_eq!(app.docs.open.as_ref().unwrap().page.blocks.len(), 2);
    }

    fn last_toast(app: &crate::app::App) -> &str {
        &app.toasts.items.last().unwrap().text
    }

    /// The open board's attachments folder.
    fn attachments(app: &crate::app::App) -> PathBuf {
        kanban_core::ops::files::files_dir(&app.ctx.as_ref().unwrap().docs_dir)
    }

    fn put_file(app: &crate::app::App, name: &str, bytes: &[u8]) {
        std::fs::create_dir_all(attachments(app)).unwrap();
        std::fs::write(attachments(app).join(name), bytes).unwrap();
    }

    fn open_page(text: &str) -> (tempfile::TempDir, crate::app::App) {
        let (d, mut app) = test_app();
        write(&mut app, "A", text);
        let _ = app.update(Message::Tab(BoardTab::Docs));
        let _ = app.update(Message::Docs(Msg::Open("A".into())));
        (d, app)
    }

    #[test]
    fn dropped_media_lands_in_the_page_and_files() {
        let (d, mut app) = open_page("intro\n");
        let task = app.update(Message::Docs(Msg::Dropped(d.path().join("pic.png"))));
        assert!(task.units() > 0);
        assert_eq!(app.docs.open.as_ref().unwrap().page.blocks.len(), 1, "nothing until it's copied");
        put_file(&app, "pic.png", b"x");
        let dir = attachments(&app);
        let _ = app.update(Message::Docs(Msg::Imported { title: "A".into(), dir, spot: None, result: Ok("pic.png".into()) }));
        assert_eq!(app.docs.files, ["pic.png"]);
        let _ = app.update(Message::Tick(Instant::now() + Duration::from_secs(1)));
        assert!(file(&app, "A").starts_with("intro\n\n![[pic.png]]\n"));
    }

    /// Review Focus 4.
    #[test]
    fn late_import_never_lands_on_another_page() {
        let (_d, mut app) = open_page("intro\n");
        write(&mut app, "B", "two\n");
        let _ = app.update(Message::Docs(Msg::Open("B".into())));
        let dir = attachments(&app);
        let _ = app.update(Message::Docs(Msg::Imported { title: "A".into(), dir, spot: None, result: Ok("pic.png".into()) }));
        assert_eq!(last_toast(&app), "“A” isn't open any more; the file is in Files");
        // The same page name on another board.
        let _ = app.update(Message::Docs(Msg::Imported { title: "B".into(), dir: PathBuf::from("C:/elsewhere/attachments"), spot: None, result: Ok("pic.png".into()) }));
        let open = app.docs.open.as_ref().unwrap();
        assert_eq!((open.page.blocks.len(), open.dirty_at), (1, None));
    }

    #[test]
    fn failed_import_says_why() {
        let (_d, mut app) = open_page("intro\n");
        let dir = attachments(&app);
        let _ = app.update(Message::Docs(Msg::Imported { title: "A".into(), dir, spot: None, result: Err("Couldn't read “x.png”: odd".into()) }));
        assert_eq!(last_toast(&app), "Couldn't read “x.png”: odd");
        assert!(app.docs.open.as_ref().unwrap().dirty_at.is_none());
    }

    /// Review Focus 1.
    #[test]
    fn missing_file_loads_once_it_appears() {
        let (_d, mut app) = open_page("![[a.png]]\n\n![[v.mp4]]\n");
        assert!(app.docs.media.is_empty());
        put_file(&app, "a.png", b"x");
        put_file(&app, "v.mp4", b"x");
        app.refresh_docs();
        assert!(app.load_media().units() > 0);
        let pic = attachments(&app).join("a.png");
        assert!(matches!(app.docs.media.get(&pic), Some(None)) && app.docs.media.len() == 1, "a video has nothing to load");
        assert_eq!(app.load_media().units(), 0, "each file is loaded once");
        let _ = app.update(Message::Docs(Msg::Loaded(pic.clone(), Loaded::Clip(None))));
        assert!(matches!(app.docs.media.get(&pic), Some(Some(_))));
        std::fs::remove_file(&pic).unwrap();
        app.refresh_docs();
        assert!(app.docs.media.is_empty());
        // A result that comes in late for a page that's gone is dropped.
        let _ = app.update(Message::Docs(Msg::Loaded(pic, Loaded::Clip(None))));
        assert!(app.docs.media.is_empty());
    }

    #[test]
    fn clip_stops_when_its_page_is_left() {
        let leave: [fn(&mut crate::app::App); 5] = [
            |app| drop(app.update(Message::Tab(BoardTab::Board))),
            |app| drop(app.update(Message::Docs(Msg::Open("B".into())))),
            |app| drop(app.update(Message::Docs(Msg::Editor(editor::Msg::Remove(0))))),
            |app| {
                std::fs::remove_file(attachments(app).join("a.wav")).unwrap();
                app.refresh_docs();
            },
            crate::app::tests::new_board,
        ];
        for (n, go) in leave.into_iter().enumerate() {
            let (_d, mut app) = open_page("![[a.wav]]\n");
            write(&mut app, "B", "two\n");
            put_file(&app, "a.wav", &crate::media::wav(1));
            app.refresh_docs();
            let clip = attachments(&app).join("a.wav");
            assert!(app.keeps_playing(&clip) && !app.keeps_playing(Path::new("a.wav")));
            go(&mut app);
            assert!(!app.keeps_playing(&clip), "case {n}");
        }
    }

    #[test]
    #[ignore = "uses the real Recycle Bin; run by hand"]
    fn removed_file_is_undoable_from_its_toast() {
        let (_d, mut app) = open_page("![[a.wav]]\n");
        put_file(&app, "a.wav", &crate::media::wav(1));
        app.refresh_docs();
        let _ = app.update(Message::Docs(Msg::RemoveFile("a.wav".into())));
        assert!(app.docs.files.is_empty());
        assert_eq!((last_toast(&app), file(&app, "A").as_str()), ("Removed file a.wav", "![[a.wav]]\n"));
        let toast = app.toasts.items.last().unwrap().id;
        let _ = app.update(Message::UndoToast(toast));
        assert_eq!(app.docs.files, ["a.wav"]);
    }

    #[test]
    fn open_file_only_opens_known_media() {
        let (_d, mut app) = open_page("x\n");
        put_file(&app, "run.exe", b"MZ");
        app.refresh_docs();
        for name in ["run.exe", "gone.mp4", "..\\docs\\A.md"] {
            let n = app.toasts.items.len();
            let _ = app.update(Message::Docs(Msg::OpenFile(name.into())));
            assert_eq!(app.toasts.items.len(), n + 1, "{name}");
        }
        let n = app.toasts.items.len();
        let _ = app.update(Message::Docs(Msg::OpenLink("https://evil.com/".into())));
        assert_eq!(app.toasts.items.len(), n + 1);
    }

    #[test]
    fn half_copied_file_shows_once_its_complete() {
        let (_d, mut app) = open_page("![[a.png]]\n");
        put_file(&app, "a.png", b"half");
        app.refresh_docs();
        let path = attachments(&app).join("a.png");
        let thumb = thumb_path(&app.ctx.as_ref().unwrap().docs_dir, "aqz-KE-bpKQ");
        app.docs.media.insert(path.clone(), Some(Loaded::Broken("cut off".into())));
        app.docs.media.insert(thumb.clone(), Some(Loaded::Broken("offline".into())));
        app.refresh_docs();
        assert!(!app.docs.media.contains_key(&path), "read again");
        assert!(app.docs.media.contains_key(&thumb), "offline thumbnails aren't fetched on every save");
    }

    #[test]
    fn undoing_a_picture_keeps_the_caret_in_the_page() {
        let (_d, mut app) = open_page("one\n");
        let _ = app.update(Message::Docs(Msg::Editor(editor::Msg::Edit(0, iced::widget::text_editor::Action::Move(iced::widget::text_editor::Motion::DocumentEnd)))));
        put_file(&app, "a.png", b"x");
        let (dir, spot) = (attachments(&app), app.docs.open.as_ref().unwrap().spot());
        let _ = app.update(Message::Docs(Msg::Imported { title: "A".into(), dir, spot, result: Ok("a.png".into()) }));
        let _ = app.update(Message::Tick(Instant::now() + Duration::from_secs(1)));
        assert_eq!(app.docs.open.as_ref().unwrap().focus, Some(2));
        let _ = app.update(Message::Docs(Msg::Undo(false)));
        assert_eq!(file(&app, "A"), "one\n");
        // Without a focused block, the next Ctrl+Z would be the board's.
        assert_eq!(app.docs.open.as_ref().unwrap().focus, Some(0));
    }

    #[test]
    fn finished_import_never_moves_the_caret_off_new_typing() {
        use iced::widget::text_editor::{Action, Edit, Motion};
        let (_d, mut app) = open_page("one\n\ntwo\n");
        put_file(&app, "a.png", b"x");
        let dir = attachments(&app);
        let edit = |a| Message::Docs(Msg::Editor(editor::Msg::Edit(0, a)));
        let _ = app.update(edit(Action::Move(Motion::DocumentEnd)));
        let spot = app.docs.open.as_ref().unwrap().spot();
        let _ = app.update(edit(Action::Edit(Edit::Insert('!'))));
        let _ = app.update(Message::Docs(Msg::Imported { title: "A".into(), dir: dir.clone(), spot, result: Ok("a.png".into()) }));
        let open = app.docs.open.as_ref().unwrap();
        assert_eq!(open.focus, Some(0));
        assert_eq!(markdown::serialize(&open.page), "one!\n\n![[a.png]]\n\ntwo\n");
        // Nor out of a link being typed.
        let spot = open.spot();
        app.docs.open.as_mut().unwrap().link = Some((0, 0..3, "https://".into()));
        let _ = app.update(Message::Docs(Msg::Imported { title: "A".into(), dir, spot, result: Ok("a.png".into()) }));
        let open = app.docs.open.as_ref().unwrap();
        assert_eq!((open.focus, open.link.is_some()), (Some(0), true));
    }

    fn see(app: &App) -> iced_test::Simulator<'_, Message> {
        iced_test::Simulator::with_size(iced::Settings { default_font: iced::Font::with_name("Segoe UI"), ..Default::default() }, app.size, app.view())
    }

    /// Does what a click (or whatever `act` does) on the screen asks for.
    fn act(app: &mut App, act: impl FnOnce(&mut iced_test::Simulator<'_, Message>)) {
        let mut ui = see(app);
        act(&mut ui);
        for m in ui.into_messages().collect::<Vec<_>>() {
            let _ = app.update(m);
        }
    }

    #[test]
    fn the_list_is_under_the_page() {
        crate::app::anim::set_on(false);
        let (_d, mut app) = test_app();
        write(&mut app, "One", "1");
        write(&mut app, "Two", "2");
        let _ = app.update(Message::Tab(BoardTab::Docs));
        assert!(app.docs.list_open, "nothing is open yet, so it shows the pages");
        act(&mut app, |ui| drop(ui.click("Two").unwrap()));
        assert_eq!(app.docs.open.as_ref().map(|e| e.title.as_str()), Some("Two"));
        assert!(!app.docs.list_open && see(&app).find("New page").is_err(), "picking a page slides it back");
        assert_eq!(app.docs.lit.map(|l| l.target()), Some(1.0));
        act(&mut app, |ui| drop(ui.click(iced::widget::Id::new(crate::widgets::aside::HANDLE)).unwrap()));
        assert!(app.docs.list_open && see(&app).find("New page").is_ok());
        let _ = app.update(Message::Key(crate::app::keys::Action::Escape));
        assert!(!app.docs.list_open);
        let _ = app.update(Message::Docs(Msg::AskDelete("Two".into())));
        let _ = app.update(Message::Docs(Msg::Delete));
        assert!(app.docs.list_open && app.docs.lit.is_none());
        crate::app::anim::set_on(true);
    }

    fn press(app: &mut App, m: editor::Msg) {
        let _ = app.update(msg(Msg::Editor(m)));
    }

    #[test]
    fn a_slash_opens_the_round_choices() {
        use iced::widget::text_editor::{Action, Edit};
        let (_d, mut app) = test_app();
        let _ = app.update(Message::Tab(BoardTab::Docs));
        let _ = app.update(Message::Docs(Msg::New));
        let slash = MenuId::Doc(toolbar::Menu::Slash(0));
        press(&mut app, editor::Msg::Edit(0, Action::Edit(Edit::Insert('/'))));
        assert!(app.menu_open(&slash));
        let names: Vec<_> = app.menu_groups(&slash).into_iter().flat_map(|g| g.strips).map(|s| s.label).collect();
        assert!(names.len() == 13 && names.contains(&"Code file".into()) && names.contains(&"Media file".into()), "{names:?}");
        press(&mut app, editor::Msg::Edit(0, Action::Edit(Edit::Insert('x'))));
        assert!(app.menu.is_none(), "typing on closes it");
        press(&mut app, editor::Msg::Edit(0, Action::Edit(Edit::Backspace)));
        assert!(app.menu_open(&slash));
        act(&mut app, |ui| drop(ui.click("Warning").unwrap()));
        let b = &app.docs.open.as_ref().unwrap().page.blocks[0];
        assert!(matches!(b.kind, Kind::Callout { kind: markdown::CalloutKind::Warning, .. }) && b.text.is_empty() && app.menu.is_none(), "{b:?}");
        // The box's badge changes its kind.
        let badge = MenuId::Doc(toolbar::Menu::Box(0));
        let _ = app.update(Message::Menu(crate::app::menus::Msg::Toggle(badge.clone())));
        assert_eq!(app.menu_groups(&badge)[0].strips.iter().map(|s| s.on).collect::<Vec<_>>(), [true, false, false, false]);
        act(&mut app, |ui| drop(ui.click("Danger").unwrap()));
        assert!(matches!(app.docs.open.as_ref().unwrap().page.blocks[0].kind, Kind::Callout { kind: markdown::CalloutKind::Danger, .. }));
        // Turned into plain text, it has no badge and no menu.
        press(&mut app, editor::Msg::SetKind(0, Kind::Text));
        assert!(app.menu_groups(&badge)[0].strips.is_empty());
    }

    #[test]
    fn selecting_text_shows_the_bar() {
        use iced::widget::text_editor::{Action, Motion};
        let bar = || iced::widget::Id::new(toolbar::BAR);
        let (_d, mut app) = test_app();
        write(&mut app, "P", "some words\n\n```\ncode\n```\n");
        let _ = app.update(Message::Docs(Msg::Open("P".into())));
        press(&mut app, editor::Msg::Edit(0, Action::Move(Motion::DocumentStart)));
        assert!(see(&app).find(bar()).is_err());
        press(&mut app, editor::Msg::Edit(0, Action::Select(Motion::WordRight)));
        let at = see(&app).find(bar()).unwrap().bounds();
        assert!(at.x > 0.0 && at.x + at.width < app.size.width, "{at:?}");
        act(&mut app, |ui| drop(ui.click("B").unwrap()));
        let open = app.docs.open.as_ref().unwrap();
        assert_eq!(open.page.blocks[0].spans, vec![markdown::Span { range: 0..4, style: markdown::Style::Bold }]);
        assert!(see(&app).find(bar()).is_ok(), "it stays for the next change");
        // A click somewhere else takes it away.
        let mut ui = see(&app);
        ui.point_at(iced::Point::new(700.0, 600.0));
        ui.simulate(iced_test::simulator::click());
        assert!(ui.find(bar()).is_err());
        drop(ui);
        // Code has only the kinds.
        press(&mut app, editor::Msg::Edit(1, Action::SelectAll));
        assert!(see(&app).find(bar()).is_ok() && see(&app).find("B").is_err());
    }

    #[test]
    fn a_sound_without_a_length_gets_it_from_its_shape() {
        let (_d, mut app) = test_app();
        let path = PathBuf::from("x.mp3");
        app.docs.media.insert(path.clone(), Some(Loaded::Clip(None)));
        assert_eq!(app.docs.length(&path), None);
        let shape = Shape { bars: vec![1.0; media::BARS], length: Duration::from_secs(9) };
        let _ = app.update(msg(Msg::Shaped(path.clone(), Some(shape.clone()))));
        assert_eq!(app.docs.length(&path), Some(Duration::from_secs(9)));
        app.docs.media.insert(path.clone(), Some(Loaded::Clip(Some(Duration::from_secs(8)))));
        assert_eq!(app.docs.length(&path), Some(Duration::from_secs(8)), "what the file says goes first");
        // Opening another board keeps the shapes.
        crate::app::tests::new_board(&mut app);
        assert_eq!(app.docs.shapes.get(&path), Some(&Some(shape)));
    }
}
