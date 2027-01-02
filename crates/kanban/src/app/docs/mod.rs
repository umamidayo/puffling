//! The Docs tab: the board's pages and the page editor.

pub mod audio;
pub mod editor;
pub mod media_view;
pub mod pages;
pub mod spans;
pub mod toolbar;
pub mod video;
pub mod written;

use super::anim::Glide;
use super::menus::{MenuId, Target};
use super::{App, BoardTab, Message, Modal, blocking};
use crate::code::{self, Lang};
use crate::linked;
use crate::media::{self, Loaded, Paste, Shape};
use iced::Task;
use iced::widget::text_editor::{Action, Edit};
use kanban_core::model::{Author, DocLook, is_web};
use kanban_core::markdown::{self, Kind, MediaKind, embed_file, media_kind, youtube_id};
use kanban_core::ops::Op;
use kanban_core::ops::docs::{find, folder, folder_key, folder_name, list_docs, moved_to, read_doc};
use kanban_core::ops::files::{files_dir, list_files};
use kanban_core::store::StoreError;
use kanban_core::sync::mirror::Seen;
use kanban_core::sync::text::merge_text;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Typing is saved this long after it stops.
pub const AUTOSAVE: Duration = Duration::from_millis(500);
/// While someone else is in the page too, so that they see the words soon.
const AUTOSAVE_SEEN: Duration = Duration::from_millis(200);

pub const RENAME_ID: &str = "doc-rename";
const FIND_ID: &str = "docs-find";
/// The open page's scroll area, and the block in it to scroll to.
const PAGE_ID: &str = "doc-page";
const JUMP_ID: &str = "doc-jump";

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
    pub video: Option<video::Video>,
    /// The picture or video shown over the whole app.
    pub large: Option<String>,
    /// The shape being dragged along: which clip, and where to (seconds).
    pub scrub: Option<(PathBuf, f32)>,
    /// The shapes of the sounds seen so far, kept while the app runs. `None` while it's worked out, or
    /// when it can't be.
    pub shapes: HashMap<PathBuf, Option<Shape>>,
    /// The page is moved aside, so the list shows.
    pub list_open: bool,
    /// What's searched for in the pages, and where it is.
    pub find: String,
    pub hits: Vec<kanban_core::ops::docs::Hit>,
    /// The block to scroll to.
    pub jump: Option<usize>,
    /// The open page's headings are folded away.
    pub folded: bool,
    /// (folder being renamed, the new name typed so far).
    pub naming: Option<(String, String)>,
    /// New folders without a page yet. Nothing of them is saved.
    pub empty: Vec<String>,
    /// How the longer tables are looked through. Nothing of it is saved.
    pub tables: HashMap<TableKey, TableLook>,
    /// The light in the list on its way to the open page, in rows. `None`: no page is open.
    pub lit: Option<Glide>,
}

/// The closed folders, in lower case.
pub type Shut = std::collections::BTreeSet<String>;

#[derive(Debug, PartialEq)]
pub enum Row<'a> {
    Folder { name: String, count: usize, shut: bool },
    Page { title: &'a str, folder: Option<String> },
}

/// Windows names ignore case.
pub fn same_folder(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

/// Which table: its page and heads, its block, and its line in that.
pub type TableKey = (String, usize, usize);

#[derive(Debug, Clone, Default)]
pub struct TableLook {
    pub find: String,
    /// By which column, and whether the last comes first.
    pub sort: Option<(usize, bool)>,
}

impl State {
    /// Windows names ignore case.
    pub fn has_file(&self, name: &str) -> bool {
        self.files.iter().any(|f| f.eq_ignore_ascii_case(name))
    }

    /// For another board: only the sounds' shapes are still good, and the list stays as it was.
    pub fn fresh(&mut self) -> State {
        State { shapes: std::mem::take(&mut self.shapes), list_open: self.list_open, ..State::default() }
    }

    /// How long a sound is: what the file says, or else what playing it through showed.
    pub fn length(&self, path: &Path) -> Option<Duration> {
        match self.media.get(path) {
            Some(Some(Loaded::Film(_, t))) => *t,
            Some(Some(Loaded::Clip(t))) => t.or_else(|| Some(self.shapes.get(path)?.as_ref()?.length)),
            _ => None,
        }
    }

    /// The pages in a folder.
    fn inside<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a String> {
        self.pages.iter().filter(move |p| folder(p).is_some_and(|f| same_folder(f.0, name)))
    }

    /// Starts a search, or ends it with nothing to find.
    pub fn look_for(&mut self, words: String) {
        self.find = words;
        if self.find.trim().is_empty() {
            self.hits.clear();
        }
    }

    /// The folders by name, with the spelling of their first page.
    pub fn folders(&self) -> Vec<String> {
        let mut all: Vec<String> = Vec::new();
        for f in self.pages.iter().filter_map(|p| Some(folder(p)?.0)).chain(self.empty.iter().map(String::as_str)) {
            if !all.iter().any(|a| same_folder(a, f)) {
                all.push(f.into());
            }
        }
        all.sort_by_key(|f| f.to_lowercase());
        all
    }

    /// The list from top to bottom: the folders with their pages, then the pages in none. Of a closed folder only the
    /// open page shows.
    pub fn rows(&self, shut: Option<&Shut>) -> Vec<Row<'_>> {
        let mut rows = Vec::new();
        for name in self.folders() {
            let inside: Vec<&str> = self.pages.iter().map(String::as_str).filter(|p| folder(p).is_some_and(|f| same_folder(f.0, &name))).collect();
            let shut = shut.is_some_and(|s| s.contains(&name.to_lowercase()));
            rows.push(Row::Folder { name: name.clone(), count: inside.len(), shut });
            let seen = |p: &str| !shut || self.open.as_ref().is_some_and(|e| e.title == p);
            rows.extend(inside.into_iter().filter(|p| seen(p)).map(|title| Row::Page { title, folder: Some(name.clone()) }));
        }
        rows.extend(self.pages.iter().filter(|p| folder(p).is_none()).map(|title| Row::Page { title, folder: None }));
        rows
    }

    /// Sends the light in the list to the open page.
    pub fn follow(&mut self, shut: Option<&Shut>, now: Instant) {
        let row = self.open.as_ref().and_then(|e| self.rows(shut).iter().position(|r| matches!(r, Row::Page { title, .. } if *title == e.title)));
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
    /// Asks for a file, or a folder (`true`), and links to it where the typing is.
    PickLink(bool),
    /// Ctrl+F: puts the keyboard in the pages' search.
    AskFind,
    Find(String),
    Hits(String, Vec<kanban_core::ops::docs::Hit>),
    /// Opens a page at a line of its text.
    OpenAt(String, usize),
    /// Scrolls to a block of the open page.
    Jump(usize),
    /// Shows or hides the open page's headings, and the pages of a folder.
    Fold,
    Shut(String),
    /// Moves a page into a folder, or out of its own.
    MoveTo(String, Option<String>),
    /// Makes a folder, with this page in it, and asks for its name.
    NewFolder(Option<String>),
    NameFolder(String),
    /// Takes all pages out of a folder.
    Unfold(String),
    /// A new page in a folder.
    NewIn(String),
    LinkPicked(String, Option<PathBuf>),
    FilePicked(String, Option<PathBuf>),
    /// A file dropped on the window.
    Dropped(PathBuf),
    /// Ctrl+V with a picture or files on the clipboard.
    PasteMedia(Paste),
    /// A media file was copied into `dir` for the page `title`; `spot` is where the typing was at the start.
    Imported { title: String, dir: PathBuf, spot: editor::Spot, result: Result<String, String> },
    Loaded(PathBuf, Loaded),
    Shaped(PathBuf, Option<Shape>),
    /// Opens an attachment: pictures and videos large in the app, the rest outside it.
    OpenFile(String),
    /// Opens an attachment in Windows' own app for it.
    Outside(String),
    CloseLarge,
    /// The large view goes to the next (`true`) or previous picture.
    Turn(bool),
    /// Fetches the picture that block `i`'s address leads to.
    FetchPicture(usize),
    Fetched { title: String, dir: PathBuf, url: String, result: Result<String, String> },
    /// Opens a web address in the browser.
    OpenLink(String),
    /// Selects a page's file in Explorer.
    Show(String),
    /// A link in a page was clicked.
    Go(editor::Goal),
    /// Shows only the rows of a table with these words, or sorts it by a column: up, down, and as written.
    TableFind(TableKey, String),
    TableSort(TableKey, usize),
    /// Asks which card or page block `i` should link to.
    AskMention(usize),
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

/// A page's menus know their block by its place, which an outside change moves.
pub(super) fn close_page_menu(menu: &mut Option<super::menus::Open>) {
    menu.take_if(|o| matches!(o.id, MenuId::Doc(_) | MenuId::Lang(_) | MenuId::Mention(_) | MenuId::Context(Target::Text { block: Some(_), .. } | Target::Block(_))));
}

/// `base`, or `base (2)`, `base (3)`… whichever no page uses yet (Windows names ignore case).
pub(super) fn free_name(pages: &[String], base: &str) -> String {
    let taken = |n: &str| pages.iter().any(|p| p.eq_ignore_ascii_case(n));
    let mut name = base.to_string();
    let mut n = 2;
    while taken(&name) {
        name = format!("{base} ({n})");
        n += 1;
    }
    name
}

/// Windows' own window to choose a file or folder, starting at `from`.
pub(super) fn pick_path(folder: bool, from: Option<PathBuf>, then: impl Fn(Option<PathBuf>) -> Message + Send + 'static) -> Task<Message> {
    let mut d = rfd::AsyncFileDialog::new().set_title(if folder { "Choose a folder" } else { "Choose a file" });
    if let Some(from) = from {
        d = d.set_directory(from);
    }
    Task::perform(async move { if folder { d.pick_folder().await } else { d.pick_file().await } }, move |f| then(f.map(|f| f.path().to_path_buf())))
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
        self.follow_doc();
        let (Some(ctx), Some(open)) = (&self.ctx, &mut self.docs.open) else { return };
        let dirty = open.dirty_at.is_some();
        if !self.docs.pages.contains(&open.title) {
            if !dirty {
                self.docs.open = None;
                close_page_menu(&mut self.menu);
            }
            return;
        }
        if open.id.is_some() {
            return self.join_doc();
        }
        if let Ok(disk) = read_doc(&ctx.docs_dir, &open.title)
            && disk != open.saved_text
        {
            if dirty {
                open.conflict = Some(disk);
            } else {
                *open = editor::Editor::load(&open.title, &disk);
                close_page_menu(&mut self.menu);
            }
        }
    }

    /// On a shared board: what others did to the open page comes in beside what's being typed. Only where both changed
    /// the same block, the bar asks.
    fn join_doc(&mut self) {
        let (Some(ctx), Some(open)) = (&self.ctx, &mut self.docs.open) else { return };
        let Ok(now) = read_doc(&ctx.docs_dir, &open.title) else { return };
        if now == open.saved_text && open.conflict.is_none() {
            return;
        }
        let typed = if open.dirty_at.is_some() { markdown::serialize(&open.page) } else { open.saved_text.clone() };
        let joined = merge_text(&open.saved_text, &typed, &now);
        if !joined.clashes.is_empty() {
            open.conflict = Some(now);
            return;
        }
        open.conflict = None;
        if joined.text == now {
            open.dirty_at = None;
        }
        open.saved_text = now;
        if open.take(&joined.text) {
            close_page_menu(&mut self.menu);
        }
    }

    /// Writes `text` as the open page without a toast (the activity log still records it, for undo).
    /// On failure nothing on screen changes: the typing stays and is tried again a little later.
    fn save_doc(&mut self, title: &str, text: String) -> bool {
        let Some(id) = self.current.clone() else { return false };
        let op = Op::WriteDoc { title: title.into(), text: Some(text.clone()) };
        let result = match (&self.ctx, self.docs.open.as_ref().filter(|e| e.title == title && e.id.is_some())) {
            (Some(ctx), Some(open)) => self.store.execute_seen(&id, op, Seen { ctx, page: Some(&open.saved_text) }),
            _ => self.store.execute(&id, op),
        };
        match result {
            Ok(_) => {
                let page = self.store.page_id(&id, title);
                // On a shared board, what others did a moment ago may have come in with it.
                let now = page.as_ref().and_then(|_| read_doc(&self.ctx.as_ref()?.docs_dir, title).ok());
                if let Some(open) = self.docs.open.as_mut().filter(|e| e.title == title) {
                    if let Some(now) = now.as_ref().filter(|n| **n != text)
                        && open.take(now)
                    {
                        close_page_menu(&mut self.menu);
                    }
                    // Before the reload, so it doesn't take our own write for an outside change.
                    open.saved_text = now.unwrap_or(text);
                    (open.id, open.dirty_at, open.refused) = (page, None, None);
                }
                self.reload();
                true
            }
            Err(e) => {
                if let Some(open) = self.docs.open.as_mut().filter(|e| e.title == title) {
                    if matches!(e, StoreError::Refused(_) | StoreError::ReadOnly(_)) {
                        // Trying again changes nothing until something else is typed.
                        let asked = open.refused.is_some_and(|r| Some(r.0) == open.dirty_at && r.1);
                        open.refused = open.dirty_at.map(|at| (at, asked));
                    } else {
                        open.dirty_at = Some(Instant::now() + Duration::from_secs(2));
                    }
                }
                self.error(e);
                false
            }
        }
    }

    /// Saves unsaved typing now. `false` while typing is still unsaved: the write failed, or the
    /// page changed on disk since it was loaded (that raises the conflict bar instead of writing).
    pub(super) fn flush_doc(&mut self) -> bool {
        self.follow_doc();
        if self.docs.open.as_ref().is_some_and(|e| e.id.is_some() && e.dirty_at.is_some()) {
            self.join_doc();
        }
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

    /// The page with this name, in the spelling of the list. Its name without the folder will do if it's the only one.
    pub(super) fn page_named(&self, title: &str) -> Option<&str> {
        find(&self.docs.pages, title)
    }

    /// How a page names a card: its title and where it is.
    pub(super) fn card_words(&self, id: &str) -> Option<String> {
        let ctx = self.ctx.as_ref()?;
        let (title, place) = match ctx.board.find_card(id) {
            Some((c, k)) => (&ctx.board.columns[c].cards[k].title, ctx.board.columns[c].name.as_str()),
            None => (&ctx.archive.iter().find(|a| a.card.id == id)?.card.title, "archived"),
        };
        Some(markdown::link_label(&format!("{title} · {place}")))
    }

    /// Links to cards say what the card is called and where it is now.
    pub(super) fn name_cards(&mut self) {
        let Some(mut open) = self.docs.open.take() else { return };
        open.name_cards(|id| self.card_words(id));
        self.docs.open = Some(open);
    }

    /// Saves the open page; `false` (with a toast) when its typing is still unsaved.
    fn settle_doc(&mut self) -> bool {
        let ok = self.flush_doc();
        if let Some(open) = self.docs.open.as_ref().filter(|e| !ok && e.conflict.is_some()) {
            let who = if open.id.is_some() { "Someone" } else { "The AI" };
            self.error(format!("{who} changed this page: pick a version in the bar first"));
        }
        ok
    }

    /// Saves before leaving the open page; `false` (with a toast) when that would drop typing. Typing that can't be
    /// saved as it is holds the page open once.
    pub(super) fn leave_doc(&mut self) -> bool {
        if self.settle_doc() {
            return true;
        }
        let Some(open) = &mut self.docs.open else { return true };
        let Some((at, asked)) = &mut open.refused else { return false };
        if open.conflict.is_some() || Some(*at) != open.dirty_at {
            return false;
        }
        if std::mem::replace(asked, true) {
            let title = open.title.clone();
            self.docs.open = None;
            if self.docs.pages.contains(&title) {
                self.open_doc(&title);
            }
            return true;
        }
        self.error("Leave this page once more to drop what you typed");
        false
    }

    fn autosave(&self) -> Duration {
        let seen = self.docs.open.as_ref().is_some_and(|e| e.id.is_some() && !self.at_page(&e.title).is_empty());
        if seen { AUTOSAVE_SEEN } else { AUTOSAVE }
    }

    /// Between two looks at whether typing has paused. `None`: nothing is unsaved.
    pub(super) fn docs_step(&self) -> Option<Duration> {
        self.docs.open.as_ref()?.dirty_at?;
        Some(if self.autosave() == AUTOSAVE { AUTOSAVE } else { AUTOSAVE_SEEN / 2 })
    }

    /// Autosave once typing has paused.
    pub(super) fn docs_tick(&mut self, now: Instant) {
        if self.docs.open.as_ref().is_some_and(|e| e.conflict.is_none() && e.refused.is_none_or(|r| Some(r.0) != e.dirty_at) && e.dirty_at.is_some_and(|t| now.saturating_duration_since(t) >= self.autosave())) {
            self.flush_doc();
        }
    }

    fn open_doc(&mut self, title: &str) {
        let Some(ctx) = &self.ctx else { return };
        self.docs.media.clear();
        match read_doc(&ctx.docs_dir, title) {
            Ok(text) => {
                let id = self.current.as_ref().and_then(|b| self.store.page_id(b, title));
                let mut open = editor::Editor::load(title, &text);
                (open.id, open.project) = (id, self.project());
                self.docs.open = Some(open);
            }
            Err(e) => self.error(e),
        }
    }

    /// Starts loading what the open page shows and doesn't have yet.
    pub(super) fn load_media(&mut self) -> Task<Message> {
        let (BoardTab::Docs, Some(ctx)) = (self.tab, &self.ctx) else { return Task::none() };
        let mut tasks = Vec::new();
        let large = self.docs.large.as_ref().map(|f| markdown::Block::new(Kind::Embed, f.as_str()));
        for b in self.docs.open.iter().flat_map(|e| &e.page.blocks).chain(&large) {
            let (path, load): (PathBuf, fn(&Path) -> Loaded) = match b.kind {
                Kind::Embed => match embed_file(&b.text) {
                    Some(f) if self.docs.has_file(f) => (files_dir(&ctx.docs_dir).join(f), media::load),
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
        let (BoardTab::Docs, Some(ctx)) = (self.tab, &self.ctx) else { return false };
        let dir = files_dir(&ctx.docs_dir);
        if self.large().is_some_and(|f| dir.join(f) == path) {
            return true;
        }
        self.docs.open.iter().flat_map(|e| &e.page.blocks).any(|b| b.kind == Kind::Embed && embed_file(&b.text).is_some_and(|f| self.docs.has_file(f) && dir.join(f) == path))
    }

    pub(super) fn stop_stale_audio(&mut self) {
        if self.docs.audio.as_ref().is_some_and(|a| a.ended() || !self.keeps_playing(&a.path)) {
            self.docs.audio = None;
        }
        if let Some(v) = &self.docs.video {
            let (broken, keeps) = (v.now().error, self.keeps_playing(&v.path));
            if let Some(e) = broken {
                let name = v.path.file_name().unwrap_or_default().to_string_lossy().into_owned();
                self.docs.video = None;
                self.error(format!("Couldn't play “{name}”: {e}"));
            } else if !keeps {
                self.docs.video = None;
            }
        }
    }

    /// What the large view shows now, if it's on screen.
    pub(super) fn large(&self) -> Option<&str> {
        self.docs.large.as_deref().filter(|f| self.tab == BoardTab::Docs && self.ctx.is_some() && self.docs.has_file(f))
    }

    /// What the large view goes through: the page's pictures and videos, or else all of the board's.
    pub(super) fn large_set(&self) -> Vec<&str> {
        let seen = |f: &&str| matches!(media_kind(f), Some(MediaKind::Image | MediaKind::Video)) && self.docs.has_file(f);
        let page: Vec<&str> = self.docs.open.iter().flat_map(|e| &e.page.blocks).filter(|b| b.kind == Kind::Embed).filter_map(|b| embed_file(&b.text)).filter(seen).collect();
        if self.docs.large.as_deref().is_some_and(|l| page.contains(&l)) { page } else { self.docs.files.iter().map(String::as_str).filter(seen).collect() }
    }

    /// Fetches the picture at block `i`'s address in the background; the address stays until it's there.
    fn fetch_picture(&self, i: usize) -> Task<Message> {
        let (Some(ctx), Some(open)) = (&self.ctx, &self.docs.open) else { return Task::none() };
        let Some(url) = open.page.blocks.get(i).map(|b| b.text.trim().to_string()).filter(|u| is_web(u)) else { return Task::none() };
        let (title, dir) = (open.title.clone(), files_dir(&ctx.docs_dir));
        let (from, to) = (url.clone(), dir.clone());
        Task::perform(blocking(move || media::fetch_picture(&from, &to)), move |r| {
            msg(Msg::Fetched { title: title.clone(), dir: dir.clone(), url: url.clone(), result: r.unwrap_or_else(|| Err("That picture is damaged".into())) })
        })
    }

    /// Starts a clip in place of the one that's playing. If it can't, that one plays on.
    fn play(&mut self, path: &Path, at: Duration, paused: bool) {
        if media_kind(&path.to_string_lossy()) == Some(MediaKind::Video) {
            self.docs.audio = None;
            self.docs.video = Some(video::Video::start(path, at, paused));
            return;
        }
        match audio::Playing::start(path, at, paused) {
            Ok(clip) => {
                self.docs.video = None;
                self.docs.audio = Some(clip);
            }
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
        if path.is_dir() {
            return self.link_path(&path);
        }
        if media_kind(&path.to_string_lossy()).is_some() {
            return self.import(move |dir| media::import(&path, dir));
        }
        self.add_code_file(&path);
        Task::none()
    }

    /// Whether the open list covers part of the page, as there's no room beside it.
    pub(super) fn list_over_page(&self) -> bool {
        self.docs.list_open && !crate::widgets::aside::beside(self.main_width())
    }

    /// Puts a link to a file or folder where the typing is, or on a line of its own.
    fn link_path(&mut self, path: &Path) -> Task<Message> {
        let link = linked::link_to(path, self.project().as_deref());
        let Some(open) = &mut self.docs.open else { return Task::none() };
        let at = open.line_to_type_on();
        let words = markdown::link_label(&linked::name(&link));
        let words = if words.is_empty() { "link".into() } else { words };
        let m = editor::Msg::Mention(at, markdown::Style::Link(link), words);
        open.update(m).map_or_else(Task::none, |i| iced::widget::operation::focus(editor::block_id(i)))
    }

    /// Opens the file or folder a link names.
    pub(super) fn open_linked(&mut self, link: &str) {
        let path = linked::path_of(link, self.project().as_deref());
        // `[x](Other%20page.md)`, as AIs write it, is the page of that name.
        if !path.as_ref().is_ok_and(|p| p.exists()) && let Some(p) = linked::name(link).strip_suffix(".md").and_then(|p| self.page_named(p)).map(String::from) {
            let _ = self.docs_msg(Msg::Open(p));
            return;
        }
        if let Err(e) = path.and_then(|p| linked::open(&p)) {
            self.error(e);
        }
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

    /// A card, page, branch or commit opens at a click; an address or file needs Ctrl, so its words can be clicked into.
    fn opens_at_click(&self, g: &editor::Goal) -> bool {
        match g {
            editor::Goal::Web(_) | editor::Goal::File(_) => self.ctrl,
            editor::Goal::Code(c) => self.ctrl || crate::git::is_hash(c) || self.branch_named(c).is_some(),
            _ => true,
        }
    }

    /// What a link leads to, with an icon: a page by its name, a file by its whole path.
    pub(super) fn leads_to(&self, g: &editor::Goal) -> (&'static str, String) {
        use editor::Goal;
        let path = |link: &str| {
            let project = self.project();
            // Without the project's folder, what's written is all there is to tell.
            let at = crate::linked::path_of(link, Some(project.as_deref().unwrap_or(Path::new(""))));
            at.map_or_else(|e| e, |p| if project.is_none() && !p.has_root() { format!("{}  ·  Choose the project folder in Board settings to open it", p.display()) } else { p.display().to_string() })
        };
        match g {
            Goal::Page(p) => match self.page_named(p).or_else(|| self.page_named(p.split('#').next().unwrap_or_default())) {
                Some(t) => ("file-text", format!("Doc page: {t}")),
                None => ("file-x", format!("There's no doc page called “{p}”")),
            },
            Goal::Card(id) => ("sticky-note", self.card_words(id).map_or_else(|| "This card is gone".into(), |w| format!("Card: {w}"))),
            Goal::Web(u) => ("globe", u.clone()),
            Goal::File(link) => ("file-symlink", path(link)),
            Goal::Branch(b) => ("git-branch", format!("Git branch: {b}")),
            Goal::Commit(c) => ("git-commit-horizontal", format!("Git commit: {c}")),
            Goal::Code(words) => {
                if let Some(b) = self.branch_named(words) {
                    return ("git-branch", format!("Git branch: {b}"));
                }
                if crate::git::is_hash(words) {
                    return ("git-commit-horizontal", format!("Git commit: {words}"));
                }
                let (Some(folder), Some(repo), Ok(at)) = (self.project(), self.branches(), crate::linked::path_of(words, self.project().as_deref())) else { return ("file-symlink", path(words)) };
                // Outside the project it's written in full.
                let Ok(end) = at.strip_prefix(&folder) else { return ("file-symlink", at.display().to_string()) };
                match &repo.places(&end.to_string_lossy())[..] {
                    [] => ("file-question-mark", format!("Not in the project's git files: {}", at.display())),
                    [one] => ("file-symlink", folder.join(one.replace('/', "\\")).display().to_string()),
                    all => ("files", format!("{} files have this name: {}", all.len(), all.iter().take(3).copied().collect::<Vec<_>>().join(", "))),
                }
            }
        }
    }

    /// Gives pages other names, and folders their looks, in one step to undo. Links follow.
    fn move_pages(&mut self, mut moves: Vec<(String, String)>, looks: Vec<Op>) -> bool {
        moves.retain(|(from, to)| from != to);
        // Saved under the old name first; the rename then moves it.
        if moves.is_empty() && looks.is_empty() || !self.settle_doc() {
            return false;
        }
        // Held aside: the reload inside run_op would close a page whose old name is gone.
        let mut held = self.docs.open.take_if(|e| moves.iter().any(|m| m.0 == e.title));
        let mut ops: Vec<Op> = moves.into_iter().map(|(from, to)| Op::RenameDoc { from, to }).chain(looks).collect();
        // A shared board takes a page's change only by itself.
        if ops.len() > 1 && !self.shows_cloud() {
            ops = vec![Op::Batch { ops }];
        }
        let wanted = ops.len();
        let done: Vec<_> = ops.into_iter().map_while(|o| self.run_op(o)).collect();
        // The inverse names the page's new file (sanitized, maybe with a suffix).
        let (all, back) = (done.len() == wanted, done.into_iter().filter_map(|e| e.inverse).flat_map(|o| if let Op::Batch { ops } = o { ops } else { vec![o] }));
        if let Some(open) = &mut held
            && let Some(new) = { back }.find_map(|o| if let Op::RenameDoc { from, to } = o { (to == open.title).then_some(from) } else { None })
        {
            open.title = new;
        }
        if held.is_some() {
            self.docs.open = held;
            // The page may name itself, which the rename changed.
            self.refresh_docs();
        }
        all
    }

    pub(super) fn docs_msg(&mut self, m: Msg) -> Task<Message> {
        match m {
            // Also how a card's linked-doc icon gets here, from the Board tab.
            Msg::Open(title) => {
                let Some(title) = self.page_named(&title).map(String::from) else {
                    self.error(format!("There's no page called “{title}”"));
                    return Task::none();
                };
                if !self.leave_doc() {
                    return Task::none();
                }
                self.tab = BoardTab::Docs;
                self.menu = None;
                self.docs.list_open &= !self.list_over_page();
                self.open_doc(&title);
            }
            Msg::List(open) => {
                self.docs.list_open = open;
                self.docs.delete_ask = None;
            }
            Msg::New | Msg::NewIn(_) => {
                if !self.leave_doc() {
                    return Task::none();
                }
                let folder = if let Msg::NewIn(f) = m { Some(f) } else { None };
                let name = free_name(&self.docs.pages, &moved_to("Untitled", folder.as_deref()));
                if self.run_op(Op::WriteDoc { title: name.clone(), text: Some(String::new()) }).is_some() {
                    self.docs.list_open &= !self.list_over_page();
                    self.open_doc(&name);
                }
            }
            Msg::StartRename(title) => {
                self.docs.list_open = true;
                self.docs.naming = None;
                self.docs.rename = Some((title.clone(), title));
                return iced::widget::operation::focus(RENAME_ID);
            }
            Msg::RenameInput(v) => {
                if let Some(r) = self.docs.naming.as_mut().or(self.docs.rename.as_mut()) {
                    r.1 = v;
                }
            }
            Msg::CommitRename => {
                if let Some((from, typed)) = self.docs.naming.take() {
                    let Some(to) = folder_name(&typed).filter(|t| *t != from) else { return Task::none() };
                    let moves: Vec<_> = self.docs.inside(&from).map(|p| (p.clone(), moved_to(p, Some(&to)))).collect();
                    // Its look goes along, unless it joins a folder that has its own.
                    let look = self.doc_look(&folder_key(&from));
                    let mut looks = Vec::new();
                    if look != DocLook::default() {
                        looks.push(Op::SetDocLook { name: folder_key(&from), look: DocLook::default() });
                        if same_folder(&from, &to) || self.doc_look(&folder_key(&to)) == DocLook::default() {
                            looks.push(Op::SetDocLook { name: folder_key(&to), look });
                        }
                    }
                    if moves.is_empty() && looks.is_empty() || self.move_pages(moves, looks) {
                        self.docs.empty.iter_mut().filter(|f| same_folder(f, &from)).for_each(|f| *f = to.clone());
                        if let Some(shut) = self.current.as_ref().and_then(|b| self.prefs.shut.get_mut(b))
                            && shut.remove(&from.to_lowercase())
                        {
                            shut.insert(to.to_lowercase());
                            self.save_prefs();
                        }
                    }
                    return Task::none();
                }
                let Some((from, to)) = self.docs.rename.take() else { return Task::none() };
                if !to.trim().is_empty() {
                    self.move_pages(vec![(from, to)], vec![]);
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
            Msg::Go(editor::Goal::Page(p)) => {
                // `[[Page#Heading]]` opens the page.
                let title = if self.page_named(&p).is_none() { p.split('#').next().unwrap_or_default().to_string() } else { p };
                return self.docs_msg(Msg::Open(title));
            }
            Msg::Show(title) => {
                // What was typed just now belongs in the file too.
                if self.docs.open.as_ref().is_some_and(|e| e.title == title) && !self.settle_doc() {
                    return Task::none();
                }
                let Some(dir) = self.ctx.as_ref().map(|c| c.docs_dir.clone()) else { return Task::none() };
                // Explorer takes only whole paths with Windows' slashes.
                let at = std::path::absolute(kanban_core::ops::docs::doc_path(&dir, &title)).map_err(|e| e.to_string());
                if let Err(e) = at.and_then(|p| linked::show(&p)) {
                    self.error(e);
                }
            }
            Msg::TableFind(key, words) => self.docs.tables.entry(key).or_default().find = words,
            Msg::TableSort(key, col) => {
                let sort = &mut self.docs.tables.entry(key).or_default().sort;
                *sort = match *sort {
                    Some((c, false)) if c == col => Some((col, true)),
                    Some((c, true)) if c == col => None,
                    _ => Some((col, false)),
                };
            }
            Msg::Go(editor::Goal::File(link)) => self.open_linked(&link),
            Msg::Go(editor::Goal::Branch(b)) => return self.update(Message::Branches(super::branches::Msg::Look(crate::git::What::Branch(b)))),
            Msg::Go(editor::Goal::Commit(c)) => return self.update(Message::Branches(super::branches::Msg::Look(crate::git::What::Commit(c)))),
            Msg::Go(editor::Goal::Code(words)) => return self.update(Message::Branches(super::branches::Msg::Find(words))),
            Msg::AskFind => {
                self.docs.list_open = true;
                return iced::widget::operation::focus(FIND_ID);
            }
            Msg::Find(words) => {
                self.docs.look_for(words.clone());
                let Some(dir) = self.ctx.as_ref().map(|c| c.docs_dir.clone()).filter(|_| !words.trim().is_empty()) else { return Task::none() };
                // What's typed just now counts too.
                self.flush_doc();
                let of = words.clone();
                return Task::perform(blocking(move || kanban_core::ops::docs::search(&dir, &words).unwrap_or_default()), move |h| msg(Msg::Hits(of.clone(), h.unwrap_or_default())));
            }
            Msg::Hits(of, hits) => {
                // Typing went on meanwhile.
                if of == self.docs.find {
                    self.docs.hits = hits;
                }
            }
            Msg::OpenAt(title, line) => {
                if self.docs.open.as_ref().is_none_or(|e| e.title != title) {
                    let _ = self.docs_msg(Msg::Open(title.clone()));
                }
                if let Some(i) = self.docs.open.as_ref().filter(|e| e.title == title).and_then(|e| e.block_at(line)) {
                    return self.docs_msg(Msg::Jump(i));
                }
            }
            Msg::Jump(i) => {
                self.docs.jump = Some(i);
                self.docs.list_open &= !self.list_over_page();
                return super::card_editor::reveal(PAGE_ID, JUMP_ID, true);
            }
            Msg::Fold => self.docs.folded = !self.docs.folded,
            Msg::Shut(folder) => {
                let Some(board) = self.current.clone() else { return Task::none() };
                let all: Vec<String> = self.docs.folders().iter().map(|f| f.to_lowercase()).collect();
                let shut = self.prefs.shut.entry(board.clone()).or_default();
                if !shut.remove(&folder.to_lowercase()) {
                    shut.insert(folder.to_lowercase());
                }
                shut.retain(|f| all.contains(f));
                if shut.is_empty() {
                    self.prefs.shut.remove(&board);
                }
                self.save_prefs();
            }
            Msg::MoveTo(title, to) => {
                let name = moved_to(&title, to.as_deref());
                self.move_pages(vec![(title, name)], vec![]);
            }
            Msg::NewFolder(page) => {
                let name = free_name(&self.docs.folders(), "New folder");
                match page {
                    Some(title) => {
                        let to = moved_to(&title, Some(&name));
                        if !self.move_pages(vec![(title, to)], vec![]) {
                            return Task::none();
                        }
                    }
                    None => self.docs.empty.push(name.clone()),
                }
                return self.docs_msg(Msg::NameFolder(name));
            }
            Msg::NameFolder(name) => {
                self.docs.list_open = true;
                self.docs.rename = None;
                self.docs.naming = Some((name.clone(), name));
                return Task::batch([iced::widget::operation::focus(RENAME_ID), iced::widget::operation::select_all(RENAME_ID)]);
            }
            Msg::Unfold(name) => {
                self.docs.empty.retain(|f| !same_folder(f, &name));
                let moves = self.docs.inside(&name).map(|p| (p.clone(), moved_to(p, None))).collect();
                self.move_pages(moves, vec![]);
            }
            Msg::PickLink(folder) => {
                let Some(open) = &mut self.docs.open else { return Task::none() };
                open.clear_slash();
                let title = open.title.clone();
                return pick_path(folder, self.project(), move |p| msg(Msg::LinkPicked(title.clone(), p)));
            }
            Msg::LinkPicked(title, path) => {
                if let Some(path) = path.filter(|_| self.docs.open.as_ref().is_some_and(|e| e.title == title)) {
                    return self.link_path(&path);
                }
            }
            Msg::Go(editor::Goal::Web(url)) => return self.docs_msg(Msg::OpenLink(url)),
            Msg::Go(editor::Goal::Card(id)) => {
                if self.card(&id).is_some() {
                    return self.update(Message::OpenCard(id));
                }
                self.error("That card was archived or deleted");
            }
            Msg::AskMention(i) => {
                if let Some(open) = &mut self.docs.open {
                    open.clear_slash();
                    return self.open_menu(MenuId::Mention(i));
                }
            }
            Msg::Editor(m) => {
                let clicked = if let editor::Msg::Edit(i, Action::Click(_)) = &m { Some(*i) } else { None };
                let picture = match &m {
                    editor::Msg::Edit(i, Action::Edit(Edit::Paste(s))) if media::picture_address(s.trim()) => Some(*i),
                    _ => None,
                };
                let typed = if let editor::Msg::Edit(i, Action::Edit(Edit::Insert('['))) = &m { Some(*i) } else { None };
                let asks_link = matches!(m, editor::Msg::LinkAsk(_));
                let cell = matches!(m, editor::Msg::Cell(_, Some(_)) | editor::Msg::CellNext | editor::Msg::Row(true));
                let types = matches!(&m, editor::Msg::Edit(_, a) if a.is_edit()) || matches!(m, editor::Msg::Enter(_) | editor::Msg::Backspace(_));
                if types && self.shows_cloud() {
                    self.here.key();
                }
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
                    let goal = clicked.and_then(|i| open.link_here(i)).filter(|g| self.opens_at_click(g));
                    let Some(open) = &mut self.docs.open else { return Task::none() };
                    if let Some(goal) = goal {
                        return self.docs_msg(Msg::Go(goal));
                    }
                    // On a line of its own it becomes the picture.
                    if let Some(i) = picture.filter(|i| open.page.blocks.get(*i).is_some_and(|b| b.kind == Kind::Text && media::picture_address(b.text.trim()))) {
                        return self.fetch_picture(i);
                    }
                    if let Some(i) = typed.filter(|i| open.asks_mention(*i)) {
                        return self.open_menu(MenuId::Mention(i));
                    }
                    if cell {
                        return Task::batch([iced::widget::operation::focus(editor::CELL_ID), iced::widget::operation::move_cursor_to_end(editor::CELL_ID)]);
                    }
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
                    if open.id.is_some() {
                        // Only where both changed the same: what else they did comes in.
                        let joined = merge_text(&open.saved_text, &theirs, &markdown::serialize(&open.page));
                        open.take(&joined.text);
                    }
                    // Seen and overruled: mine is written over it (theirs stays in undo).
                    open.saved_text = theirs;
                }
                self.flush_doc();
            }
            Msg::ShowTheirs => {
                let Some(open) = &mut self.docs.open else { return Task::none() };
                let Some(theirs) = open.conflict.take() else { return Task::none() };
                let (title, mine, shared) = (open.title.clone(), markdown::serialize(&open.page), open.id.is_some());
                // Undo brings mine back, so it has to be saved first.
                if !self.save_doc(&title, mine) {
                    if let Some(open) = &mut self.docs.open {
                        open.conflict = Some(theirs);
                    }
                    return Task::none();
                }
                if shared {
                    // Saving joined them: theirs where both changed the same, and mine is kept in the notice.
                    return Task::none();
                }
                self.save_doc(&title, theirs.clone());
                self.docs.open = Some(editor::Editor::load(&title, &theirs));
            }
            Msg::Undo(redo) => {
                let Some(open) = &self.docs.open else { return Task::none() };
                let (focus, title) = (open.focus, open.title.clone());
                if !self.settle_doc() {
                    return Task::none();
                }
                let Some(board) = self.current.clone() else { return Task::none() };
                let found = if redo { self.store.last_redoable(&board, Author::User, None) } else { self.store.last_undoable(&board, Author::User, None) };
                // Only this page's own saves: a card move or another page is the board's Ctrl+Z.
                match found {
                    Ok(Some(e)) if e.op.page() == Some(&title) => self.undo_entry(board, e.id),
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
            Msg::OpenFile(name) if self.docs.has_file(&name) && matches!(media_kind(&name), Some(MediaKind::Image | MediaKind::Video)) => {
                self.docs.large = Some(name);
                self.menu = None;
                if let Some(open) = &mut self.docs.open {
                    open.focus = None;
                }
                // Nothing has this name, so whatever had the keyboard lets go of it.
                return iced::widget::operation::focus("nothing");
            }
            Msg::CloseLarge => self.docs.large = None,
            Msg::Turn(on) => {
                let set = self.large_set();
                if let Some(at) = set.iter().position(|f| Some(*f) == self.docs.large.as_deref()) {
                    let next = set[(at + if on { 1 } else { set.len() - 1 }) % set.len()].to_string();
                    self.docs.large = Some(next);
                }
            }
            Msg::FetchPicture(i) => return self.fetch_picture(i),
            Msg::Fetched { result: Err(e), .. } => self.error(e),
            Msg::Fetched { title, dir, url, result: Ok(name) } => {
                self.refresh_docs();
                let here = self.ctx.as_ref().is_some_and(|c| files_dir(&c.docs_dir) == dir);
                match self.docs.open.as_mut().filter(|e| here && e.title == title).and_then(|e| e.show_picture(&url, name)) {
                    Some(Some(i)) if self.docs.rename.is_none() => return iced::widget::operation::focus(editor::block_id(i)),
                    Some(_) => {}
                    None => self.error("The line with that address is gone; the picture is in Files"),
                }
            }
            Msg::OpenFile(name) | Msg::Outside(name) => {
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
                if let Some(v) = self.docs.video.take_if(|v| v.path.file_name().is_some_and(|f| f.eq_ignore_ascii_case(&name))) {
                    v.stop();
                }
                self.run_op(Op::RemoveFile { name });
            }
            Msg::Play(path) => match self.docs.audio.as_ref().filter(|a| a.path == path) {
                Some(clip) => clip.toggle(),
                None if let Some(v) = self.docs.video.as_ref().filter(|v| v.path == path) => v.toggle(),
                None => self.play(&path, Duration::ZERO, false),
            },
            Msg::Scrub(path, at) => self.docs.scrub = Some((path, at)),
            Msg::ScrubDone => {
                let Some((path, at)) = self.docs.scrub.take() else { return Task::none() };
                let total = self.docs.length(&path);
                let paused = self.docs.audio.as_ref().is_some_and(|a| a.path == path && a.paused());
                match self.docs.video.as_ref().filter(|v| v.path == path) {
                    Some(v) => v.seek(audio::seek_target(at, total)),
                    None => self.play(&path, audio::seek_target(at, total), paused),
                }
            }
            Msg::AudioTick => {}
            Msg::OpenLink(url) => {
                if !is_web(&url) {
                    self.error("That isn't a web address");
                } else if let Err(e) = media::open(url.as_ref()) {
                    self.error(e);
                }
            }
            Msg::AskDelete(title) => {
                self.docs.list_open = true;
                self.docs.delete_ask = Some(title);
            }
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

    /// Clicks in the middle of these words of the open page's first line.
    fn click_line(app: &mut crate::app::App) {
        let messages: Vec<_> = {
            let mut ui = iced_test::Simulator::with_size(iced::Settings { default_font: iced::Font::with_name("Segoe UI"), ..Default::default() }, app.size, app.view());
            let b = ui.find(iced::widget::Id::from(editor::block_id(0))).unwrap().bounds();
            // A little into the line, where the link is.
            ui.point_at(iced::Point::new(b.x + 30.0, b.center_y()));
            let _ = ui.simulate(iced_test::simulator::click());
            ui.into_messages().collect()
        };
        for m in messages {
            let _ = app.update(m);
        }
    }

    #[test]
    fn a_pasted_picture_address_becomes_the_picture() {
        let url = "https://example.com/cat.png";
        let (_d, mut app) = open_page("");
        let _ = paste(&mut app, 0, url);
        assert_eq!(app.docs.open.as_ref().unwrap().page.blocks[0].text, url, "shown as it is until it's there");
        put_file(&app, "cat.png", b"x");
        let dir = attachments(&app);
        let fetched = |result| Message::Docs(Msg::Fetched { title: "A".into(), dir: dir.clone(), url: url.into(), result });
        let _ = app.update(fetched(Err("no".into())));
        assert_eq!(last_toast(&app), "no");
        let _ = app.update(fetched(Ok("cat.png".into())));
        let _ = app.update(Message::Tick(Instant::now() + Duration::from_secs(1)));
        assert!(file(&app, "A").starts_with("![[cat.png]]"), "{}", file(&app, "A"));
        assert_eq!(app.docs.open.as_ref().unwrap().focus, Some(1), "typing goes on below");
        // Its line is gone by now.
        let _ = app.update(fetched(Ok("cat.png".into())));
        assert!(last_toast(&app).contains("in Files"));
        // Any other address can be shown as one on request.
        let _ = paste(&mut app, 1, "https://example.com/login?token=1");
        assert!(app.menu_groups(&MenuId::Context(Target::Block(1))).remove(0).strips.iter().any(|s| s.label == "Show as a picture"));
    }

    /// Other addresses aren't fetched: it could use up a one-time link.
    #[test]
    fn only_picture_addresses_on_their_own_line_are_fetched() {
        for (text, pasted, fetches) in [("", "https://example.com/cat.png", true), ("", "https://example.com/login?token=1", false), ("see ", "https://example.com/cat.png", false)] {
            let (_d, mut app) = open_page(text);
            assert_eq!(paste(&mut app, 0, pasted).units() > 0, fetches, "{text}{pasted}");
        }
    }

    fn paste(app: &mut crate::app::App, i: usize, s: &str) -> Task<Message> {
        app.update(Message::Docs(Msg::Editor(E::Edit(i, Action::Edit(Edit::Paste(std::sync::Arc::new(s.to_string())))))))
    }

    #[test]
    fn pictures_open_large_and_take_turns() {
        use iced::keyboard::{Key, Modifiers, key::Named};
        let (_d, mut app) = open_page("![[a.png]]\n\nwords\n\n![[b.mp4]]\n");
        for f in ["a.png", "b.mp4", "c.png"] {
            put_file(&app, f, b"x");
        }
        app.refresh_docs();
        app.docs.open.as_mut().unwrap().focus = Some(1);
        let press = |app: &mut crate::app::App, k| drop(app.update(Message::RawKey(Key::Named(k), Modifiers::empty())));
        let _ = app.update(Message::Docs(Msg::OpenFile("a.png".into())));
        assert_eq!((app.large(), app.docs.open.as_ref().unwrap().focus), (Some("a.png"), None));
        let mut seen = vec![];
        for k in [Named::ArrowRight, Named::ArrowRight, Named::ArrowLeft] {
            press(&mut app, k);
            seen.push(app.large().unwrap().to_string());
            let _ = app.view();
        }
        assert_eq!(seen, ["b.mp4", "a.png", "b.mp4"], "only the page's own");
        press(&mut app, Named::Escape);
        assert!(app.large().is_none());
        // One that isn't on the page goes through all of the board's.
        let _ = app.update(Message::Docs(Msg::OpenFile("c.png".into())));
        assert!(matches!(app.docs.media.get(&attachments(&app).join("c.png")), Some(None)), "loading");
        press(&mut app, Named::ArrowRight);
        assert_eq!(app.large(), Some("a.png"));
        std::fs::remove_file(attachments(&app).join("a.png")).unwrap();
        app.refresh_docs();
        assert!(app.large().is_none());
    }

    /// A real video, from the page to its large view: VIDEO_DIR holds an a.mp4.
    #[test]
    #[ignore = "plays a video"]
    fn a_real_video_plays_through_the_app() {
        let (_d, mut app) = open_page("![[a.mp4]]\n");
        let path = attachments(&app).join("a.mp4");
        std::fs::create_dir_all(attachments(&app)).unwrap();
        std::fs::copy(Path::new(&std::env::var("VIDEO_DIR").unwrap()).join("a.mp4"), &path).unwrap();
        app.refresh_docs();
        let first = media::load(&path);
        assert!(matches!(first, Loaded::Film(_, Some(_))));
        let _ = app.update(Message::Docs(Msg::Loaded(path.clone(), first)));
        let wait = |app: &mut crate::app::App, ms| {
            std::thread::sleep(Duration::from_millis(ms));
            let _ = app.update(Message::Docs(Msg::AudioTick));
            let _ = app.view();
            app.docs.video.as_ref().unwrap().now()
        };
        let _ = app.update(Message::Docs(Msg::Play(path.clone())));
        let a = wait(&mut app, 1000);
        assert!(a.frame.is_some() && !a.paused && a.at > Duration::ZERO, "{:?}", a.at);
        // It goes on when shown large.
        let _ = app.update(Message::Docs(Msg::OpenFile("a.mp4".into())));
        let b = wait(&mut app, 300);
        assert!(b.at > a.at);
        let _ = app.update(Message::Docs(Msg::Play(path.clone())));
        let c = wait(&mut app, 300);
        assert!(c.paused);
        let _ = app.update(Message::Docs(Msg::Scrub(path.clone(), 0.5)));
        let _ = app.update(Message::Docs(Msg::ScrubDone));
        let d = wait(&mut app, 500);
        assert!(d.paused && d.at.abs_diff(Duration::from_millis(500)) < Duration::from_millis(150), "{:?}", d.at);
        // Deleted while open: the file is let go first.
        let _ = app.update(Message::Docs(Msg::RemoveFile("a.mp4".into())));
        assert!(!path.exists() && app.docs.video.is_none() && app.large().is_none());
    }

    #[test]
    fn a_video_stops_when_its_page_is_left() {
        let (_d, mut app) = open_page("![[a.mp4]]\n");
        put_file(&app, "a.mp4", b"x");
        app.refresh_docs();
        let path = attachments(&app).join("a.mp4");
        app.docs.video = Some(video::Video::start(&path, Duration::ZERO, true));
        assert!(app.keeps_playing(&path));
        let _ = app.update(Message::Tab(BoardTab::Board));
        assert!(app.docs.video.is_none());
    }

    #[test]
    fn links_in_a_page_open() {
        let (_d, mut app) = open_page("[[b|the other page]]\n");
        app.size = iced::Size::new(1280.0, 800.0);
        write(&mut app, "B", "two\n");
        click_line(&mut app);
        assert_eq!(app.docs.open.as_ref().unwrap().title, "B");

        let id = crate::app::tests::add_card(&mut app, 0, "Fix the [old] login");
        let column = crate::app::tests::board(&app).columns[0].name.clone();
        write(&mut app, "C", &format!("[old words](card:{id}) and more\n"));
        let _ = app.update(Message::Docs(Msg::Open("C".into())));
        let words = format!("Fix the (old) login · {column}");
        assert_eq!(app.docs.open.as_ref().unwrap().page.blocks[0].text, format!("{words} and more"));
        assert!(app.docs.open.as_ref().unwrap().dirty_at.is_none(), "only shown, not saved");
        click_line(&mut app);
        assert!(matches!(&app.modal, Modal::CardEditor(s) if s.card.id == id));
        let _ = app.update(Message::CloseModal);
        app.docs.open.as_mut().unwrap().focus = None;
        let _ = app.update(Message::ArchiveCard(id.clone()));
        assert_eq!(app.docs.open.as_ref().unwrap().page.blocks[0].text, "Fix the (old) login · archived and more");
        click_line(&mut app);
        assert!(matches!(app.modal, Modal::None) && last_toast(&app).contains("archived"));

        // An address is opened only with Ctrl, and only the web.
        write(&mut app, "D", "https://example.com/a/b/c\n");
        let _ = app.update(Message::Docs(Msg::Open("D".into())));
        let n = app.toasts.items.len();
        click_line(&mut app);
        assert_eq!(app.docs.open.as_ref().unwrap().link_here(0), Some(editor::Goal::Web("https://example.com/a/b/c".into())));
        assert_eq!(app.toasts.items.len(), n);
        let _ = app.update(Message::Docs(Msg::Go(editor::Goal::Web("file:///c:/windows/notepad.exe".into()))));
        assert_eq!(last_toast(&app), "That isn't a web address");
        let _ = app.update(Message::Docs(Msg::Go(editor::Goal::Page("b#Part".into()))));
        assert_eq!(app.docs.open.as_ref().unwrap().title, "B");
        let _ = app.update(Message::Docs(Msg::Go(editor::Goal::Page("Nope".into()))));
        assert_eq!(last_toast(&app), "There's no page called “Nope”");
    }

    #[test]
    fn two_brackets_offer_cards_and_pages() {
        use crate::app::menus::Msg as Menu;
        use crate::widgets::popup::Press;
        let (_d, mut app) = open_page("see\n");
        write(&mut app, "Plan", "x\n");
        let id = crate::app::tests::add_card(&mut app, 0, "Login");
        let column = crate::app::tests::board(&app).columns[0].name.clone();
        for (typed, query) in [(" [[", "plan"), ("[[", "login")] {
            type_into(&mut app, "A", typed);
            assert!(app.menu_open(&MenuId::Mention(0)));
            let _ = app.view();
            let _ = app.update(Message::Menu(Menu::Query(query.into())));
            let _ = app.update(Message::Menu(Menu::Key(Press::Enter)));
            assert!(app.menu.is_none());
        }
        type_into(&mut app, "A", "!");
        let _ = app.update(Message::Tick(Instant::now() + Duration::from_secs(1)));
        assert_eq!(file(&app, "A"), format!("see [[Plan]] [Login · {column}](card:{id}) !\n"));
        // From the `/` menu, and left without a pick.
        let _ = app.update(Message::Docs(Msg::Editor(E::Enter(0))));
        let _ = app.update(Message::Docs(Msg::Editor(E::Edit(1, Action::Edit(Edit::Insert('/'))))));
        let strip = app.menu_groups(&app.menu.as_ref().unwrap().id.clone()).remove(0).strips.into_iter().find(|s| s.label == "Card or page").unwrap();
        let _ = app.update(strip.press.unwrap());
        assert!(app.menu_open(&MenuId::Mention(1)));
        assert_eq!(app.docs.open.as_ref().unwrap().page.blocks[1].text, "");
        assert!(app.update(Message::Key(crate::app::keys::Action::Escape)).units() > 0, "typing goes on");
        assert!(app.menu.is_none());
        // Brackets in code are code.
        write(&mut app, "Code", "```bash\nif [\n```\n");
        type_into(&mut app, "Code", "[");
        assert!(app.menu.is_none());
    }

    #[test]
    fn a_renamed_page_that_names_itself_has_no_conflict() {
        let (_d, mut app) = open_page("[[A]]\n");
        let _ = app.update(Message::Docs(Msg::StartRename("A".into())));
        let _ = app.update(Message::Docs(Msg::RenameInput("Z".into())));
        let _ = app.update(Message::Docs(Msg::CommitRename));
        assert_eq!(app.docs.open.as_ref().unwrap().page.blocks[0].text, "Z");
        type_into(&mut app, "Z", "!");
        let _ = app.update(Message::Tick(Instant::now() + Duration::from_secs(1)));
        assert!(app.docs.open.as_ref().unwrap().conflict.is_none());
        assert_eq!(file(&app, "Z"), "[[Z]]!\n");
    }

    #[test]
    fn a_page_lists_the_cards_that_link_to_it() {
        let (_d, mut app) = open_page("x\n");
        app.size = iced::Size::new(1280.0, 800.0);
        let id = crate::app::tests::add_card(&mut app, 0, "Login");
        let patch = kanban_core::ops::CardPatch { links: Some(vec!["a".into()]), ..Default::default() };
        app.run_op(Op::UpdateCard { card_id: id.clone(), patch }).unwrap();
        let messages: Vec<_> = {
            let mut ui = iced_test::Simulator::with_size(iced::Settings::default(), app.size, app.view());
            ui.click("Login").unwrap();
            ui.into_messages().collect()
        };
        for m in messages {
            let _ = app.update(m);
        }
        assert!(matches!(&app.modal, Modal::CardEditor(s) if s.card.id == id));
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
        assert!(matches!(app.docs.media.get(&pic), Some(None)) && app.docs.media.len() == 2);
        assert_eq!(app.load_media().units(), 0, "each file is loaded once");
        let _ = app.update(Message::Docs(Msg::Loaded(pic.clone(), Loaded::Clip(None))));
        assert!(matches!(app.docs.media.get(&pic), Some(Some(_))));
        std::fs::remove_file(&pic).unwrap();
        std::fs::remove_file(attachments(&app).join("v.mp4")).unwrap();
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
        let _ = app.update(Message::Docs(Msg::OpenLink("file:///c:/windows/notepad.exe".into())));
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
        assert!(app.docs.list_open && see(&app).find("New page").is_ok(), "the list stays");
        assert_eq!(app.docs.lit.map(|l| l.target()), Some(1.0));
        act(&mut app, |ui| drop(ui.click("One").unwrap()));
        let _ = app.update(Message::Tab(BoardTab::Board));
        let _ = app.update(Message::Tab(BoardTab::Docs));
        assert!(app.docs.list_open && app.docs.open.as_ref().is_some_and(|e| e.title == "One"));
        // Where it would cover the page, picking one slides it back.
        app.size = iced::Size::new(480.0, 400.0);
        act(&mut app, |ui| drop(ui.click("Two").unwrap()));
        assert!(!app.docs.list_open && see(&app).find("New page").is_err());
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
    fn what_is_kept_as_written_reads_well_and_can_be_edited() {
        use iced::widget::text_editor::{Action, Edit, Motion};
        let (_d, mut app) = test_app();
        let md = "Hi\n\n### Small\n\n| Name | Note |\n|---|---|\n| a **b** | `c` |\n\n- [ ] Buy seeds\n- [x] Dig\n";
        write(&mut app, "P", md);
        let _ = app.update(Message::Docs(Msg::Open("P".into())));
        drop(see(&app));
        // Only the ticked line changes.
        press(&mut app, editor::Msg::Tick(3, 0));
        assert!(app.flush_doc());
        assert_eq!(file(&app, "P"), md.replace("[ ]", "[x]"));
        // The table's Markdown, in place: nothing typed there turns into something else.
        press(&mut app, editor::Msg::Raw(2));
        press(&mut app, editor::Msg::Edit(2, Action::Move(Motion::DocumentEnd)));
        press(&mut app, editor::Msg::Enter(2));
        for c in "| **x** | 1 |".chars() {
            press(&mut app, editor::Msg::Edit(2, Action::Edit(Edit::Insert(c))));
        }
        assert!(app.docs.open.as_ref().unwrap().raw(2));
        assert!(app.flush_doc());
        assert!(file(&app, "P").contains("| a **b** | `c` |\n| **x** | 1 |\n\n- [x]"), "{}", file(&app, "P"));
        // Going on elsewhere draws it again, and so does Escape.
        press(&mut app, editor::Msg::Edit(0, Action::Move(Motion::DocumentEnd)));
        assert!(!app.docs.open.as_ref().unwrap().raw(2));
        press(&mut app, editor::Msg::Raw(2));
        let _ = app.update(Message::Key(crate::app::keys::Action::Escape));
        assert!(!app.docs.open.as_ref().unwrap().raw(2));
        // Emptied, it's a line to type on.
        press(&mut app, editor::Msg::Raw(1));
        press(&mut app, editor::Msg::Edit(1, Action::SelectAll));
        press(&mut app, editor::Msg::Edit(1, Action::Edit(Edit::Delete)));
        press(&mut app, editor::Msg::Raw(1));
        assert_eq!(app.docs.open.as_ref().unwrap().page.blocks[1].kind, Kind::Text);
        // Windows line ends stay whole.
        write(&mut app, "W", "- [ ] a\r\n- [ ] b\r\n");
        let _ = app.update(Message::Docs(Msg::Open("W".into())));
        press(&mut app, editor::Msg::Tick(1, 0));
        assert!(app.flush_doc());
        assert_eq!(file(&app, "W"), "- [ ] a\r\n- [x] b\r\n");
        // What's typed under them is a paragraph of its own.
        press(&mut app, editor::Msg::Edit(2, Action::Edit(Edit::Insert('z'))));
        assert!(app.flush_doc());
        assert_eq!(file(&app, "W"), "- [ ] a\r\n- [x] b\r\n\r\nz\r\n");
    }

    #[test]
    fn a_link_says_what_it_leads_to() {
        use editor::Goal;
        let (d, mut app) = test_app();
        write(&mut app, "Work log", "x");
        app.refresh_docs();
        assert!(app.leads_to(&Goal::Code("src/a.rs:3".into())).1.starts_with("src\\a.rs  ·  Choose"));
        let _ = app.update(Message::Branches(super::super::branches::Msg::Chosen(app.current.clone().unwrap(), Some(d.path().into()))));
        let repo = crate::git::Repo { files: vec!["crates/mcp/src/guard.rs".into(), "a/lib.rs".into(), "b/lib.rs".into()], ..Default::default() };
        let _ = app.update(Message::Branches(super::super::branches::Msg::Read(d.path().into(), Ok(repo))));
        let whole = |p: &str| d.path().join(p).display().to_string();
        for (goal, words) in [
            (Goal::Page("work log#Part".into()), "Doc page: Work log".to_string()),
            (Goal::Page("Nope".into()), "There's no doc page called “Nope”".into()),
            (Goal::File("src/a%20b.rs#L3".into()), whole("src\\a b.rs")),
            (Goal::Code("mcp/src/guard.rs:104".into()), whole("crates\\mcp\\src\\guard.rs")),
            (Goal::Code("lib.rs".into()), "2 files have this name: a/lib.rs, b/lib.rs".into()),
            (Goal::Code("6b83fef".into()), "Git commit: 6b83fef".into()),
        ] {
            let (icon, said) = app.leads_to(&goal);
            assert_eq!(said, words);
            assert!(crate::icons::builtin(icon).is_some(), "{icon}");
        }
        for icon in ["sticky-note", "globe", "git-branch", "file-question-mark"] {
            assert!(crate::icons::builtin(icon).is_some(), "{icon}");
        }
    }

    #[test]
    fn a_table_is_typed_in_cell_by_cell() {
        use kanban_core::parts::Cell;
        let (_d, mut app) = test_app();
        let md = "| ID | Note |\n|---|---|\n| 1 | a |\n| 2 | b |\n";
        write(&mut app, "P", md);
        let _ = app.update(Message::Docs(Msg::Open("P".into())));
        // Somewhere on the page, a click is on the last cell of the first row.
        let (w, h) = (app.size.width, app.size.height);
        let hit = (0..(h as u32 / 8)).flat_map(|y| (4..10).map(move |x| iced::Point::new(w * x as f32 / 10.0, y as f32 * 8.0))).find(|p| {
            let mut ui = see(&app);
            ui.point_at(*p);
            let _ = ui.simulate(iced_test::simulator::click());
            ui.into_messages().any(|m| matches!(m, Message::Docs(Msg::Editor(editor::Msg::Cell(0, Some(c)))) if (c.line, c.col) == (2, 1)))
        });
        assert!(hit.is_some());
        press(&mut app, editor::Msg::Cell(0, Some(Cell { line: 2, col: 1, cols: 2 })));
        let at = |app: &App| app.docs.open.as_ref().unwrap().cell(0).map(|(c, t)| (c.line, c.col, t.to_string()));
        assert_eq!(at(&app), Some((2, 1, "a".into())));
        press(&mut app, editor::Msg::CellInput("x | ".into()));
        assert_eq!(at(&app), Some((2, 1, "x | ".into())), "what's typed stays as it is");
        press(&mut app, editor::Msg::CellNext);
        assert_eq!(at(&app), Some((3, 0, "2".into())));
        press(&mut app, editor::Msg::Row(true));
        press(&mut app, editor::Msg::CellInput("3".into()));
        press(&mut app, editor::Msg::CellNext);
        press(&mut app, editor::Msg::CellNext);
        assert_eq!(at(&app), None, "that was the last one");
        assert!(app.flush_doc());
        assert_eq!(file(&app, "P"), "| ID | Note |\n|---|---|\n| 1 | x \\| |\n| 2 | b |\n| 3 |  |\n");
        // From the heads over the dashes; the heads can't go.
        press(&mut app, editor::Msg::Cell(0, Some(Cell { line: 0, col: 1, cols: 2 })));
        press(&mut app, editor::Msg::Row(false));
        press(&mut app, editor::Msg::CellNext);
        assert_eq!(at(&app), Some((2, 0, "1".into())));
        press(&mut app, editor::Msg::Row(false));
        assert!(app.flush_doc());
        assert_eq!(file(&app, "P"), "| ID | Note |\n|---|---|\n| 2 | b |\n| 3 |  |\n");
        press(&mut app, editor::Msg::Cell(0, Some(Cell { line: 2, col: 0, cols: 2 })));
        let _ = app.update(Message::Key(crate::app::keys::Action::Escape));
        assert_eq!(at(&app), None);
        // Typed into a table that someone else changed meanwhile, nothing is mixed up.
        press(&mut app, editor::Msg::Cell(0, Some(Cell { line: 2, col: 0, cols: 2 })));
        write(&mut app, "P", md);
        app.refresh_docs();
        press(&mut app, editor::Msg::CellInput("zz".into()));
        assert!(app.flush_doc());
        assert_eq!(file(&app, "P"), md);
    }

    #[test]
    fn pages_are_searched_grouped_and_outlined() {
        let (_d, mut app) = test_app();
        write(&mut app, "Engine - Render", "# Top\n\nshadow here\n\n## Part\n\n### Small one\n\nend shadow\n");
        write(&mut app, "Engine - Sound", "x");
        write(&mut app, "Notes", "y");
        let _ = app.update(Message::Tab(BoardTab::Docs));
        act(&mut app, |ui| drop(ui.click("Render").unwrap()));
        let e = app.docs.open.as_ref().unwrap();
        assert_eq!(e.outline().iter().map(|h| (h.1, h.2.as_str())).collect::<Vec<_>>(), [(1, "Top"), (2, "Part"), (3, "Small one")]);
        assert_eq!((e.block_at(0), e.block_at(2), e.block_at(8), e.block_at(99)), (Some(0), Some(1), Some(4), Some(4)));
        assert!(see(&app).find("Small one").is_ok());
        act(&mut app, |ui| drop(ui.click("Engine").unwrap()));
        assert!(see(&app).find("Sound").is_err() && see(&app).find("Notes").is_ok(), "its pages are folded away");
        act(&mut app, |ui| drop(ui.click("Engine").unwrap()));
        let _ = app.update(msg(Msg::Find("shadow".into())));
        let hits = kanban_core::ops::docs::search(&app.ctx.as_ref().unwrap().docs_dir, "shadow").unwrap();
        let _ = app.update(msg(Msg::Hits("shad".into(), hits.clone())));
        assert!(app.docs.hits.is_empty(), "an older search");
        let _ = app.update(msg(Msg::Hits("shadow".into(), hits)));
        act(&mut app, |ui| drop(ui.click("end shadow").unwrap()));
        assert_eq!(app.docs.jump, Some(4));
        let _ = app.update(Message::Key(crate::app::keys::Action::Escape));
        assert!(app.docs.find.is_empty() && app.docs.hits.is_empty());
    }

    #[test]
    fn pages_go_into_folders() {
        use crate::app::drag::{Event as Drag, Item};
        let (_d, mut app) = test_app();
        write(&mut app, "Sound", "a");
        write(&mut app, "Home", "See [[Sound]]");
        write(&mut app, "Plan", "x");
        let _ = app.update(Message::Tab(BoardTab::Docs));
        let _ = app.update(msg(Msg::Open("Sound".into())));
        press(&mut app, editor::Msg::Edit(0, iced::widget::text_editor::Action::Edit(iced::widget::text_editor::Edit::Insert('z'))));
        // Into a new folder, named right away. The open page stays open and keeps its typing.
        let _ = app.update(msg(Msg::NewFolder(Some("Sound".into()))));
        let _ = app.update(msg(Msg::RenameInput("Engine".into())));
        let _ = app.update(msg(Msg::CommitRename));
        assert_eq!(app.docs.pages, ["Engine - Sound", "Home", "Plan"]);
        assert_eq!(app.docs.open.as_ref().unwrap().title, "Engine - Sound");
        assert!(file(&app, "Engine - Sound").contains('z'));
        assert_eq!(file(&app, "Home"), "See [[Engine - Sound]]");
        assert_eq!(app.page_named("sound"), Some("Engine - Sound"), "an old name still finds it");
        // Dragged in, and dropped nowhere.
        let drag = |app: &mut App, page: &str, over: Drag| {
            let _ = app.update(Message::Drag(Drag::Press(Item::Page { id: page.into() })));
            for x in [0.0, 30.0] {
                let _ = app.update(Message::Drag(Drag::Move(iced::Point::new(x, 0.0))));
            }
            let _ = app.update(Message::Drag(Drag::HoverFolder(Some("Engine".into()))));
            let _ = app.update(Message::Drag(over));
            let _ = see(app);
            let _ = app.update(Message::Drag(Drag::Release));
        };
        drag(&mut app, "Plan", Drag::LeaveFolders);
        assert!(app.docs.pages.contains(&"Plan".to_string()));
        drag(&mut app, "Plan", Drag::HoverFolder(Some("Engine".into())));
        assert_eq!(app.docs.pages, ["Engine - Plan", "Engine - Sound", "Home"]);
        // A closed folder is remembered, also under its new name, and still shows the open page.
        let _ = app.update(msg(Msg::Shut("Engine".into())));
        let pick = |app: &mut App, name: &str, color, icon: &str| {
            use crate::widgets::{color_picker, icon_picker};
            let _ = app.update(Message::OpenPicker(crate::app::PickTarget::Doc(name.into())));
            let _ = app.update(Message::Color(color_picker::Msg::Palette(color)));
            let _ = app.update(Message::Icon(icon_picker::Msg::Pick(icon.into())));
            let _ = see(app);
            let _ = app.update(Message::CloseModal);
            DocLook { icon: Some(icon.into()), color: Some(color.into()) }
        };
        let (page, whole) = (pick(&mut app, "Engine - Sound", "red", "builtin:bug"), pick(&mut app, &folder_key("Engine"), "cyan", "builtin:cog"));
        let _ = app.update(msg(Msg::NameFolder("Engine".into())));
        let _ = app.update(msg(Msg::RenameInput("The engine".into())));
        let _ = app.update(msg(Msg::CommitRename));
        let shut = app.prefs.shut[app.current.as_ref().unwrap()].clone();
        let shown = |title, folder: Option<&str>| Row::Page { title, folder: folder.map(String::from) };
        assert_eq!(app.docs.rows(Some(&shut)), [Row::Folder { name: "The engine".into(), count: 2, shut: true }, shown("The engine - Sound", Some("The engine")), shown("Home", None)]);
        assert_eq!((app.doc_look("The engine - Sound"), app.doc_look(&folder_key("the engine"))), (page.clone(), whole.clone()));
        // One undo takes the whole rename back.
        let _ = app.update(Message::Key(crate::app::keys::Action::Undo));
        assert_eq!((app.doc_look("Engine - Sound"), app.doc_look(&folder_key("Engine"))), (page, whole));
        assert_eq!(app.docs.pages, ["Engine - Plan", "Engine - Sound", "Home"]);
        let _ = app.update(msg(Msg::Unfold("Engine".into())));
        assert_eq!(app.docs.pages, ["Home", "Plan", "Sound"]);
        let _ = app.update(msg(Msg::NewFolder(None)));
        let _ = app.update(msg(Msg::CommitRename));
        assert_eq!(app.docs.folders(), ["New folder"]);
        let _ = app.update(msg(Msg::NewIn("New folder".into())));
        assert_eq!(app.docs.open.as_ref().unwrap().title, "New folder - Untitled");
    }

    #[test]
    fn a_chosen_or_dropped_folder_is_linked() {
        let (d, mut app) = test_app();
        let id = app.current.clone().unwrap();
        let _ = app.update(Message::Branches(crate::app::branches::Msg::Chosen(id, Some(d.path().into()))));
        std::fs::create_dir(d.path().join("my src")).unwrap();
        std::fs::write(d.path().join("my src/a.py"), "x").unwrap();
        write(&mut app, "P", "See");
        write(&mut app, "Other page", "x");
        let _ = app.update(Message::Docs(Msg::Open("P".into())));
        press(&mut app, editor::Msg::Edit(0, iced::widget::text_editor::Action::Move(iced::widget::text_editor::Motion::DocumentEnd)));
        let _ = app.update(msg(Msg::Dropped(d.path().join("my src"))));
        let _ = app.update(msg(Msg::LinkPicked("P".into(), Some(d.path().join("my src/a.py")))));
        assert!(app.flush_doc());
        assert_eq!(file(&app, "P").trim_end(), "See[my src](file:my%20src) [a.py](file:my%20src/a.py)");
        let go = |app: &mut App, link: &str| {
            app.toasts.items.clear();
            let _ = app.update(msg(Msg::Go(editor::Goal::File(link.into()))));
            app.toasts.items.len()
        };
        assert_eq!(go(&mut app, "file:my%20src/a.py"), 0);
        assert_eq!(go(&mut app, "my%20src/gone.py"), 1, "it says so");
        assert_eq!(go(&mut app, "Other%20page.md"), 0);
        assert_eq!(app.docs.open.as_ref().unwrap().title, "Other page");
    }

    /// `DOC=<file> cargo test --release -p kanban written_speed -- --ignored --nocapture`
    #[test]
    #[ignore = "measures"]
    fn written_speed() {
        let (_d, mut app) = test_app();
        write(&mut app, "P", &std::fs::read_to_string(std::env::var_os("DOC").unwrap()).unwrap());
        let _ = app.update(Message::Docs(Msg::Open("P".into())));
        let t = Instant::now();
        for _ in 0..20 {
            drop(app.view());
        }
        println!("view: {:?}", t.elapsed() / 20);
        let t = Instant::now();
        let mut ui = see(&app);
        println!("first layout: {:?}", t.elapsed());
        let t = Instant::now();
        for _ in 0..20 {
            ui.simulate([iced::Event::Mouse(iced::mouse::Event::CursorMoved { position: iced::Point::new(500.0, 400.0) })]);
        }
        println!("a move of the mouse: {:?}", t.elapsed() / 20);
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
        assert!(names.len() == 18 && names.contains(&"Code file".into()) && names.contains(&"Media file".into()), "{names:?}");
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
