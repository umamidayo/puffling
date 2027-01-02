//! The application: state, messages, update and view.
pub mod alerts;
pub mod anim;
pub mod board_view;
pub mod branches;
pub mod activity_panel;
pub mod archive_view;
pub mod details;
pub mod docs;
pub mod card_editor;
pub mod cloud;
pub mod connect;
pub mod filter_bar;
#[cfg(test)]
mod film;
pub mod fit;
pub mod here;
pub mod menus;
mod messages;
pub mod panels;
pub mod people;
pub mod top_bar;
pub mod drag;
pub mod keys;
pub mod lift;
pub mod preferences;
pub mod profile;
pub mod settings;
pub mod sidebar;
pub mod start;
pub mod titlebar;
pub mod reload;
pub mod watch;
pub mod toasts;
pub mod team;
pub mod tray;
pub mod update;
pub mod welcome;

use crate::theme;
use crate::icons;
use iced::widget::{Space, column, container, float, pin, row, stack, text};
use iced::{Alignment, Color, Element, Event, Fill, Point, Subscription, Task, Vector, keyboard, mouse, window};
use kanban_core::activity::ActivityEntry;
use kanban_core::ids::new_id;
use kanban_core::markdown::{MediaKind, media_kind};
use kanban_core::model::{Author, Card, Column, DocLook, EntryKind, PALETTE};
use crate::prefs::Prefs;
use crate::widgets::{color_picker, icon_picker};
use kanban_core::ops::docs::look_key;
use kanban_core::ops::files::files_dir;
use kanban_core::ops::{BoardCtx, CardPatch, ColumnPatch, Op};
use kanban_core::presets::Template;
use kanban_core::store::{Store, StoreError};
use anim::Anims;
use drag::{Drag, Item, Outcome, Target};
use keys::{Action, Dir};
use kanban_core::sync::mirror::Seen;
use kanban_core::sync::wire::Ask;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::time::{Duration, Instant};
use toasts::{Toasts, UndoTarget};

/// An inline text field that is open right now (at most one).
#[derive(Debug, Clone, PartialEq, Default)]
pub enum Editing {
    #[default]
    None,
    ColumnName { column_id: String, value: String },
    BoardName { board_id: String, value: String },
    /// `lane`: Some(lane key) when added from a swimlane cell; the new card gets that lane's value.
    NewCard { column_id: String, value: String, lane: Option<Option<String>> },
    NewColumn { value: String },
    /// Named in the boards list; made when Enter is pressed.
    NewBoard { value: String, template: Template },
}

impl Editing {
    fn value_mut(&mut self) -> Option<&mut String> {
        match self {
            Editing::None => None,
            Editing::ColumnName { value, .. }
            | Editing::BoardName { value, .. }
            | Editing::NewCard { value, .. }
            | Editing::NewBoard { value, .. }
            | Editing::NewColumn { value } => Some(value),
        }
    }
}

/// What the color and icon panel changes. Cards and the accent only have a color.
#[derive(Debug, Clone, PartialEq)]
pub enum PickTarget {
    /// The app-wide accent (Preferences).
    Accent,
    Board(String),
    Column(String),
    Card(String),
    Entry(EntryKind, String),
    /// A doc page by its title, or a folder by its `folder_key`.
    Doc(String),
}

/// Boards, columns, doc pages, their folders and entries (on any board, readable ones) that show this icon.
fn icon_uses(store: &Store, icon_ref: &str) -> usize {
    let Ok((boards, _)) = store.list_boards_lenient() else { return 0 };
    let is = |i: &Option<String>| i.as_deref() == Some(icon_ref);
    boards
        .iter()
        .map(|b| {
            let entries = [EntryKind::Type, EntryKind::Priority, EntryKind::Tag].iter().flat_map(|k| b.settings.list(*k).iter()).filter(|e| is(&e.icon)).count();
            usize::from(is(&b.icon)) + b.columns.iter().filter(|c| is(&c.icon)).count() + b.looks.values().filter(|l| is(&l.icon)).count() + entries
        })
        .sum()
}

#[allow(clippy::large_enum_variant)] // one modal at a time; boxing buys nothing
/// The dialog on top of the board (at most one; pickers remember the dialog they were opened from).
#[derive(Default)]
pub enum Modal {
    #[default]
    None,
    CardEditor(card_editor::State),
    Picker { target: PickTarget, color: Option<color_picker::State>, icon: Option<icon_picker::State>, back: Option<Box<Modal>> },
    Settings(settings::State),
    Preferences(preferences::State),
    Team(team::State),
    /// Two versions of the same part.
    Versions(messages::Versions),
}

/// The days after which a last column can archive its cards.
pub const TIDY: [u16; 4] = [7, 14, 30, 90];

pub struct App {
    pub store: Store,
    /// Where `prefs.json` lives (not the data folder).
    pub prefs_dir: PathBuf,
    /// (id, name) in sidebar order.
    pub boards: Vec<(String, String)>,
    /// What the list shows of each board, by id.
    pub glances: HashMap<String, sidebar::Glance>,
    pub current: Option<String>,
    pub ctx: Option<BoardCtx>,
    pub selected: Option<String>,
    pub editing: Editing,
    /// The details picked for the blank new card (its title is in `editing`).
    pub blank: Card,
    /// Comments begun but not posted, by card; forgotten when the app closes.
    pub drafts: HashMap<String, String>,
    /// How often typing in a card's window has begun.
    pub typings: u64,
    /// The same for inline edits.
    pub edits: u64,
    /// Closing was held up by something unsaved.
    pub close_asked: bool,
    pub toasts: Toasts,
    pub here: here::Here,
    pub drag: Drag,
    pub anims: Anims,
    pub lift: lift::Lift,
    /// The window that was just closed, while it shrinks away.
    pub parting: Option<(Modal, Instant)>,
    /// Last cursor position in window coordinates (tracked only while a drag is active).
    pub cursor: Point,
    /// Ctrl is down.
    pub ctrl: bool,
    /// The last thing a menu did to a text box, numbered.
    typed: Option<(u64, crate::widgets::right_click::Edit)>,
    pub card_heights: HashMap<String, f32>,
    /// The card or board row under the pointer.
    pub hovered: Option<String>,
    pub modal: Modal,
    pub prefs: Prefs,
    /// The window's size; the layout follows it (`fit`).
    pub size: iced::Size,
    pub panels: panels::Panels,
    pub start: start::Start,
    /// Open on a first start.
    pub welcome: Option<welcome::State>,
    pub tray: tray::State,
    /// The registry key that starting with Windows goes in.
    pub registry: String,
    /// The window is maximized (title bar shows "restore", resize edges hide).
    pub maximized: bool,
    /// The open menu: a right-click menu, a dropdown, or one of the top bar's.
    pub menu: Option<menus::Open>,
    pub bar: top_bar::Bar,
    /// The current board's activity entries that were seen.
    pub known: HashSet<String>,
    /// `None`: this computer is in no team, or is just joining one.
    pub cloud: Option<cloud::Place>,
    /// Who's in the team.
    pub account: Option<kanban_core::cloud::Account>,
    /// The joining screen's boxes.
    pub join: Option<profile::Join>,
    /// A disk change arrived mid-drag or mid-edit; apply it once that ends.
    pub reload_pending: bool,
    /// Cards Claude moved are fading out; the changed board shows from then on.
    pub leaving: Option<Instant>,
    pub mcp_status: crate::mcp::status::McpStatus,
    /// `%APPDATA%` and `%LOCALAPPDATA%` (replaced in tests).
    pub ai_dirs: crate::mcp::connect::Dirs,
    /// Search text and filters for the open board; cleared when switching boards.
    pub filter: kanban_core::search::Filter,
    /// The search field has the keyboard (iced can't be asked, so this tracks focus moves we make or see).
    pub search_focused: bool,
    pub tab: BoardTab,
    pub git: branches::State,
    pub updates: update::State,
    /// The archived card whose "Delete forever?" confirmation is showing.
    pub purge_ask: Option<String>,
    pub activity_open: bool,
    pub activity_look: Option<activity_panel::Look>,
    /// The last column's cards that are folded away, and the board where they are shown.
    older: std::collections::HashSet<String>,
    older_on: Option<String>,
    /// The open board's activity log, re-read on every reload.
    pub log: Vec<ActivityEntry>,
    /// Shown log entries that can be undone right now.
    pub log_undoable: std::collections::HashSet<String>,
    /// Collapsed swimlanes as (board id, lane key); forgotten on restart.
    pub collapsed: std::collections::HashSet<(String, Option<String>)>,
    pub docs: docs::State,
    pub alerts: alerts::State,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BoardTab {
    #[default]
    Board,
    Archive,
    Docs,
    /// The project's git branches, once the board has a project folder.
    Branches,
}

#[derive(Debug, Clone)]
pub enum Message {
    AddBoard,
    DeleteBoard(String),
    StartEdit(Editing),
    EditChanged(String),
    CommitEdit,
    /// A click outside the open inline field.
    /// A click outside the box of edit number n.
    LeaveEdit(u64),
    DeleteCard(String),
    UndoToast(u64),
    DismissToast(u64),
    /// The pointer is on the messages.
    HoldToasts(bool),
    Tick(Instant),
    Drag(drag::Event),
    /// Something that can be dragged (`true`: a card) was pressed, just before its `Drag(Press)`.
    Grab(crate::widgets::carry::Grab, bool),
    /// The picture of what was grabbed, with its number.
    Pictured(u64, Option<iced::advanced::image::Allocation>),
    CursorMoved(Point),
    /// Only wakes `view` while something animates.
    Frame,
    CardSize(String, f32),
    Hover(String),
    Unhover(String),
    RawKey(keyboard::Key, keyboard::Modifiers),
    Key(keys::Action),
    Card(card_editor::Msg),
    /// A type, priority, tag, date, color or page picked for a card.
    Detail(details::Pick),
    OpenPicker(PickTarget),
    Color(color_picker::Msg),
    Icon(icon_picker::Msg),
    OpenSettings,
    Settings(settings::Msg),
    Branches(branches::Msg),
    Update(update::Msg),
    SetWip(String, Option<u32>),
    /// Shows the last column's older cards, or folds them away.
    ShowOlder,
    /// Archives the cards of a board's last column that weren't touched for so many days.
    Tidy(String, Option<u16>),
    ArchiveColumn(String),
    DeleteColumn(String),
    Window(titlebar::Msg),
    /// A right-click.
    Context(menus::Target),
    /// A text box was right-clicked.
    Field(crate::widgets::right_click::Field),
    /// Does this to the text box being typed in.
    Typed(crate::widgets::right_click::Edit),
    Menu(menus::Msg),
    Bar(top_bar::Msg),
    /// Pointer position, tracked only while over something right-clickable.
    Pointer(Point),
    Ctrl(bool),
    OpenCard(String),
    MoveCardTo(String, String),
    ArchiveCard(String),
    CloseModal,
    Connect(connect::Msg),
    Welcome(welcome::Msg),
    Tray(tray::Msg),
    /// Something that happened in this window.
    At(window::Id, Box<Message>),
    OpenPrefs,
    Prefs(preferences::Msg),
    SearchChanged(String),
    Filter(filter_bar::Msg),
    Tab(BoardTab),
    Archive(archive_view::Msg),
    Docs(docs::Msg),
    Activity(activity_panel::Msg),
    Alerts(alerts::Msg),
    /// A View menu choice (undoable, saved with the board).
    SetLayout(kanban_core::model::Layout),
    Panel(panels::Msg),
    Start(start::Msg),
    ToggleLane(Option<String>),
    /// Files changed in the data folder.
    Disk(Vec<watch::DiskEvent>),
    Cloud(crate::cloud::line::Say),
    Profile(profile::Msg),
    Team(team::Msg),
    Messages(messages::Msg),
    Here(here::Msg),
    Copies(cloud::Msg),
}

/// `m`, with the window it happened in.
fn at(id: window::Id, m: Option<Message>) -> Option<Message> {
    m.map(|m| Message::At(id, Box::new(m)))
}

/// Runs slow work off the UI thread. `None` if it crashed.
async fn blocking<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    tokio::task::spawn_blocking(work).await.ok()
}

impl App {
    /// `hidden`: without its window, which the tray icon opens.
    pub fn boot(hidden: bool) -> (App, Task<Message>) {
        let (mut app, task) = App::start(std::env::var_os("KANBAN_DATA_DIR"), crate::paths::prefs_dir());
        app.apply_look();
        let hello = app.greet();
        app.check_due(jiff::ZonedDateTime::now().datetime());
        let alerts = app.flush_alerts();
        let (_, open) = window::open(window::Settings { size: fit::DEFAULT, min_size: Some(fit::MIN), decorations: false, exit_on_close_request: false, visible: !hidden, ..Default::default() });
        (app.tray.hidden, app.alerts.focused) = (hidden, !hidden);
        let tray = app.settle_tray();
        let updates = app.updates_start();
        (app, Task::batch([open.discard(), updates, tray, task, hello, alerts]))
    }

    /// Like leaving every box. What can't be saved holds the window open once.
    fn can_leave(&mut self) -> bool {
        let saved = self.finish_typing() & self.leave_edit() & self.leave_doc();
        if saved {
            self.close_asked = false;
            return true;
        }
        std::mem::replace(&mut self.close_asked, true)
    }

    /// Welcomes someone new.
    fn greet(&mut self) -> Task<Message> {
        if self.prefs.welcomed || self.in_cloud() || !self.boards.is_empty() {
            return Task::none();
        }
        self.welcome_msg(welcome::Msg::Open)
    }

    /// Opens what was showing last: the team's boards, or the data folder the prefs name (or `env`'s). A saved folder
    /// that's gone falls back to the default, with a notice.
    pub fn start(env: Option<std::ffi::OsString>, prefs_dir: PathBuf) -> (App, Task<Message>) {
        if Prefs::load(&prefs_dir).cloud && cloud::Place::of(&prefs_dir).is_some() {
            let (mut app, task) = App::open(crate::paths::cloud_dir(&prefs_dir), prefs_dir);
            app.settle_join();
            app.read_messages();
            return (app, task);
        }
        let (dir, missing) = crate::paths::resolve_data_dir(env, &prefs_dir);
        let (mut app, task) = App::open(dir, prefs_dir);
        app.not_found(missing);
        (app, task)
    }

    fn not_found(&mut self, folder: Option<PathBuf>) {
        if let Some(m) = folder {
            self.error(format!("Data folder {} wasn't found or can't be written; showing the default folder.", m.display()));
        }
    }

    /// The boards that are only on this computer.
    fn show_local(&mut self) {
        let (dir, missing) = crate::paths::resolve_data_dir(None, &self.prefs_dir);
        self.show_folder(dir);
        self.not_found(missing);
    }

    /// Where this computer's own boards and sounds are, also while Cloud shows.
    pub fn local_folder(&self) -> PathBuf {
        if self.shows_cloud() { crate::paths::resolve_data_dir(None, &self.prefs_dir).0 } else { self.store.data_dir().to_path_buf() }
    }

    /// Shows the boards in `folder` (`None`: the default) and remembers the choice. Boards aren't moved.
    pub fn switch_data_folder(&mut self, folder: Option<PathBuf>) -> Result<(), String> {
        if !self.in_cloud() && !self.leave_doc() {
            return Err("The open page has unsaved typing".into());
        }
        let dir = folder.clone().unwrap_or_else(|| self.prefs_dir.clone());
        let choice = folder.filter(|f| *f != self.prefs_dir);
        let same_folder = dir == self.store.data_dir();
        if same_folder && self.prefs.data_folder == choice {
            return Ok(());
        }
        if dir == crate::paths::cloud_dir(&self.prefs_dir) {
            return Err("Your team's boards are in that folder. Pick another one".into());
        }
        crate::paths::writable(&dir).map_err(|e| format!("Puffling can't use {}: {e}", dir.display()))?;
        let mut prefs = self.prefs.clone();
        prefs.data_folder = choice;
        prefs.save(&self.prefs_dir).map_err(|e| format!("Couldn't save the choice: {e}"))?;
        // Already showing it (e.g. after falling back from a missing folder): only the choice changes.
        // Cloud stays, and the folder shows on the way back.
        if same_folder || self.in_cloud() {
            self.prefs = prefs;
            return Ok(());
        }
        self.show_folder(dir);
        Ok(())
    }

    fn show_folder(&mut self, dir: PathBuf) {
        let (mut app, _) = App::open(dir, self.prefs_dir.clone());
        if matches!(self.modal, Modal::Preferences(_)) {
            app.modal = std::mem::take(&mut self.modal);
        }
        (app.size, app.maximized) = (self.size, self.maximized);
        // The connection goes on, whichever folder shows.
        (app.cloud, app.join, app.here) = (self.cloud.take(), self.join.take(), std::mem::take(&mut self.here));
        // An undo belongs to the folder it happened in.
        self.toasts.items.retain(|t| t.undo.is_none());
        std::mem::swap(&mut app.toasts, &mut self.toasts);
        app.toasts.items.append(&mut self.toasts.items);
        std::mem::swap(&mut app.alerts, &mut self.alerts);
        std::mem::swap(&mut app.tray, &mut self.tray);
        std::mem::swap(&mut app.bar, &mut self.bar);
        std::mem::swap(&mut app.panels, &mut self.panels);
        std::mem::swap(&mut app.drafts, &mut self.drafts);
        std::mem::swap(&mut app.collapsed, &mut self.collapsed);
        std::mem::swap(&mut app.ai_dirs, &mut self.ai_dirs);
        std::mem::swap(&mut app.registry, &mut self.registry);
        (app.edits, app.typings, app.activity_open) = (self.edits, self.typings, self.activity_open);
        app.settle_panels(true);
        *self = app;
        self.read_messages();
        self.check_due(jiff::ZonedDateTime::now().datetime());
    }

    /// Makes the saved theme, accent and text size the active look.
    pub fn apply_look(&self) {
        let accent = self.prefs.accent.as_deref().map(theme::resolve);
        theme::apply(self.prefs.theme, accent, self.prefs.text_size);
        anim::set_on(self.prefs.animations);
    }

    pub fn open(dir: PathBuf, prefs_dir: PathBuf) -> (App, Task<Message>) {
        let mut prefs = Prefs::load(&prefs_dir);
        let cloud = cloud::Place::of(&prefs_dir);
        prefs.cloud = cloud.as_ref().is_some_and(|c| c.folder == dir);
        let store = match &cloud {
            Some(c) if c.folder == dir => Store::open_cloud(dir, Author::User, c.aside.clone()),
            _ => Store::open(dir, Author::User),
        };
        let store = store.expect("open data folder");
        let mut app = App {
            store,
            prefs_dir,
            boards: Vec::new(),
            glances: HashMap::new(),
            current: None,
            ctx: None,
            selected: None,
            editing: Editing::None,
            blank: Card::new("", jiff::Timestamp::now()),
            drafts: HashMap::new(),
            typings: 0,
            edits: 0,
            close_asked: false,
            toasts: Toasts::default(),
            here: Default::default(),
            drag: Drag::default(),
            anims: Anims::with_enabled(prefs.animations),
            cursor: Point::ORIGIN,
            ctrl: false,
            typed: None,
            card_heights: HashMap::new(),
            hovered: None,
            modal: Modal::None,
            lift: Default::default(),
            parting: None,
            prefs,
            size: fit::DEFAULT,
            panels: Default::default(),
            start: Default::default(),
            welcome: None,
            tray: Default::default(),
            registry: crate::autostart::ROOT.into(),
            maximized: false,
            menu: None,
            bar: Default::default(),
            known: Default::default(),
            cloud,
            account: None,
            join: None,
            reload_pending: false,
            leaving: None,
            mcp_status: crate::mcp::status::McpStatus::default(),
            ai_dirs: crate::mcp::connect::Dirs::real(),
            filter: Default::default(),
            search_focused: false,
            tab: BoardTab::Board,
            git: Default::default(),
            updates: Default::default(),
            docs: Default::default(),
            alerts: Default::default(),
            purge_ask: None,
            activity_open: false,
            activity_look: None,
            older: Default::default(),
            older_on: None,
            log: Vec::new(),
            log_undoable: Default::default(),
            collapsed: Default::default(),
        };
        app.mcp_status = crate::mcp::status::load(app.store.data_dir());
        app.read_account();
        app.refresh_boards();
        for (id, _) in &app.boards {
            let _ = app.store.trim_activity(id);
        }
        app.select_fallback();
        app.start_alerts();
        app.settle_panels(true);
        (app, Task::none())
    }

    /// Reload the sidebar list. Returns the ids of boards that couldn't be read,
    /// or `None` when the list itself couldn't be read.
    fn refresh_boards(&mut self) -> Option<Vec<String>> {
        if self.in_cloud() && !self.shows_cloud() {
            // This computer's own boards are behind the joining screen.
            (self.glances, self.boards) = Default::default();
            return Some(Vec::new());
        }
        match self.store.list_boards_lenient() {
            Ok((b, bad)) => {
                self.glances = b.iter().map(|b| (b.id.clone(), sidebar::Glance::of(b))).collect();
                self.boards = b.into_iter().map(|b| (b.id, b.name)).collect();
                self.drop_stale_menu();
                Some(bad)
            }
            Err(e) => {
                self.error(e);
                None
            }
        }
    }

    /// Select the first board, or show the screen without one.
    fn select_fallback(&mut self) {
        let unreadable = match self.refresh_boards() {
            Some(bad) => bad,
            None => return,
        };
        if !unreadable.is_empty() {
            let n = unreadable.len();
            let text = if n == 1 { "1 board couldn't be read and is hidden".to_string() } else { format!("{n} boards couldn't be read and are hidden") };
            self.toasts.push(text, None, true, Instant::now());
        }
        match self.boards.first().cloned() {
            Some((id, _)) => self.select_board(id),
            None => {
                (self.ctx, self.current, self.selected, self.menu) = (None, None, None, None);
                self.editing = Editing::None;
                self.docs = self.docs.fresh();
                if !matches!(self.modal, Modal::Preferences(_)) {
                    self.shut();
                }
            }
        }
    }

    fn select_board(&mut self, id: String) {
        if !self.leave_doc() {
            return;
        }
        // Boards stay readable while a new link is needed.
        if self.forgotten() {
            self.join = None;
        }
        match self.store.load_board_checked(&id) {
            Ok((ctx, from_backup)) => {
                if from_backup {
                    let msg = format!("“{}” was damaged on disk; loaded the last good copy", ctx.board.name);
                    self.toasts.push(msg, None, true, Instant::now());
                }
                let row = |id: &str| self.boards.iter().position(|(b, _)| b == id);
                if let Some((old, new)) = self.current.as_deref().and_then(row).zip(row(&id))
                    && old != new
                {
                    self.anims.start_hop((new as f32 - old as f32) * (sidebar::ROW_H + sidebar::ROW_GAP), Instant::now());
                }
                self.set_ctx(ctx);
                self.known = self.log.iter().map(|e| e.id.clone()).collect();
                self.current = Some(id);
                self.selected = None;
                self.editing = Editing::None;
                self.filter = Default::default();
                self.tab = BoardTab::Board;
                self.purge_ask = None;
                self.docs = self.docs.fresh();
                self.refresh_docs();
                self.tidy();
            }
            Err(e) => self.error(e),
        }
    }

    fn activity(&self, board_id: &str) -> Vec<ActivityEntry> {
        self.store.activity(board_id).unwrap_or_default()
    }

    fn on_disk(&mut self, events: Vec<watch::DiskEvent>) {
        use watch::DiskEvent;
        for e in events {
            // Before any reload, which may wait for a drag or an edit to end.
            if let DiskEvent::Board(id) = &e {
                self.claude_changed(id, Instant::now());
            }
            match e {
                DiskEvent::All => {
                    for (id, _) in self.boards.clone() {
                        self.claude_changed(&id, Instant::now());
                    }
                    let mut all = vec![DiskEvent::Team, DiskEvent::Boards, DiskEvent::Status, DiskEvent::Prefs];
                    all.extend(self.current.clone().map(DiskEvent::Board));
                    self.on_disk(all);
                }
                DiskEvent::Board(id) if self.current.as_ref() == Some(&id) => {
                    if self.drag.is_idle() && self.editing == Editing::None {
                        self.disk_reload();
                    } else {
                        self.reload_pending = true;
                    }
                }
                // Either can be the first to say that there's a new board.
                DiskEvent::Boards | DiskEvent::Board(_) => {
                    let none = self.boards.is_empty();
                    self.refresh_boards();
                    self.settle_coming();
                    if none && self.current.is_none() && self.shows_cloud() {
                        self.select_fallback();
                    }
                    if self.current.as_ref().is_some_and(|c| !self.boards.iter().any(|(id, _)| id == c)) {
                        self.board_gone();
                    }
                }
                DiskEvent::Team => {
                    self.read_account();
                    self.prune_filter();
                }
                DiskEvent::Status => self.mcp_status = crate::mcp::status::load(self.store.data_dir()),
                // Only Claude's access settings; UI prefs aren't overwritten mid-session.
                // An unreadable file keeps what's in memory, so the next save doesn't write defaults over it.
                DiskEvent::Prefs => {
                    if let Ok(p) = Prefs::try_load(&self.prefs_dir) {
                        self.prefs.mcp = p.mcp;
                    }
                }
            }
        }
    }

    /// Reload the open board from disk and say who changed it: silent for our own writes, a violet
    /// wash and "Claude: …" toasts with Undo for Claude's, one grey toast for anything else.
    fn disk_reload(&mut self) {
        self.reload_pending = false;
        let Some(id) = self.current.clone() else { return };
        let ctx = match self.store.load_board(&id) {
            Ok(c) => c,
            Err(StoreError::BoardNotFound(_)) => {
                return self.board_gone();
            }
            // Mid-write or unreadable: the next change event tries again.
            Err(_) => return,
        };
        let log = self.activity(&id);
        let me = self.store.me().ok().flatten();
        // By id: on a shared board, what others did can come in before one's own.
        let fresh: Vec<ActivityEntry> = log.iter().filter(|e| !self.known.contains(&e.id)).cloned().collect();
        let now = Instant::now();
        let old = self.ctx.as_ref().map(|c| c.board.clone());
        let changed = old.as_ref().map_or_else(Vec::new, |o| reload::changed_cards(o, &ctx.board));
        let differs = self.ctx.as_ref() != Some(&ctx);
        let source = reload::classify(&fresh, self.store.write_id(), me.as_deref());
        let others = matches!(source, reload::Source::Others);
        if let (reload::Source::Claude(entries), Some(old), true) = (&source, &old, self.anims.enabled) {
            let mut left = reload::left_their_column(old, &ctx.board);
            if me.is_some() {
                left.retain(|c| entries.iter().any(|e| e.card_id.as_ref() == Some(c)));
            }
            match self.leaving {
                None if !left.is_empty() => {
                    for c in left {
                        self.anims.moment(c, anim::Moment::Leaving, now);
                    }
                    self.leaving = Some(now + anim::FADE_OUT);
                    return;
                }
                // Still fading; the frame that ends it reads the board again.
                Some(until) if until > now => return,
                _ => {}
            }
        }
        self.leaving = None;
        match source {
            _ if fresh.is_empty() && !differs => {}
            reload::Source::Own | reload::Source::Others => {}
            reload::Source::Claude(entries) => {
                let on_board = |c: &String| ctx.board.find_card(c).is_some();
                // On a shared board some of it may be someone else's.
                let mut cards = if me.is_some() { Vec::new() } else { changed };
                cards.extend(entries.iter().filter_map(|e| e.card_id.clone()).filter(on_board));
                let column = |b: &kanban_core::model::Board, id: &str| b.find_card(id).map(|(c, _)| b.columns[c].id.clone());
                for c in cards {
                    let moved = old.as_ref().is_some_and(|o| column(o, &c) != column(&ctx.board, &c));
                    self.anims.moment(c, anim::Moment::Claude { moved }, now);
                }
                let skip = entries.len().saturating_sub(3);
                for e in entries.into_iter().skip(skip) {
                    let undo = UndoTarget::Board { board_id: id.clone(), entry_id: e.id.clone() };
                    self.toasts.push(format!("{}: {}", self.signed(&e).words(), e.text), Some(undo), false, now);
                    self.toasts.items.last_mut().expect("just pushed").ai = true;
                }
            }
            reload::Source::Outside => {
                if differs {
                    self.toasts.push("Changed outside the app".into(), None, false, now);
                }
            }
        }
        self.known = log.iter().map(|e| e.id.clone()).collect();
        self.log_undoable = activity_panel::undoable_ids(&log);
        self.log = log;
        // Pages aren't part of the board, so a page Claude wrote shows up here even when nothing else changed.
        self.refresh_docs();
        self.name_places();
        self.sign_washes();
        if differs {
            if let Some(sel) = &self.selected
                && ctx.board.find_card(sel).is_none()
            {
                self.selected = None;
            }
            if others {
                // Not compared with what was there: a column that someone else filled isn't news.
                self.ctx = None;
            }
            self.set_ctx(ctx);
        }
        let names: Vec<(String, String)> = self.boards.clone();
        if names.iter().any(|(b, n)| *b == id && self.ctx.as_ref().is_some_and(|c| c.board.name != *n)) {
            self.refresh_boards();
        }
    }

    fn reload(&mut self) {
        if let Some(id) = self.current.clone() {
            match self.store.load_board(&id) {
                Ok(ctx) => self.set_ctx(ctx),
                Err(StoreError::BoardNotFound(_)) => {
                    self.refresh_boards();
                    self.select_fallback();
                }
                Err(e) => self.error(e),
            }
        }
    }

    fn save_prefs(&mut self) -> bool {
        let saved = self.prefs.save(&self.prefs_dir);
        let ok = saved.is_ok();
        if let Err(e) = saved {
            self.error(e);
        }
        ok
    }

    fn error(&mut self, e: impl std::fmt::Display) {
        crate::widgets::fx::failed();
        self.toasts.push(e.to_string(), None, true, Instant::now());
    }

    /// Every data change in the UI goes through here (or `run_op_on`).
    pub fn run_op(&mut self, op: Op) -> Option<ActivityEntry> {
        let id = self.current.clone()?;
        self.run_op_on(&id, op)
    }

    pub fn run_op_on(&mut self, board_id: &str, op: Op) -> Option<ActivityEntry> {
        let old = self.ctx.as_ref().map(|c| c.board.clone());
        let cue = self.ctx.as_ref().filter(|c| c.board.id == board_id).and_then(|c| alerts::cue(&op, &c.board));
        let result = match &self.ctx {
            Some(ctx) if ctx.board.id == board_id => self.store.execute_seen(board_id, op, Seen { ctx, page: None }),
            _ => self.store.execute(board_id, op),
        };
        self.reload();
        if self.current.as_deref() != Some(board_id) {
            self.refresh_boards();
        }
        match result {
            Ok(entry) => {
                self.landed(old);
                self.alerts.cues.extend(cue);
                // No Undo button for a change that can't be undone (Delete forever).
                let undo = entry.inverse.is_some().then(|| UndoTarget::Board { board_id: board_id.into(), entry_id: entry.id.clone() });
                self.toasts.push_for(entry.card_id.clone(), entry.text.clone(), undo, Instant::now());
                Some(entry)
            }
            Err(e) => {
                self.error(e);
                None
            }
        }
    }

    pub fn undo_entry(&mut self, board_id: String, entry_id: String) {
        let old = self.ctx.as_ref().map(|c| c.board.clone());
        let result = self.store.undo(&board_id, &entry_id);
        self.reload();
        match result {
            Ok(e) => {
                self.landed(old);
                let undo = UndoTarget::Board { board_id, entry_id: e.id.clone() };
                self.toasts.push_for(e.card_id, e.text, Some(undo), Instant::now());
            }
            Err(e) => self.error(e),
        }
    }

    fn undo_root(&mut self, entry_id: &str) {
        let result = self.store.undo_root(entry_id);
        self.refresh_boards();
        match result {
            Ok(e) => {
                self.toasts.push(e.text, None, false, Instant::now());
                if self.current.as_ref().is_none_or(|c| !self.boards.iter().any(|(id, _)| id == c)) {
                    self.select_fallback();
                }
            }
            Err(e) => self.error(e),
        }
    }

    /// Undoes or redoes the user's last change; inside a card's window, the last one to that card.
    fn undo_last(&mut self, redo: bool) {
        let Some(board) = self.current.clone() else { return };
        let card = match &self.modal {
            Modal::CardEditor(s) => Some(s.card.id.clone()),
            _ => None,
        };
        let found = if redo {
            self.store.last_redoable(&board, Author::User, card.as_deref())
        } else {
            self.store.last_undoable(&board, Author::User, card.as_deref())
        };
        match found {
            Ok(Some(e)) => self.undo_entry(board, e.id),
            Ok(None) => self.error(if redo { "Nothing to redo" } else { "Nothing to undo" }),
            Err(e) => self.error(e),
        }
    }

    /// Opens an inline field, finishing the one that was open.
    fn start_edit(&mut self, e: Editing) -> Task<Message> {
        if !self.leave_edit() {
            return Task::none();
        }
        self.edits += 1;
        if let Editing::NewCard { lane, .. } = &e {
            self.new_blank(lane.clone());
        }
        let row = self.ctx.as_ref().is_some_and(|c| c.board.layout.mode == kanban_core::model::LayoutMode::Row);
        let column = row && matches!(e, Editing::NewColumn { .. });
        self.editing = e;
        let focus = iced::widget::operation::focus(board_view::EDIT_ID);
        if column {
            // The new column opens past the right edge: keep the end in sight while it does.
            return Task::batch([focus, iced::widget::operation::snap_to(board_view::BOARD_ID, iced::widget::operation::RelativeOffset { x: Some(1.0), y: None })]);
        }
        focus
    }

    /// A fresh blank card, with the value of the swimlane it is added in.
    fn new_blank(&mut self, lane: Option<Option<String>>) {
        self.blank = Card::new("", jiff::Timestamp::now());
        if let Some((key, by)) = lane.zip(self.ctx.as_ref().and_then(|c| c.board.layout.swimlanes)) {
            let p = kanban_core::lanes::lane_patch(&self.blank, by, key.as_deref());
            self.blank.card_type = p.card_type.flatten();
            self.blank.priority = p.priority.flatten();
            self.blank.tags = p.tags.unwrap_or_default();
        }
    }

    /// Clicked away: keeps what was typed. `false`: a new card couldn't be saved and stays open.
    fn leave_edit(&mut self) -> bool {
        if !matches!(self.editing, Editing::NewBoard { .. }) {
            self.commit_edit();
        }
        if matches!(&self.editing, Editing::NewCard { value, .. } if !value.trim().is_empty()) {
            return false;
        }
        // Enter would have made the next blank card ready.
        self.editing = Editing::None;
        true
    }

    /// Adds the blank card; the next one is ready when that worked.
    fn add_blank(&mut self, column_id: String, value: String, lane: Option<Option<String>>) {
        let Some(index) = self.ctx.as_ref().and_then(|c| c.board.columns.iter().find(|c| c.id == column_id)).map(|c| c.cards.len()) else {
            return self.error(format!("“{}” wasn't added: its column is gone", value.trim()));
        };
        let card = Card { title: value.trim().into(), ..self.blank.clone() };
        let id = card.id.clone();
        if self.run_op(Op::AddCard { column_id: column_id.clone(), index, card }).is_some() {
            self.anims.moment(id, anim::Moment::Added, Instant::now());
            self.new_blank(lane.clone());
            self.editing = Editing::NewCard { column_id, value: String::new(), lane };
        } else {
            self.editing = Editing::NewCard { column_id, value, lane };
        }
    }

    fn commit_edit(&mut self) {
        let editing = std::mem::take(&mut self.editing);
        let editing = match editing {
            Editing::NewCard { column_id, value, lane } if !value.trim().is_empty() => return self.add_blank(column_id, value, lane),
            Editing::NewBoard { value, template } => {
                let name = value.trim();
                self.make_board(if name.is_empty() { start::first_name(template) } else { name }, template);
                return;
            }
            e => e,
        };
        let Some(board) = self.ctx.as_ref().map(|c| &c.board) else { return };
        let op = match editing {
            Editing::None | Editing::NewCard { .. } | Editing::NewBoard { .. } => return,
            Editing::ColumnName { value, .. }
            | Editing::BoardName { value, .. }
            | Editing::NewColumn { value }
                if value.trim().is_empty() =>
            {
                return;
            }
            Editing::ColumnName { column_id, value } => {
                let name = value.trim().to_string();
                if board.columns.iter().any(|c| c.id == column_id && c.name == name) {
                    return;
                }
                Op::UpdateColumn { column_id, patch: ColumnPatch { name: Some(name), ..Default::default() } }
            }
            Editing::BoardName { board_id, value } => {
                let name = value.trim().to_string();
                if self.boards.iter().any(|(id, n)| *id == board_id && *n == name) {
                    return;
                }
                self.run_op_on(&board_id, Op::RenameBoard { name });
                self.refresh_boards();
                return;
            }
            Editing::NewColumn { value } => {
                let color = PALETTE[board.columns.len() % PALETTE.len()].to_string();
                let column = Column {
                    id: new_id(),
                    name: value.trim().to_string(),
                    color,
                    icon: None,
                    wip_limit: None,
                    cards: Vec::new(),
                };
                Op::AddColumn { column, index: board.columns.len() }
            }
        };
        self.run_op(op);
    }

    /// The gap to show for `t`: none when dropping there would change nothing.
    fn effective_target(&self) -> Option<Target> {
        let (item, t) = (self.drag.item()?, self.drag.target()?);
        let useful = match item {
            Item::Board { from_idx, .. } | Item::Entry { from_idx, .. } => match t {
                Target::BoardSlot(slot) | Target::EntrySlot(slot) => drag::board_drop_index(*from_idx, *slot).is_some(),
                _ => false,
            },
            _ => drag::drop_op(item, t, &self.ctx.as_ref()?.board).is_some(),
        };
        useful.then(|| t.clone())
    }

    fn drag_event(&mut self, ev: drag::Event) {
        let before = self.effective_target();
        let held = self.drag.item().map(|i| i.id().to_string());
        let outcome = self.drag.handle(ev);
        let now = Instant::now();
        let after = self.effective_target();
        if before != after {
            self.anims.set_target(after, now);
        }
        match outcome {
            Outcome::None | Outcome::Started => {}
            Outcome::Cancelled => {
                self.anims.clear();
                if let Some(id) = held {
                    self.fall(id, now);
                }
            }
            Outcome::Click(Item::Card { id, .. }) => self.open_card(id),
            Outcome::Click(Item::Board { id, .. }) => {
                if self.current.as_ref() != Some(&id) {
                    self.select_board(id);
                }
            }
            Outcome::Click(Item::Column { .. } | Item::Entry { .. }) => {}
            Outcome::Click(Item::Page { id }) => drop(self.docs_msg(docs::Msg::Open(id))),
            Outcome::Drop(Item::Page { id }, Target::Folder(f)) => {
                self.anims.clear();
                let _ = self.docs_msg(docs::Msg::MoveTo(id, f));
            }
            Outcome::Drop(Item::Entry { id, from_idx }, Target::EntrySlot(slot)) => {
                self.anims.clear();
                self.fall(id.clone(), now);
                if let (Modal::Settings(s), Some(to_index)) = (&self.modal, drag::board_drop_index(from_idx, slot)) {
                    let kind = s.tab;
                    if self.run_op(Op::MoveEntry { kind, entry_id: id.clone(), to_index }).is_some() {
                        self.nudge(&id, now);
                    }
                }
            }
            Outcome::Drop(Item::Board { id, from_idx }, Target::BoardSlot(slot)) => {
                self.anims.clear();
                self.fall(id.clone(), now);
                if let Some(to) = drag::board_drop_index(from_idx, slot) {
                    match self.store.move_board(&id, to) {
                        Ok(e) => {
                            self.toasts.push(e.text, Some(UndoTarget::Root(e.id)), false, now);
                        }
                        Err(e) => self.error(e),
                    }
                    self.refresh_boards();
                    self.nudge(&id, now);
                }
            }
            Outcome::Drop(item, target) => {
                self.anims.clear();
                self.fall(item.id().into(), now);
                let op = self.ctx.as_ref().and_then(|c| drag::drop_op(&item, &target, &c.board));
                if let Some(op) = op
                    && self.run_op(op).is_some()
                {
                    self.nudge(item.id(), now);
                }
            }
        }
    }

    /// What was in the hand drops into the place it has now.
    fn fall(&mut self, id: String, now: Instant) {
        self.anims.start_fall(id, self.lift.hold(0.0), now);
        self.lift.picture = None;
    }

    /// The neighbours of what was just dropped give way a little.
    fn nudge(&mut self, id: &str, now: Instant) {
        let beside = |ids: Vec<&str>| {
            let i = ids.iter().position(|x| *x == id)?;
            let at = |i: usize| ids.get(i).map(|s| s.to_string());
            Some([i.checked_sub(1).and_then(at), at(i + 1)])
        };
        let found = beside(self.boards.iter().map(|b| b.0.as_str()).collect()).or_else(|| {
            let b = &self.ctx.as_ref()?.board;
            let mut lists: Vec<Vec<&str>> = b.columns.iter().map(|c| c.cards.iter().map(|k| k.id.as_str()).collect()).collect();
            lists.push(b.columns.iter().map(|c| c.id.as_str()).collect());
            lists.extend([EntryKind::Type, EntryKind::Priority, EntryKind::Tag].map(|k| b.settings.list(k).iter().map(|e| e.id.as_str()).collect()));
            lists.into_iter().find_map(beside)
        });
        if let Some(found) = found {
            self.anims.nudge(found, now);
        }
    }

    /// Cards the user just moved to another column since `old` land there.
    fn landed(&mut self, old: Option<kanban_core::model::Board>) {
        let Some((old, new)) = old.zip(self.ctx.as_ref().map(|c| &c.board)).filter(|(o, n)| o.id == n.id) else { return };
        let now = Instant::now();
        let moved: Vec<_> = reload::left_their_column(&old, new)
            .into_iter()
            .filter_map(|id| {
                let (c, _) = new.find_card(&id)?;
                let col = &new.columns[c];
                Some((id, col.id.clone(), theme::resolve(&col.color), c > 0 && c + 1 == new.columns.len()))
            })
            .collect();
        for (card, column, color, last) in moved {
            self.anims.land(card, column, color, last, now);
        }
    }

    /// Closes the open window, which shrinks away by itself.
    fn shut(&mut self) {
        let was = std::mem::take(&mut self.modal);
        self.part(was);
    }

    fn part(&mut self, was: Modal) {
        if self.anims.enabled && !matches!(was, Modal::None) {
            self.parting = Some((was, Instant::now()));
        }
    }

    fn card(&self, id: &str) -> Option<&Card> {
        let b = &self.ctx.as_ref()?.board;
        let (c, i) = b.find_card(id)?;
        Some(&b.columns[c].cards[i])
    }

    /// The newest 20 activity lines about a card.
    fn card_history(&self, card_id: &str) -> Vec<(String, String)> {
        let Some(board) = &self.current else { return Vec::new() };
        self.activity(board).into_iter().rev().filter(|e| e.card_id.as_deref() == Some(card_id)).take(20)
            .map(|e| {
                let who = self.signed(&e);
                let text = if self.shows_cloud() && who.words() != "You" { format!("{}: {}", who.words(), e.text) } else { e.text };
                (text, card_editor::ago(e.at))
            }).collect()
    }

    pub(crate) fn open_card(&mut self, id: String) {
        self.leave_edit();
        if let Some(card) = self.card(&id).cloned() {
            self.selected = Some(id.clone());
            self.menu = None;
            self.modal = Modal::CardEditor(card_editor::State::new(card, self.card_history(&id)));
        }
    }

    /// Close the top dialog, going back to the card editor if a picker was opened from it.
    fn close_modal(&mut self) {
        if let Modal::Preferences(s) = &self.modal {
            if s.volume_unsaved {
                self.save_prefs();
            }
            self.alerts.sound_error = None;
        }
        match std::mem::take(&mut self.modal) {
            Modal::Picker { target, color, icon, back } => {
                // A color still being dragged was only shown, not saved.
                if color.as_ref().is_some_and(|c| c.value() != c.saved) {
                    if target == PickTarget::Accent {
                        self.apply_look();
                    } else {
                        self.reload();
                        self.refresh_boards();
                    }
                }
                match back {
                    Some(b) => self.modal = *b,
                    None => self.part(Modal::Picker { target, color, icon, back }),
                }
            }
            was => self.part(was),
        }
    }

    fn open_picker(&mut self, target: PickTarget) {
        let b = self.ctx.as_ref().map(|c| &c.board);
        let current = match (&target, &self.modal) {
            (PickTarget::Accent, _) => Some((self.prefs.accent.clone(), None)),
            (PickTarget::Card(id), _) => self.card(id).map(|c| (c.color.clone(), None)),
            (PickTarget::Board(id), _) => self.board_look(id),
            (PickTarget::Column(id), _) => b.and_then(|b| b.columns.iter().find(|c| c.id == *id)).map(|c| (Some(c.color.clone()), c.icon.clone())),
            (PickTarget::Entry(kind, id), _) => b.and_then(|b| b.settings.list(*kind).iter().find(|e| e.id == *id)).map(|e| (Some(e.color.clone()), e.icon.clone())),
            (PickTarget::Doc(name), _) => b.map(|b| b.looks.get(&look_key(name)).cloned().unwrap_or_default()).map(|l| (l.color, l.icon)),
        };
        let Some((color, icon)) = current else { return };
        let color = Some(color_picker::State::new(color.as_deref()));
        let icon = matches!(target, PickTarget::Board(_) | PickTarget::Column(_) | PickTarget::Entry(..) | PickTarget::Doc(_)).then(|| icon_picker::State::new(icons::list_custom(self.store.data_dir()), icon));
        self.menu = None;
        let back = self.take_back();
        self.modal = Modal::Picker { target, color, icon, back };
    }

    /// The look of a page, or of a folder by its `folder_key`.
    fn doc_look(&self, name: &str) -> DocLook {
        self.ctx.as_ref().and_then(|c| c.board.looks.get(&look_key(name))).cloned().unwrap_or_default()
    }

    /// The color and icon chosen for board `id`, if there is such a board.
    fn board_look(&self, id: &str) -> Option<(Option<String>, Option<String>)> {
        self.store.load_board(id).ok().map(|c| (c.board.color, c.board.icon))
    }

    /// The open dialog, to come back to after a picker.
    fn take_back(&mut self) -> Option<Box<Modal>> {
        match std::mem::take(&mut self.modal) {
            Modal::None => None,
            m => Some(Box::new(m)),
        }
    }

    fn icon_msg(&mut self, m: icon_picker::Msg) -> Task<Message> {
        use icon_picker::Msg;
        let Modal::Picker { target, icon: Some(picker), .. } = &mut self.modal else { return Task::none() };
        let icon = match m {
            Msg::Upload => {
                let dialog = rfd::AsyncFileDialog::new().set_title("Choose an icon").add_filter("Icons", &["png", "jpg", "jpeg", "ico", "svg"]);
                return Task::perform(dialog.pick_file(), |f| Message::Icon(Msg::Chosen(f.map(|f| f.path().to_path_buf()))));
            }
            Msg::Chosen(None) => return Task::none(),
            Msg::Chosen(Some(path)) => {
                match icons::import(&path, self.store.data_dir()) {
                    Ok(r) => {
                        picker.error = None;
                        picker.mine.insert(0, r);
                    }
                    Err(e) => picker.error = Some(e.to_string()),
                }
                return Task::none();
            }
            Msg::DeleteMine(r) => {
                let uses = icon_uses(&self.store, &r);
                if uses > 0 {
                    crate::widgets::fx::failed();
                    picker.error = Some(format!("That icon is used in {uses} place{}. Change those first.", if uses == 1 { "" } else { "s" }));
                    return Task::none();
                }
                match icons::delete_custom(self.store.data_dir(), &r) {
                    Ok(()) => picker.mine.retain(|x| *x != r),
                    Err(e) => {
                        crate::widgets::fx::failed();
                        picker.error = Some(format!("Couldn't delete that icon: {e}"));
                    }
                }
                return Task::none();
            }
            Msg::Pick(r) => Some(r),
            Msg::NoIcon => None,
            other => {
                picker.update(other);
                return Task::none();
            }
        };
        if picker.current == icon {
            return Task::none();
        }
        let target = target.clone();
        let done = match target {
            PickTarget::Board(board_id) => self.run_op_on(&board_id, Op::SetBoardIcon { icon: icon.clone() }),
            PickTarget::Column(column_id) => self.run_op(Op::UpdateColumn { column_id, patch: ColumnPatch { icon: Some(icon.clone()), ..Default::default() } }),
            PickTarget::Entry(kind, entry_id) => self.run_op(Op::UpdateEntry { kind, entry_id, name: None, color: None, icon: Some(icon.clone()) }),
            PickTarget::Doc(name) => {
                let look = DocLook { icon: icon.clone(), ..self.doc_look(&name) };
                self.run_op(Op::SetDocLook { name, look })
            }
            PickTarget::Accent | PickTarget::Card(_) => None,
        };
        if let (Some(_), Modal::Picker { icon: Some(picker), .. }) = (done, &mut self.modal) {
            picker.current = icon;
        }
        Task::none()
    }

    fn color_msg(&mut self, m: color_picker::Msg) {
        use color_picker::Msg;
        let Modal::Picker { target, color: Some(picker), .. } = &mut self.modal else { return };
        let target = target.clone();
        let save = match &m {
            Msg::Palette(_) | Msg::Recent(_) | Msg::Commit | Msg::Clear => true,
            Msg::SvDrag(..) | Msg::Hue(_) => false,
            // A whole code applies as soon as it's typed.
            Msg::Hex(h) => h.starts_with('#') && h.len() == 7 && crate::color::parse_hex(h).is_some(),
            Msg::Own => return picker.update(m),
        };
        let value = if matches!(m, Msg::Clear) {
            None
        } else {
            picker.update(m);
            match picker.value() {
                Some(v) => Some(v),
                None => return,
            }
        };
        if !save {
            return self.show_color(&target, value.as_deref());
        }
        if picker.saved == value {
            // Back to what is saved: undo what was only shown.
            return self.show_color(&target, value.as_deref());
        }
        if let Some(hex) = value.as_deref().filter(|v| v.starts_with('#')) {
            self.prefs.push_recent(hex);
            if let Err(e) = self.prefs.save(&self.prefs_dir) {
                self.error(e);
            }
        }
        let picked = value.clone();
        let op = match (target, value) {
            // None means the theme's own accent.
            (PickTarget::Accent, accent) => {
                self.prefs.accent = accent;
                let ok = self.save_prefs();
                self.apply_look();
                return self.color_saved(ok, picked);
            }
            (PickTarget::Board(id), color) => {
                let ok = self.run_op_on(&id, Op::SetBoardColor { color }).is_some();
                return self.color_saved(ok, picked);
            }
            (PickTarget::Doc(name), color) => {
                // Dragging in the color square has shown a color, but the icon is as saved.
                let look = DocLook { color, ..self.doc_look(&name) };
                Op::SetDocLook { name, look }
            }
            (PickTarget::Card(card_id), color) => Op::UpdateCard { card_id, patch: CardPatch { color: Some(color), ..Default::default() } },
            (PickTarget::Column(column_id), Some(c)) => Op::UpdateColumn { column_id, patch: ColumnPatch { color: Some(c), ..Default::default() } },
            (PickTarget::Entry(kind, entry_id), Some(c)) => Op::UpdateEntry { kind, entry_id, name: None, color: Some(c), icon: None },
            (_, _) => return,
        };
        let ok = self.run_op(op).is_some();
        self.color_saved(ok, picked);
    }

    /// After a save that failed, picking the same color tries again.
    fn color_saved(&mut self, ok: bool, value: Option<String>) {
        if let (true, Modal::Picker { color: Some(picker), .. }) = (ok, &mut self.modal) {
            match value {
                Some(v) => picker.saved = Some(v),
                None => *picker = color_picker::State::new(None),
            }
        }
    }

    /// Shows a color where it will go, without saving it (dragging in the color square).
    fn show_color(&mut self, target: &PickTarget, value: Option<&str>) {
        if let (PickTarget::Board(id), Some(v)) = (target, value)
            && let Some(g) = self.glances.get_mut(id)
        {
            g.color = v.into();
        }
        let Some(b) = self.ctx.as_mut().map(|c| &mut c.board) else {
            if *target == PickTarget::Accent {
                theme::apply(self.prefs.theme, value.map(theme::resolve), self.prefs.text_size);
            }
            return;
        };
        let Some(v) = value else { return };
        match target {
            PickTarget::Accent => theme::apply(self.prefs.theme, Some(theme::resolve(v)), self.prefs.text_size),
            PickTarget::Column(id) => b.columns.iter_mut().filter(|c| c.id == *id).for_each(|c| c.color = v.into()),
            PickTarget::Entry(kind, id) => b.settings.list_mut(*kind).iter_mut().filter(|e| e.id == *id).for_each(|e| e.color = v.into()),
            PickTarget::Card(id) => b.columns.iter_mut().flat_map(|c| &mut c.cards).filter(|c| c.id == *id).for_each(|c| c.color = Some(v.into())),
            PickTarget::Doc(name) => b.looks.entry(look_key(name)).or_default().color = Some(v.into()),
            PickTarget::Board(_) => {}
        }
    }

    fn settings_msg(&mut self, m: settings::Msg) -> Task<Message> {
        use settings::Msg;
        let (Some(ctx), Modal::Settings(s)) = (self.ctx.as_ref(), &mut self.modal) else { return Task::none() };
        let b = &ctx.board;
        let kind = s.tab;
        let list = b.settings.list(kind);
        let op = match m {
            Msg::Tab(k) => {
                *s = settings::State::new(k);
                None
            }
            Msg::NewName(v) => {
                s.new_name = v;
                s.error = None;
                None
            }
            Msg::Add => {
                let name = s.new_name.trim().to_string();
                if name.is_empty() {
                    None
                } else if settings::name_taken(list, &name, None) {
                    crate::widgets::fx::failed();
                    s.error = Some("Already exists".into());
                    None
                } else {
                    s.new_name.clear();
                    s.error = None;
                    Some(Op::AddEntry { kind, entry: card_editor::new_entry(list, &name), index: list.len(), restore_on: Vec::new() })
                }
            }
            Msg::StartRename(id) => {
                let name = list.iter().find(|e| e.id == id).map(|e| e.name.clone()).unwrap_or_default();
                s.renaming = Some((id, name));
                s.error = None;
                return iced::widget::operation::focus(board_view::EDIT_ID);
            }
            Msg::RenameText(v) => {
                if let Some((_, value)) = &mut s.renaming {
                    *value = v;
                }
                s.error = None;
                None
            }
            Msg::CommitRename => match s.renaming.take() {
                Some((id, value)) => {
                    let name = value.trim().to_string();
                    let unchanged = list.iter().any(|e| e.id == id && e.name == name);
                    if name.is_empty() || unchanged {
                        None
                    } else if settings::name_taken(list, &name, Some(&id)) {
                        crate::widgets::fx::failed();
                        s.error = Some("Already exists".into());
                        s.renaming = Some((id, value));
                        None
                    } else {
                        Some(Op::UpdateEntry { kind, entry_id: id, name: Some(name), color: None, icon: None })
                    }
                }
                None => None,
            },
            Msg::Delete(id) => {
                if settings::usage(b, kind, &id) > 0 {
                    s.confirm_delete = Some(id);
                    None
                } else {
                    Some(Op::RemoveEntry { kind, entry_id: id })
                }
            }
            Msg::ConfirmDelete => s.confirm_delete.take().map(|entry_id| Op::RemoveEntry { kind, entry_id }),
            Msg::CancelDelete => {
                s.confirm_delete = None;
                None
            }
            Msg::Preset(p) => {
                s.confirm_preset = Some(p);
                None
            }
            Msg::ConfirmPreset => s.confirm_preset.take().map(|p| Op::SetSettings { settings: p.settings() }),
            Msg::CancelPreset => {
                s.confirm_preset = None;
                None
            }
            Msg::Close => {
                self.close_modal();
                None
            }
        };
        if let Some(op) = op {
            self.run_op(op);
        }
        Task::none()
    }

    fn modal_layer(&self) -> Option<Element<'_, Message>> {
        let open = !matches!(self.modal, Modal::None);
        let modal = if open { &self.modal } else { &self.parting.as_ref()?.0 };
        // Preferences opens without a board too.
        let b = self.ctx.as_ref().map(|c| &c.board);
        // Scrolls when the window is too low for all of it.
        let low = |e| crate::widgets::scroll::scroll(iced::widget::scrollable(e).id("dialog-scroll").auto_scroll(true));
        let dialog = match modal {
            Modal::None => return None,
            Modal::CardEditor(s) => container(card_editor::view(self, s, b?)).width(card_editor::WIDTH),
            Modal::Picker { target, color, icon, .. } => {
                let clear = match target {
                    PickTarget::Card(_) => Some("No color"),
                    PickTarget::Accent | PickTarget::Doc(_) => Some("The theme's own"),
                    PickTarget::Board(_) => Some("Automatic"),
                    _ => None,
                };
                let halves = row![].push(color.as_ref().map(|c| color_picker::view(c, &self.prefs.recent_colors, clear))).push(icon.as_ref().map(|i| icon_picker::view(i, self.store.data_dir())));
                container(low(container(halves.spacing(26).wrap().vertical_spacing(18)).padding(22).into()))
            }
            Modal::Settings(s) => container(low(settings::view(self, s, b?))).max_height(720.0),
            Modal::Preferences(s) => container(low(preferences::view(self, s))),
            Modal::Versions(v) => container(low(messages::versions(self, v))).max_width(theme::ts(660.0)),
            Modal::Team(s) => {
                let list = container(low(team::view(self, s))).width(theme::ts(350.0)).height(iced::Fill);
                return Some(crate::widgets::window::drawer(list.style(theme::dialog).id("dialog"), 0, open, Message::CloseModal));
            }
        };
        let key = {
            use std::hash::{DefaultHasher, Hash, Hasher};
            let mut h = DefaultHasher::new();
            std::mem::discriminant(modal).hash(&mut h);
            if let Modal::CardEditor(s) = modal {
                s.card.id.hash(&mut h);
            }
            h.finish()
        };
        Some(crate::widgets::window::window(dialog.style(theme::dialog).id("dialog"), key, open, if self.narrow() { 12.0 } else { 30.0 }, Message::CloseModal))
    }

    /// A text field has the keyboard: inline edits, and the column menu's WIP field
    /// (text inputs don't capture arrows or Ctrl+Z, so shortcuts would leak through).
    pub fn text_focused(&self) -> bool {
        self.editing != Editing::None
            || self.menu.is_some()
            || self.search_focused
            || (self.tab == BoardTab::Docs && self.docs.open.as_ref().is_some_and(|e| e.focus.is_some()))
    }

    /// Every reload lands here: keeps the filter valid and toasts columns that just went over their
    /// WIP limit (not when a different board opens).
    fn set_ctx(&mut self, ctx: BoardCtx) {
        if let Some(over) = self.ctx.as_ref().filter(|o| o.board.id == ctx.board.id).map(|o| board_view::newly_over(&o.board, &ctx.board)) {
            for name in over {
                let col = ctx.board.columns.iter().find(|c| c.name == name);
                let (n, l) = col.map(|c| (c.cards.len(), c.wip_limit.unwrap_or(0))).unwrap_or_default();
                let text = format!("“{name}” is over its WIP limit ({n} / {l})");
                self.toasts.push(text.clone(), None, false, Instant::now());
                self.wip_note(&ctx.board, text);
            }
        }
        self.log = self.activity(&ctx.board.id);
        self.log_undoable = activity_panel::undoable_ids(&self.log);
        self.glances.insert(ctx.board.id.clone(), sidebar::Glance::of(&ctx.board));
        self.older = board_view::older(&ctx.board);
        self.ctx = Some(ctx);
        self.drop_stale_menu();
        self.prune_filter();
        self.refresh_docs();
        self.sync_sheet();
        self.read_messages();
        self.name_places();
        self.sign_washes();
    }

    /// Whether the open board's lane `key` is collapsed.
    pub fn lane_collapsed(&self, key: &Option<String>) -> bool {
        self.current.as_ref().is_some_and(|b| self.collapsed.contains(&(b.clone(), key.clone())))
    }

    fn prune_filter(&mut self) {
        let people: Vec<String> = self.teammates().into_iter().map(|p| p.0).collect();
        if let Some(ctx) = &self.ctx {
            filter_bar::prune(&mut self.filter, &ctx.board.settings, &people);
        }
    }

    /// Whether `card` passes the search and filters.
    pub fn is_visible(&self, card: &Card) -> bool {
        let Some(ctx) = &self.ctx else { return true };
        kanban_core::search::matches(card, &ctx.board.settings, &self.filter, jiff::ZonedDateTime::now().date())
    }

    fn older_shown(&self) -> bool {
        self.older_on.is_some() && self.older_on == self.current
    }

    /// Whether the board shows `card`: it passes the filters, and isn't folded away as an older one. A search finds those too.
    pub fn is_laid_out(&self, card: &Card) -> bool {
        self.is_visible(card) && (!self.older.contains(&card.id) || self.older_shown() || self.filter.is_active())
    }

    /// Archives what was left alone in the last column for as long as the board's owner chose.
    fn tidy(&mut self) {
        let Some((b, days)) = self.ctx.as_ref().filter(|_| !self.shows_cloud()).and_then(|c| Some((&c.board, *self.prefs.tidy.get(&c.board.id)?))) else { return };
        let since = jiff::Timestamp::now() - jiff::SignedDuration::from_hours(24 * i64::from(days));
        // Brought back from the archive: that counts as touched.
        fn back<'a>(op: &'a Op, out: &mut std::collections::HashSet<&'a str>) {
            match op {
                Op::RestoreCard { card_id, .. } => drop(out.insert(card_id)),
                Op::Batch { ops } => ops.iter().for_each(|o| back(o, out)),
                _ => {}
            }
        }
        let mut kept = Default::default();
        self.log.iter().filter(|e| e.at > since).for_each(|e| back(&e.op, &mut kept));
        let Some(done) = b.columns.last().filter(|_| b.columns.len() > 1) else { return };
        let ops: Vec<Op> = done.cards.iter().filter(|c| c.updated < since && !kept.contains(c.id.as_str())).map(|c| Op::ArchiveCard { card_id: c.id.clone() }).collect();
        if !ops.is_empty() {
            self.run_op(Op::Batch { ops });
        }
    }

    /// (column, index) of the selected card.
    /// Where the selected card is, if the search and filters let it show (a hidden selection is ignored).
    fn selected_pos(&self) -> Option<(usize, usize)> {
        let b = &self.ctx.as_ref()?.board;
        let (c, i) = b.find_card(self.selected.as_ref()?)?;
        self.is_laid_out(&b.columns[c].cards[i]).then_some((c, i))
    }

    /// Indices of the visible cards of column `c`.
    fn visible_in(&self, c: usize) -> Vec<usize> {
        let Some(b) = self.ctx.as_ref().map(|c| &c.board) else { return Vec::new() };
        b.columns.get(c).map(|col| col.cards.iter().enumerate().filter(|(_, k)| self.is_laid_out(k)).map(|(i, _)| i).collect()).unwrap_or_default()
    }

    fn select_dir(&mut self, dir: Dir) {
        let Some(n) = self.ctx.as_ref().map(|c| c.board.columns.len()) else { return };
        let pick = match self.selected_pos() {
            None => (0..n).find_map(|c| self.visible_in(c).first().map(|i| (c, *i))),
            Some((c, i)) => {
                let here = self.visible_in(c);
                match dir {
                    Dir::Up => here.iter().rev().find(|j| **j < i).map(|j| (c, *j)),
                    Dir::Down => here.iter().find(|j| **j > i).map(|j| (c, *j)),
                    Dir::Left | Dir::Right => {
                        let row = here.iter().position(|j| *j == i).unwrap_or(0);
                        let next = |c: usize| if dir == Dir::Left { c.checked_sub(1) } else { Some(c + 1).filter(|x| *x < n) };
                        std::iter::successors(next(c), |c| next(*c)).find_map(|c| {
                            let v = self.visible_in(c);
                            v.get(row.min(v.len().saturating_sub(1))).map(|i| (c, *i))
                        })
                    }
                }
            }
        };
        if let Some((c, i)) = pick {
            self.selected = self.ctx.as_ref().map(|x| x.board.columns[c].cards[i].id.clone());
        }
    }

    fn move_dir(&mut self, dir: Dir) {
        let Some(b) = self.ctx.as_ref().map(|c| &c.board) else { return };
        let Some((c, i)) = self.selected_pos() else { return };
        let card_id = b.columns[c].cards[i].id.clone();
        // Up/Down swap with the nearest visible neighbour, stepping over cards the filter hides.
        let here = self.visible_in(c);
        let target = match dir {
            Dir::Up => here.iter().rev().find(|j| **j < i).map(|j| (c, *j)),
            Dir::Down => here.iter().find(|j| **j > i).map(|j| (c, *j)),
            Dir::Left => c.checked_sub(1).map(|c| (c, b.columns[c].cards.len())),
            Dir::Right => (c + 1 < b.columns.len()).then(|| (c + 1, b.columns[c + 1].cards.len())),
        };
        if let Some((to, to_index)) = target {
            let to_column = b.columns[to].id.clone();
            self.run_op(Op::MoveCard { card_id, to_column, to_index });
        }
    }

    fn key_action(&mut self, action: Action) -> Task<Message> {
        // Card shortcuts act on the board, which isn't on screen in the Archive tab.
        if self.tab != BoardTab::Board && matches!(action, Action::Select(_) | Action::Move(_) | Action::Edit | Action::New | Action::Delete) {
            return Task::none();
        }
        if self.ctx.is_none() && action != Action::Escape {
            return Task::none();
        }
        match action {
            Action::Select(d) => self.select_dir(d),
            Action::Move(d) => self.move_dir(d),
            Action::Edit => {
                if self.selected_pos().is_some()
                    && let Some(id) = self.selected.clone()
                {
                    self.open_card(id);
                }
            }
            Action::New => {
                let b = self.ctx.as_ref().map(|c| &c.board);
                let col = self.selected_pos().map(|(c, _)| c).unwrap_or(0);
                if let Some(column) = b.and_then(|b| b.columns.get(col)) {
                    return self.update(Message::StartEdit(Editing::NewCard { column_id: column.id.clone(), value: String::new(), lane: None }));
                }
            }
            Action::Delete => {
                if self.selected_pos().is_some()
                    && let Some(id) = self.selected.clone()
                {
                    return self.update(Message::DeleteCard(id));
                }
            }
            Action::Search if self.tab == BoardTab::Docs => return self.docs_msg(docs::Msg::AskFind),
            Action::Search => {
                self.search_focused = true;
                return iced::widget::operation::focus(board_view::SEARCH_ID);
            }
            Action::Undo => self.undo_last(false),
            Action::Redo => self.undo_last(true),
            Action::Escape => {
                if self.menu.is_some() {
                    return self.close_menu();
                } else if self.stop_typing() {
                } else if !matches!(self.modal, Modal::None) {
                    self.close_modal();
                } else if self.start.open {
                    return self.start_msg(start::Msg::Close);
                } else if matches!(self.editing, Editing::BoardName { .. } | Editing::NewBoard { .. }) {
                    self.editing = Editing::None;
                } else if self.close_peek() {
                } else if self.docs.rename.is_some() || self.docs.naming.is_some() || self.docs.delete_ask.is_some() || self.docs.open.as_ref().is_some_and(|e| e.link.is_some()) {
                    self.docs.rename = None;
                    self.docs.naming = None;
                    self.docs.delete_ask = None;
                    if let Some(open) = &mut self.docs.open {
                        open.link = None;
                    }
                } else if self.tab == BoardTab::Docs && self.docs.open.as_mut().is_some_and(|e| e.close_raw(None)) {
                } else if self.leave_branch() {
                } else if self.tab == BoardTab::Docs && !self.docs.find.is_empty() {
                    self.docs.look_for(String::new());
                } else if self.tab == BoardTab::Docs && self.list_over_page() && self.docs.open.is_some() {
                    self.docs.list_open = false;
                } else if self.filter.text.as_deref().is_some_and(|t| !t.is_empty()) {
                    self.filter.text = None;
                    self.search_focused = false;
                } else if self.text_focused() {
                    self.editing = Editing::None;
                    self.search_focused = false;
                    if let Some(open) = &mut self.docs.open {
                        open.focus = None;
                    }
                } else {
                    self.selected = None;
                }
            }
        }
        Task::none()
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        let task = self.handle(message);
        // A disk change that arrived mid-drag or mid-edit lands once that's over.
        if self.reload_pending && self.drag.is_idle() && self.editing == Editing::None {
            self.disk_reload();
        }
        self.stop_stale_audio();
        self.name_cards();
        let shut = self.current.as_ref().and_then(|b| self.prefs.shut.get(b));
        self.docs.follow(shut, Instant::now());
        self.settle_panels(false);
        self.say_where();
        Task::batch([task, self.load_media(), self.meet_project(), self.flush_alerts()])
    }

    fn handle(&mut self, message: Message) -> Task<Message> {
        // Clicking a card, board or column, or starting an inline edit, takes the keyboard from search.
        if matches!(message, Message::Drag(drag::Event::Press(_)) | Message::StartEdit(_)) {
            self.search_focused = false;
        }
        match message {
            Message::Filter(m) => self.filter_msg(m),
            Message::Tab(t) => {
                // The page stays open across tabs, so unsaved typing waits there.
                self.flush_doc();
                if t == BoardTab::Docs && self.tab != t {
                    self.docs.list_open |= self.docs.open.is_none() && !self.docs.pages.is_empty();
                }
                if self.tab != t {
                    self.anims.start_turn(if t as u8 > self.tab as u8 { 1.0 } else { -1.0 }, Instant::now());
                }
                self.tab = t;
                self.purge_ask = None;
                self.menu = None;
                self.docs.rename = None;
                self.docs.naming = None;
                self.docs.delete_ask = None;
                return self.read_branches();
            }
            Message::Branches(m) => return self.branches_msg(m),
            Message::Update(m) => return self.update_msg(m),
            Message::Archive(m) => self.archive_msg(m),
            Message::Docs(m) => return self.docs_msg(m),
            Message::Activity(m) => return self.activity_msg(m),
            Message::Alerts(m) => return self.alerts_msg(m),
            Message::Cloud(say) => self.cloud_msg(say),
            Message::Profile(m) => return self.profile_msg(m),
            Message::Team(m) => return self.team_msg(m),
            Message::Messages(m) => return self.messages_msg(m),
            Message::Here(m) => return self.here_msg(m),
            Message::Copies(m) => return self.copies_msg(m),
            Message::SetLayout(layout) => {
                self.run_op(Op::SetLayout { layout });
            }
            Message::ToggleLane(key) => {
                if let Some(b) = self.current.clone() {
                    let k = (b, key);
                    if !self.collapsed.remove(&k) {
                        self.collapsed.insert(k);
                    }
                }
            }
            Message::SearchChanged(v) => {
                self.search_focused = true;
                self.filter.text = (!v.is_empty()).then_some(v);
            }
            Message::AddBoard => return self.start_edit(Editing::NewBoard { value: String::new(), template: Template::default() }),
            Message::Panel(m) => return self.panel_msg(m),
            Message::Start(m) => return self.start_msg(m),
            Message::DeleteBoard(id) if self.in_cloud() => {
                // The first click is in the menu, which then asks.
                if let Some(menu) = &mut self.menu {
                    menu.sure = true;
                    return Task::none();
                }
                return self.ask(Ask::DeleteBoard { id }, |r| Message::Copies(cloud::Msg::Deleted(r)));
            }
            Message::DeleteBoard(id) => {
                match self.store.delete_board(&id) {
                    Ok(entry) => {
                        self.toasts.push(entry.text, Some(UndoTarget::Root(entry.id)), false, Instant::now());
                    }
                    Err(e) => self.error(e),
                }
                self.refresh_boards();
                if self.current.as_deref() == Some(id.as_str()) {
                    self.select_fallback();
                }
            }
            Message::StartEdit(e) => {
                return self.start_edit(e);
            }
            Message::EditChanged(v) => {
                if let Some(value) = self.editing.value_mut() {
                    *value = v;
                }
            }
            Message::CommitEdit => {
                if let Editing::NewBoard { value, template } = &self.editing
                    && self.in_cloud()
                {
                    let (name, t) = (value.trim().to_string(), *template);
                    self.editing = Editing::None;
                    return self.new_shared(if name.is_empty() { start::first_name(t) } else { &name }, t);
                }
                self.commit_edit();
                if self.editing != Editing::None {
                    return iced::widget::operation::focus(board_view::EDIT_ID);
                }
            }
            Message::LeaveEdit(n) => {
                // Not a click that began the next edit.
                if n == self.edits {
                    self.leave_edit();
                }
            }
            Message::DeleteCard(card_id) => {
                if self.selected.as_ref() == Some(&card_id) {
                    self.selected = None;
                }
                self.run_op(Op::RemoveCard { card_id });
            }
            Message::UndoToast(id) => match self.toasts.take(id).and_then(|t| t.undo) {
                Some(UndoTarget::Board { board_id, entry_id }) => self.undo_entry(board_id, entry_id),
                Some(UndoTarget::Root(entry_id)) => self.undo_root(&entry_id),
                Some(UndoTarget::Choice(n)) => {
                    if let Err(e) = self.store.ask_again(&n) {
                        self.error(e);
                    }
                    self.read_messages();
                    if self.finish_typing() {
                        return self.messages_msg(messages::Msg::Both(n.id));
                    }
                }
                None => {}
            },
            Message::DismissToast(update::TOAST) => return self.update_msg(update::Msg::Later),
            Message::DismissToast(id) => {
                self.toasts.take(id);
            }
            Message::HoldToasts(on) => self.toasts.hold(on, Instant::now()),
            Message::Tick(now) => {
                self.toasts.expire(now);
                self.docs_tick(now);
                self.here.tick(now);
                if self.on_its_way() {
                    self.read_waits();
                }
            }
            Message::Drag(ev) => self.drag_event(ev),
            Message::Grab(g, card) => return self.grabbed(g, card),
            Message::Pictured(nth, p) => self.pictured(nth, p),
            Message::CursorMoved(p) => {
                if self.drag.is_dragging() {
                    self.lift.moved(p.x - self.cursor.x);
                }
                self.cursor = p;
                self.drag_event(drag::Event::Move(p));
            }
            Message::Frame => {
                // Claude's moved cards have faded out: now show the board as it is.
                if self.leaving.is_some_and(|t| t <= Instant::now()) {
                    self.reload_pending = true;
                }
                if self.drag.is_dragging() {
                    self.lift.step(Instant::now());
                }
                self.parting.take_if(|p| p.1.elapsed() > crate::widgets::window::GONE);
            }
            Message::CardSize(id, h) => {
                self.card_heights.insert(id, h);
            }
            Message::RawKey(key, mods) => {
                if !self.drag.is_idle() || self.panels.busy() {
                    return Task::none();
                }
                if let Some(name) = self.large().filter(|_| matches!(self.modal, Modal::None)) {
                    use keyboard::key::Named;
                    return match key {
                        keyboard::Key::Named(Named::Escape) => self.update(Message::Docs(docs::Msg::CloseLarge)),
                        keyboard::Key::Named(k @ (Named::ArrowLeft | Named::ArrowRight)) => self.update(Message::Docs(docs::Msg::Turn(k == Named::ArrowRight))),
                        keyboard::Key::Named(Named::Space) if media_kind(name) == Some(MediaKind::Video) => {
                            let path = self.ctx.as_ref().map(|c| files_dir(&c.docs_dir).join(name));
                            path.map_or_else(Task::none, |p| self.update(Message::Docs(docs::Msg::Play(p))))
                        }
                        _ => Task::none(),
                    };
                }
                if let Some(step) = self.welcome.as_ref().map(|w| w.step()) {
                    return match key {
                        keyboard::Key::Named(k) => self.welcome_key(step, k),
                        _ => Task::none(),
                    };
                }
                if self.asks_for_link() && matches!(self.modal, Modal::None) && self.menu.is_none() {
                    return Task::none();
                }
                if self.ctx.is_none()
                    && matches!(self.modal, Modal::None)
                    && !self.text_focused()
                    && let keyboard::Key::Named(key) = key
                {
                    use keyboard::key::Named;
                    return match key {
                        Named::Enter if self.start.open => self.start_msg(start::Msg::MakeLit),
                        Named::Enter => self.start_msg(start::Msg::Open),
                        Named::ArrowLeft | Named::ArrowRight if self.start.open => self.start_msg(start::Msg::Step(key == Named::ArrowRight)),
                        Named::Escape => self.update(Message::Key(Action::Escape)),
                        _ => Task::none(),
                    };
                }
                if let (Modal::CardEditor(s), None, keyboard::Key::Named(k)) = (&self.modal, &self.menu, &key) {
                    match k {
                        keyboard::key::Named::Tab => return self.card_msg(card_editor::Msg::Step(mods.shift())),
                        keyboard::key::Named::Enter if s.typing.is_none() => return self.card_msg(card_editor::Msg::OpenLit),
                        _ => {}
                    }
                }
                if let Modal::CardEditor(s) = &self.modal
                    && self.menu.is_none()
                    && let Some(action) = keys::undo(&key, mods)
                {
                    // While typing it only takes back typing.
                    return self.update(if s.typing.is_some() { Message::Card(card_editor::Msg::TypeBack) } else { Message::Key(action) });
                }
                if let Some(action) = keys::map(&key, mods, self.text_focused(), !matches!(self.modal, Modal::None)) {
                    return self.update(Message::Key(action));
                }
            }
            Message::Key(action) => return self.key_action(action),
            Message::Card(m) => return self.card_msg(m),
            Message::Detail(p) => return self.detail_msg(p),
            Message::OpenPicker(t) => self.open_picker(t),
            Message::Color(m) => self.color_msg(m),
            Message::Icon(m) => return self.icon_msg(m),
            Message::Context(t) => {
                if matches!(self.modal, Modal::None) && self.drag.is_idle() {
                    return self.open_menu(menus::MenuId::Context(t));
                }
            }
            Message::Field(f) => return self.field_menu(f),
            Message::Typed(e) => self.typed = Some((self.typed.map_or(1, |t| t.0 + 1), e)),
            Message::Menu(m) => return self.menu_msg(m),
            Message::Bar(m) => return self.bar_msg(m),
            Message::Pointer(p) => self.cursor = p,
            Message::Ctrl(on) => self.ctrl = on,
            Message::OpenCard(id) => self.open_card(id),
            Message::MoveCardTo(card_id, to_column) => {
                let len = self.ctx.as_ref().and_then(|c| c.board.columns.iter().find(|c| c.id == to_column)).map(|c| c.cards.len());
                if let Some(to_index) = len {
                    self.run_op(Op::MoveCard { card_id, to_column, to_index });
                }
            }
            Message::ArchiveCard(card_id) => {
                self.run_op(Op::ArchiveCard { card_id });
            }
            Message::Window(titlebar::Msg::Maximized(m)) => self.maximized = m,
            Message::Window(m @ titlebar::Msg::Resized(size)) => {
                self.size = size;
                return titlebar::task(m);
            }
            Message::Window(titlebar::Msg::Close) => {
                if self.can_leave() {
                    if self.prefs.tray {
                        return self.hide();
                    }
                    return titlebar::task(titlebar::Msg::Close);
                }
                self.error("Something isn't saved yet. Close again to close without it.");
            }
            Message::Window(titlebar::Msg::Opened(id)) if self.tray.menu == Some(id) => return tray::put_away(id),
            Message::Window(m) => return titlebar::task(m),
            Message::OpenSettings => {
                self.modal = Modal::Settings(settings::State::new(EntryKind::Priority));
            }
            Message::Settings(m) => return self.settings_msg(m),
            Message::Connect(m) => return self.connect_msg(m),
            Message::Welcome(m) => return self.welcome_msg(m),
            Message::Tray(m) => return self.tray_msg(m),
            Message::At(id, m) if self.tray.menu == Some(id) => return self.tray_event(*m),
            Message::At(_, m) => return self.update(*m),
            Message::OpenPrefs => self.modal = Modal::Preferences(preferences::State { autostart: crate::autostart::is_on(&self.registry), ..Default::default() }),
            Message::Prefs(m) => return self.prefs_msg(m),
            Message::ShowOlder => self.older_on = if self.older_shown() { None } else { self.current.clone() },
            Message::Tidy(board, days) => {
                match days {
                    Some(d) => self.prefs.tidy.insert(board, d),
                    None => self.prefs.tidy.remove(&board),
                };
                self.save_prefs();
            }
            Message::SetWip(column_id, limit) => {
                self.run_op(Op::UpdateColumn { column_id, patch: ColumnPatch { wip_limit: Some(limit), ..Default::default() } });
            }
            Message::ArchiveColumn(id) => {
                let ids: Vec<String> = self.ctx.as_ref().and_then(|c| c.board.columns.iter().find(|c| c.id == id)).map(|c| c.cards.iter().map(|k| k.id.clone()).collect()).unwrap_or_default();
                if !ids.is_empty() {
                    self.run_op(Op::Batch { ops: ids.into_iter().map(|card_id| Op::ArchiveCard { card_id }).collect() });
                }
            }
            Message::DeleteColumn(column_id) => {
                self.run_op(Op::RemoveColumn { column_id });
            }
            Message::Disk(events) => self.on_disk(events),
            Message::CloseModal => {
                // Saves what was being typed in a card; stays open when that has to be sorted out first.
                if !matches!(self.modal, Modal::CardEditor(_)) || self.finish_typing() {
                    self.close_modal();
                }
            }
            Message::Hover(id) => self.hovered = Some(id),
            Message::Unhover(id) => {
                if self.hovered.as_ref() == Some(&id) {
                    self.hovered = None;
                }
            }
        }
        Task::none()
    }

    pub fn subscription(&self) -> Subscription<Message> {
        let mut subs = vec![iced::event::listen_with(|event, status, id| at(id, match event {
            // Keys a focused text field used (typing) never become shortcuts; Escape always gets through.
            Event::Keyboard(keyboard::Event::KeyPressed { key, modifiers, .. })
                if status == iced::event::Status::Ignored || key == keyboard::Key::Named(keyboard::key::Named::Escape) =>
            {
                Some(Message::RawKey(key, modifiers))
            }
            Event::Keyboard(keyboard::Event::ModifiersChanged(m)) => Some(Message::Ctrl(m.control())),
            Event::Window(window::Event::Opened { size, .. } | window::Event::Resized(size)) => Some(Message::Window(titlebar::Msg::Resized(size))),
            Event::Window(window::Event::CloseRequested) => Some(Message::Window(titlebar::Msg::Close)),
            Event::Window(window::Event::Focused) => Some(Message::Alerts(alerts::Msg::Focus(true))),
            Event::Window(window::Event::Unfocused) => Some(Message::Alerts(alerts::Msg::Focus(false))),
            Event::Window(window::Event::FileDropped(path)) => Some(Message::Docs(docs::Msg::Dropped(path))),
            _ => None,
        }))];
        if !self.toasts.items.is_empty() || self.on_its_way() || self.here.typing() || self.here.others_type() || self.docs_step().is_some() {
            subs.push(iced::time::every(self.docs_step().unwrap_or(Duration::from_millis(500))).map(Message::Tick));
        }
        if self.docs.audio.as_ref().is_some_and(|a| !a.paused()) {
            subs.push(iced::time::every(Duration::from_millis(250)).map(|_| Message::Docs(docs::Msg::AudioTick)));
        }
        if let Some(v) = &self.docs.video {
            // A paused one still has to show the place it's dragged to.
            let wait = Duration::from_millis(if v.now().paused { 100 } else { 16 });
            subs.push(iced::time::every(wait).map(|_| Message::Docs(docs::Msg::AudioTick)));
        }
        // No cursor tracking and no frame loop while nothing is moving.
        if !self.drag.is_idle() {
            subs.push(iced::event::listen_with(|event, _, id| at(id, match event {
                Event::Mouse(mouse::Event::CursorMoved { position }) => Some(Message::CursorMoved(position)),
                Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => Some(Message::Drag(drag::Event::Release)),
                Event::Keyboard(keyboard::Event::KeyPressed { key: keyboard::Key::Named(keyboard::key::Named::Escape), .. })
                | Event::Window(window::Event::Unfocused) => Some(Message::Drag(drag::Event::Cancel)),
                _ => None,
            })));
        }
        if self.panels.busy() {
            subs.push(iced::event::listen_with(|event, _, id| at(id, match event {
                Event::Mouse(mouse::Event::CursorMoved { position }) => Some(Message::Panel(panels::Msg::Move(position))),
                Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => Some(Message::Panel(panels::Msg::Release)),
                Event::Keyboard(keyboard::Event::KeyPressed { key: keyboard::Key::Named(keyboard::key::Named::Escape), .. })
                | Event::Window(window::Event::Unfocused) => Some(Message::Panel(panels::Msg::Cancel)),
                _ => None,
            })));
        }
        // Right-click menus open at the pointer, so track it only while over something right-clickable.
        if self.drag.is_idle() && self.hovered.is_some() {
            subs.push(iced::event::listen_with(|event, _, id| at(id, match event {
                Event::Mouse(mouse::Event::CursorMoved { position }) => Some(Message::Pointer(position)),
                _ => None,
            })));
        }
        subs.push(iced::time::every(Duration::from_secs(60 * 60)).map(|_| Message::Alerts(alerts::Msg::Hourly)));
        if self.prefs.updates && !cfg!(debug_assertions) {
            subs.push(iced::time::every(Duration::from_secs(6 * 60 * 60)).map(|_| Message::Update(update::Msg::Look(false))));
        }
        subs.push(crate::winnotify::clicks().map(|t| Message::Alerts(alerts::Msg::Clicked(t))));
        // What someone else types is waited for.
        let wait = Duration::from_millis(if self.shows_cloud() { 50 } else { 200 });
        subs.push(watch::subscription(self.store.data_dir().to_path_buf(), wait).map(Message::Disk));
        if let Some(c) = &self.cloud {
            subs.push(crate::cloud::subscription(c.folder.clone(), c.aside.clone()).map(Message::Cloud));
        }
        subs.push(window::open_events().map(|id| Message::Window(titlebar::Msg::Opened(id))));
        if self.prefs.tray {
            subs.push(tray::subscription().map(Message::Tray));
        }
        let now = Instant::now();
        if self.anims.is_animating(now) || self.parting.is_some() || (self.drag.is_dragging() && self.lift.is_moving()) || self.panels.is_animating(now) || self.start.is_animating(now) || (self.docs.list_open && self.docs.lit.is_some_and(|l| l.is_animating(now))) {
            subs.push(window::frames().map(|_| Message::Frame));
        }
        Subscription::batch(subs)
    }

    /// The app, or the tray icon's menu.
    pub fn view_of(&self, window: window::Id) -> Element<'_, Message> {
        if self.tray.menu == Some(window) { tray::view(self) } else { self.view() }
    }

    pub fn view(&self) -> Element<'_, Message> {
        if let Some(w) = &self.welcome {
            let all = stack![column![titlebar::view(self.maximized), welcome::view(self, w)], self.toast_layer()];
            return crate::widgets::fx::layer(all);
        }
        // Another board slides in from the direction it has in the list.
        let left = self.anims.hop(Instant::now()).1;
        let (aside, shade) = self.covered(Instant::now());
        let veil = if shade > 0.0 { theme::alpha(Color::BLACK, 0.4 * shade) } else { theme::alpha(theme::tok().bg, left.abs()) };
        let board = crate::widgets::live::live(if self.asks_for_link() { profile::view(self) } else { board_view::view(self) }, |_, _| {}).push(28.0 * aside).shift(move |_| Vector::new(0.0, 26.0 * left)).veil(veil);
        let mut layers = stack![column![titlebar::view(self.maximized), self.beside(board.into())]];
        // Always there, like the menu's layer below.
        layers = layers.push(self.floating_panel().unwrap_or_else(|| Space::new().into()));
        layers = layers.push(docs::media_view::large(self).unwrap_or_else(|| Space::new().into()));
        layers = layers.push(self.modal_layer().unwrap_or_else(|| Space::new().into()));
        layers = layers.push(self.ghost().unwrap_or_else(|| Space::new().into()));
        layers = layers.push(self.context_menu().unwrap_or_else(|| Space::new().into()));
        let all = crate::widgets::right_click::right_click(layers.push(self.toast_layer()), Message::Pointer, Message::Field, self.typed);
        crate::widgets::fx::layer(crate::widgets::hold_scroll::hold_scroll(all))
    }

    /// The floating copy of what is being dragged, under the cursor.
    fn ghost(&self) -> Option<Element<'_, Message>> {
        let b = &self.ctx.as_ref()?.board;
        if let (Some(Item::Card { .. }), Some((picture, at, tilt))) = (self.drag.item(), self.tilted()) {
            return Some(crate::widgets::live::live(Space::new().width(Fill).height(Fill), move |p, _| p.picture(&picture, at, tilt.to_radians())).into());
        }
        let dir = self.store.data_dir();
        let wide = |w: f32| self.lift.grab.map_or(w, |g| g.from.width);
        let (content, width): (Element<'_, Message>, f32) = match self.drag.item()? {
            Item::Card { id, .. } => {
                let (c, i) = b.find_card(id)?;
                let w = wide(board_view::inner_card_width(board_view::card_width(b.layout.card_width)));
                (board_view::card_face(self, b, &b.columns[c].cards[i], w, dir, 1.0), w)
            }
            Item::Column { id, .. } => {
                let col = b.columns.iter().find(|c| c.id == *id)?;
                let w = wide(board_view::card_width(b.layout.card_width));
                (container(board_view::column_header(self, col, dir)).padding(12).width(w).style(theme::lifted).into(), w)
            }
            Item::Entry { id, .. } => {
                let Modal::Settings(s) = &self.modal else { return None };
                let e = b.settings.list(s.tab).iter().find(|e| e.id == *id)?;
                let content = row![container(Space::new().width(12).height(12)).style(theme::fill(theme::resolve(&e.color), 6.0)), text(&e.name).size(theme::ts(13.0))]
                    .spacing(10)
                    .align_y(Alignment::Center);
                let w = wide(240.0);
                (container(content).padding([8, 12]).width(w).style(theme::lifted).into(), w)
            }
            Item::Page { id } => {
                let w = wide(220.0);
                (container(docs::pages::held(self, id)).width(w).style(theme::lifted).into(), w)
            }
            Item::Board { id, .. } => {
                let (id, name) = self.boards.iter().find(|(b, _)| b == id)?;
                let w = wide(self.open_width(panels::Which::Boards) - 10.0);
                (container(sidebar::board_row(self, id, name, false, false)).width(w).style(theme::lifted).into(), w)
            }
        };
        let grab = self.lift.hold(width);
        Some(pin(float(content).scale(lift::GROWN)).x(self.cursor.x - grab.x).y(self.cursor.y - grab.y).into())
    }

    fn toast_layer(&self) -> Element<'_, Message> {
        let items = self.toasts.visible().iter().map(|t| {
            let claude = t.ai;
            let (icon, color) = match () {
                _ if t.error => ("triangle-alert", theme::resolve("red")),
                _ if claude => ("sparkles", theme::CLAUDE),
                _ if t.undo.is_some() => ("check", theme::tok().accent),
                _ => ("bell", theme::tok().accent),
            };
            let undo = t.undo.is_some().then(|| crate::widgets::controls::small("Undo", Some(Message::UndoToast(t.id))));
            (t.id, crate::widgets::controls::message(icon, color, &t.text, undo, t.error, Message::DismissToast(t.id)))
        });
        crate::widgets::pile::pile(self.update_toast().into_iter().chain(items).collect(), Message::HoldToasts, Message::DismissToast)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use kanban_core::model::LaneBy;
    use kanban_core::model::{ChecklistItem, Card};
    use kanban_core::ops::{CardPatch, Op};

    pub fn test_app() -> (tempfile::TempDir, App) {
        let d = tempfile::tempdir().unwrap();
        let mut app = App::open(d.path().to_path_buf(), d.path().to_path_buf()).0;
        app.make_board("My board", Template::Simple).unwrap();
        (d, app)
    }
    #[test]
    fn a_full_last_column_folds_its_older_cards() {
        let (_d, mut app) = test_app();
        let last = board(&app).columns.len() - 1;
        let ids: Vec<_> = (0..25).map(|i| add_card(&mut app, last, &format!("card {i}"))).collect();
        assert_eq!(app.visible_in(last).len(), 20);
        assert!(board(&app).columns[last].cards.iter().filter(|c| !app.is_laid_out(c)).all(|c| ids[..5].contains(&c.id)), "the oldest");
        assert!(iced_test::simulator(app.view()).find("Show 5 older").is_ok());
        app.filter.text = Some("card 0".into());
        assert_eq!(app.visible_in(last).len(), 1, "a search finds them");
        app.filter = Default::default();
        let _ = app.update(Message::ShowOlder);
        assert_eq!(app.visible_in(last).len(), 25);
    }

    #[test]
    fn a_last_column_archives_what_was_left_alone() {
        let (_d, mut app) = test_app();
        let id = app.current.clone().unwrap();
        let last = board(&app).columns.len() - 1;
        let old = jiff::Timestamp::now() - jiff::SignedDuration::from_hours(24 * 10);
        let mut add = |column: usize, title: &str, at| {
            let mut c = Card::new(title, at);
            c.updated = at;
            let column_id = board(&app).columns[column].id.clone();
            app.run_op(Op::AddCard { column_id, index: 0, card: c }).unwrap();
        };
        add(0, "old, but not done", old);
        add(last, "old", old);
        add(last, "new", jiff::Timestamp::now());
        app.select_board(id.clone());
        assert_eq!(board(&app).columns[last].cards.len(), 2, "off until it's chosen");
        let _ = app.update(Message::Tidy(id.clone(), Some(7)));
        app.select_board(id.clone());
        assert_eq!(board(&app).columns[last].cards.iter().map(|c| c.title.as_str()).collect::<Vec<_>>(), ["new"]);
        assert_eq!(board(&app).columns[0].cards.len(), 1);
        assert!(app.toasts.items.last().unwrap().text.contains("Archived 1 card"));
        let entry = app.log.last().unwrap().id.clone();
        app.undo_entry(id.clone(), entry);
        app.select_board(id);
        assert_eq!(board(&app).columns[last].cards.len(), 2, "brought back, it stays");
    }

    /// Makes another board and opens it.
    pub fn new_board(app: &mut App) {
        let _ = app.update(Message::AddBoard);
        let _ = app.update(Message::CommitEdit);
    }
    pub fn board(app: &App) -> &kanban_core::model::Board {
        &app.ctx.as_ref().unwrap().board
    }
    pub fn first_col(app: &App) -> String {
        board(app).columns[0].id.clone()
    }
    pub fn card_ids(app: &App, col: usize) -> Vec<String> {
        board(app).columns[col].cards.iter().map(|c| c.id.clone()).collect()
    }
    pub fn add_card(app: &mut App, col: usize, title: &str) -> String {
        let column_id = board(app).columns[col].id.clone();
        let index = board(app).columns[col].cards.len();
        let card = Card::new(title, jiff::Timestamp::now());
        let id = card.id.clone();
        app.run_op(Op::AddCard { column_id, index, card }).unwrap();
        id
    }

    fn drag(app: &mut App, item: drag::Item, hover: drag::Event) {
        use iced::Point;
        let _ = app.update(Message::Drag(drag::Event::Press(item)));
        let _ = app.update(Message::CursorMoved(Point::new(0.0, 0.0)));
        let _ = app.update(Message::CursorMoved(Point::new(30.0, 0.0)));
        let _ = app.update(Message::Drag(hover));
        let _ = app.update(Message::Drag(drag::Event::Release));
    }

    fn set_lanes(app: &mut App, by: Option<LaneBy>) {
        let layout = kanban_core::model::Layout { swimlanes: by, ..board(app).layout };
        let _ = app.update(Message::SetLayout(layout));
    }

    #[test]
    fn drag_drop_moves_card_and_settles() {
        let (_d, mut app) = test_app();
        let a = add_card(&mut app, 0, "a");
        add_card(&mut app, 0, "b");
        let item = drag::Item::Card { id: a.clone(), from_col: 0, from_idx: 0 };
        drag(&mut app, item, drag::Event::HoverCard { col: 0, idx: 1, y: 50.0, height: 60.0, lane: None });
        assert_eq!(card_ids(&app, 0)[1], a);
        assert!(app.drag.is_idle());
        assert!(app.anims.settle(&a, Instant::now()) > 0.0);
        let _ = app.update(Message::Key(crate::app::keys::Action::Undo));
        assert_eq!(card_ids(&app, 0)[0], a);
    }

    fn seen(app: &App) -> iced_test::Simulator<'_, Message> {
        iced_test::Simulator::with_size(iced::Settings { default_font: iced::Font::with_name("Segoe UI"), ..Default::default() }, app.size, app.view())
    }

    /// Picks up card `idx` of column `col`, moves the pointer over each place in turn, and lets go.
    fn carry_over(app: &mut App, (col, idx): (usize, usize), places: &[Point]) {
        let item = drag::Item::Card { id: card_ids(app, col)[idx].clone(), from_col: col, from_idx: idx };
        let _ = app.update(Message::Drag(drag::Event::Press(item)));
        for p in [Point::ORIGIN, Point::new(30.0, 0.0)] {
            let _ = app.update(Message::CursorMoved(p));
        }
        for p in places {
            let mut ui = seen(app);
            // The first move only enters what is there.
            for position in [*p - iced::Vector::new(1.0, 0.0), *p] {
                ui.point_at(position);
                let _ = ui.simulate([Event::Mouse(mouse::Event::CursorMoved { position })]);
            }
            for m in ui.into_messages().collect::<Vec<_>>() {
                let _ = app.update(m);
            }
        }
        let _ = app.update(Message::Drag(drag::Event::Release));
    }

    #[test]
    fn a_card_lands_anywhere_on_an_empty_column_and_below_it() {
        use kanban_core::model::{Layout, LayoutMode};
        for (mode, lanes) in [(LayoutMode::Row, None), (LayoutMode::Wrap, None), (LayoutMode::Stack, None), (LayoutMode::Row, Some(LaneBy::Priority))] {
            let (_d, mut app) = test_app();
            let last = board(&app).columns.len() - 1;
            let a = add_card(&mut app, 0, "a");
            let layout = Layout { mode, swimlanes: lanes, ..board(&app).layout };
            let _ = app.update(Message::SetLayout(layout));
            app.toasts.items.clear();
            let head = seen(&app).find(board(&app).columns[last].name.as_str()).unwrap().bounds();
            // Lanes have their title between the head and the cells.
            let empty = Point::new(head.x, head.y + if lanes.is_some() { 110.0 } else { 60.0 });
            let below = Point::new(head.x, app.size.height - 20.0);
            for place in [head.center(), empty, below] {
                carry_over(&mut app, (0, 0), &[place]);
                assert_eq!(card_ids(&app, last), std::slice::from_ref(&a), "{mode:?} {lanes:?} {place:?}");
                let _ = app.update(Message::Key(Action::Undo));
                app.toasts.items.clear();
            }
        }
    }

    #[test]
    fn a_column_with_cards_keeps_the_place_that_was_picked() {
        let (_d, mut app) = test_app();
        let a = add_card(&mut app, 0, "a");
        let [x, y] = ["xx", "yy"].map(|t| add_card(&mut app, 1, t));
        app.toasts.items.clear();
        let head = seen(&app).find(board(&app).columns[1].name.as_str()).unwrap().bounds().center();
        let on_y = seen(&app).find("yy").unwrap().bounds();
        let before_y = Point::new(on_y.x, on_y.y - 8.0);
        let below = Point::new(head.x, app.size.height - 20.0);
        for after in [head, below] {
            carry_over(&mut app, (0, 0), &[before_y, after]);
            assert_eq!(card_ids(&app, 1), [&x, &a, &y].map(|s| s.clone()), "{after:?}");
            let _ = app.update(Message::Key(Action::Undo));
            app.toasts.items.clear();
        }
        // Past an empty column, to the header of one with cards: not left behind in the empty one.
        let far = seen(&app).find(board(&app).columns[2].name.as_str()).unwrap().bounds().center();
        carry_over(&mut app, (0, 0), &[far, head]);
        assert_eq!(card_ids(&app, 1), [&x, &y, &a].map(|s| s.clone()));
        // Back on its own column it stays where it was.
        carry_over(&mut app, (1, 0), &[far, head]);
        assert_eq!(card_ids(&app, 1), [x, y, a]);
    }

    #[test]
    fn an_empty_column_keeps_its_height_while_a_card_is_dragged() {
        let (_d, mut app) = test_app();
        let a = add_card(&mut app, 0, "a");
        let add = |app: &App| {
            let mut ui = seen(app);
            let all = ui.find(|c: iced_test::selector::Candidate<'_>| match c {
                iced_test::selector::Candidate::Text { content, visible_bounds: Some(b), .. } if content == "+ Add card" && b.x > 500.0 => Some(b),
                _ => None,
            });
            all.unwrap().y
        };
        let before = add(&app);
        let _ = app.update(Message::Drag(drag::Event::Press(drag::Item::Card { id: a, from_col: 0, from_idx: 0 })));
        assert_eq!(add(&app), before);
    }

    fn landings(app: &App, id: &str) -> Option<bool> {
        app.anims.landing(id, Instant::now()).map(|l| l.last)
    }

    #[test]
    fn a_card_that_changes_column_lands() {
        let (_d, mut app) = test_app();
        let a = add_card(&mut app, 0, "a");
        let b = add_card(&mut app, 0, "b");
        let item = |id: &str, from_idx| drag::Item::Card { id: id.into(), from_col: 0, from_idx };
        assert_eq!(landings(&app, &a), None, "being added isn't a change of column");
        drag(&mut app, item(&a, 0), drag::Event::HoverCard { col: 0, idx: 1, y: 50.0, height: 60.0, lane: None });
        assert_eq!(landings(&app, &a), None, "nor is another place in the same one");
        drag(&mut app, item(&b, 0), drag::Event::HoverColumnEnd { col: 1, len: 0, lane: None });
        assert_eq!(landings(&app, &b), Some(false));
        assert!(app.anims.glow(&board(&app).columns[1].id, Instant::now() + Duration::from_millis(200)) > 0.0);
        let _ = app.update(Message::Key(Action::Undo));
        assert!(app.anims.glow(&first_col(&app), Instant::now() + Duration::from_millis(160)) > 0.7, "undo takes it back, with sparks");
        let last = board(&app).columns.last().unwrap().id.clone();
        let _ = app.update(Message::MoveCardTo(a.clone(), last));
        assert_eq!(landings(&app, &a), Some(true));
        app.selected = Some(b.clone());
        let _ = app.update(Message::Key(Action::Move(Dir::Right)));
        assert_eq!(landings(&app, &b), Some(false));
        app.anims = Anims::with_enabled(false);
        let _ = app.update(Message::Key(Action::Move(Dir::Left)));
        assert_eq!(landings(&app, &b), None);
    }

    #[test]
    fn what_is_dragged_stays_where_it_was_taken_and_falls_back_on_esc() {
        let (_d, mut app) = test_app();
        add_card(&mut app, 0, "first");
        let a = add_card(&mut app, 0, "taken");
        app.toasts.items.clear();
        fn see(app: &App) -> iced_test::Simulator<'_, Message> {
            iced_test::Simulator::with_size(iced::Settings { default_font: iced::Font::with_name("Segoe UI"), ..Default::default() }, app.size, app.view())
        }
        let title = see(&app).find("taken").unwrap().bounds();
        let at = Point::new(title.x + 30.0, title.y + 5.0);
        let mut ui = see(&app);
        ui.point_at(at);
        let _ = ui.simulate([Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))]);
        for m in ui.into_messages().collect::<Vec<_>>() {
            let _ = app.update(m);
        }
        let to = Point::new(at.x + 200.0, at.y + 100.0);
        for p in [at, to] {
            let _ = app.update(Message::CursorMoved(p));
        }
        assert!(app.drag.is_dragging());
        // Seen at its usual size, its title is still as far from the pointer.
        let held = see(&app).find("taken").unwrap().bounds();
        assert!((held.x - title.x - 200.0).abs() < 1.0 && (held.y - title.y - 100.0).abs() < 1.0, "{held:?} {title:?}");
        let _ = app.update(Message::Drag(drag::Event::Cancel));
        assert!(app.anims.fall(&a, Instant::now()).is_some());
        assert_eq!(card_ids(&app, 0)[1], a);
        assert!(app.anims.fall(&a, Instant::now() + Duration::from_secs(1)).is_none());
    }

    #[test]
    fn nothing_waits_for_a_closing_window() {
        let (_d, mut app) = test_app();
        let (a, b) = (add_card(&mut app, 0, "a"), add_card(&mut app, 0, "b"));
        app.open_card(a);
        let _ = app.update(Message::CloseModal);
        assert!(matches!(app.modal, Modal::None) && matches!(app.parting, Some((Modal::CardEditor(_), _))));
        app.open_card(b.clone());
        assert!(matches!(&app.modal, Modal::CardEditor(s) if s.card.id == b));
        let _ = app.update(Message::CloseModal);
        std::thread::sleep(crate::widgets::window::GONE + Duration::from_millis(20));
        let _ = app.update(Message::Frame);
        assert!(app.parting.is_none());
        app.anims.enabled = false;
        app.open_card(b);
        let _ = app.update(Message::CloseModal);
        assert!(app.parting.is_none());
    }

    #[test]
    fn pages_come_from_their_side() {
        let (_d, mut app) = test_app();
        let turn = |app: &mut App, t| {
            let _ = app.update(Message::Tab(t));
            app.anims.turn(Instant::now())
        };
        assert!(turn(&mut app, BoardTab::Docs) > 0.5);
        assert!(turn(&mut app, BoardTab::Archive) < -0.5);
        assert!(turn(&mut app, BoardTab::Docs) > 0.5);
        assert_eq!(app.anims.turn(Instant::now() + Duration::from_secs(1)), 0.0);
    }

    #[test]
    fn search_hides_non_matching_and_counts() {
        let (_d, mut app) = test_app();
        for t in ["alpha", "beta", "gamma"] {
            add_card(&mut app, 0, t);
        }
        assert_eq!(board_view::shown_counts(&app), (3, 3));
        let _ = app.update(Message::SearchChanged("bet".into()));
        assert_eq!(board_view::shown_counts(&app), (1, 3));
        let beta = board(&app).columns[0].cards[1].clone();
        assert!(app.is_visible(&beta) && !app.is_visible(&board(&app).columns[0].cards[0]));
    }

    #[test]
    fn escape_clears_search_first() {
        let (_d, mut app) = test_app();
        let a = add_card(&mut app, 0, "a");
        let _ = app.update(Message::SearchChanged("zzz".into()));
        let _ = app.update(Message::Key(keys::Action::Escape));
        assert!(!app.filter.is_active());
        app.open_card(a);
        let _ = app.update(Message::Key(keys::Action::Escape));
        assert!(matches!(app.modal, Modal::None));
    }

    #[test]
    fn drop_with_hidden_cards_keeps_real_index() {
        let (_d, mut app) = test_app();
        let ids: Vec<String> = ["keep a", "x", "keep b", "y", "keep c"].iter().map(|t| add_card(&mut app, 0, t)).collect();
        let _ = app.update(Message::SearchChanged("keep".into()));
        let item = drag::Item::Card { id: ids[4].clone(), from_col: 0, from_idx: 4 };
        drag(&mut app, item, drag::Event::HoverCard { col: 0, idx: 2, y: 50.0, height: 60.0, lane: None });
        assert_eq!(card_ids(&app, 0), [&ids[0], &ids[1], &ids[2], &ids[4], &ids[3]].map(|s| s.clone()));
    }

    #[test]
    fn filter_cleared_on_board_switch() {
        let (_d, mut app) = test_app();
        let _ = app.update(Message::SearchChanged("x".into()));
        new_board(&mut app);
        assert!(!app.filter.is_active());
    }

    fn set_card_priority(app: &mut App, card: &str, p: &str) {
        app.run_op(Op::UpdateCard { card_id: card.into(), patch: CardPatch { priority: Some(Some(p.into())), ..Default::default() } }).unwrap();
    }

    #[test]
    fn lanes_group_cards_by_priority() {
        let (_d, mut app) = test_app();
        let p0 = board(&app).settings.priorities[0].id.clone();
        let a = add_card(&mut app, 0, "a");
        let b = add_card(&mut app, 0, "b");
        let c = add_card(&mut app, 0, "c");
        set_card_priority(&mut app, &a, &p0);
        set_card_priority(&mut app, &c, &p0);
        set_lanes(&mut app, Some(LaneBy::Priority));
        let bd = board(&app);
        let all = kanban_core::lanes::lanes(&bd.settings, LaneBy::Priority);
        let buckets = board_view::lane_buckets(&app, &bd.settings, &bd.columns[0], LaneBy::Priority, &all);
        let ids = |li: usize| buckets[li].iter().map(|(i, k)| (*i, k.id.clone())).collect::<Vec<_>>();
        assert_eq!(ids(0), [(0, a), (2, c)]);
        assert_eq!(ids(all.len() - 1), [(1, b)]);
    }

    #[test]
    fn set_lanes_is_saved_and_undoable() {
        let (_d, mut app) = test_app();
        set_lanes(&mut app, Some(LaneBy::Tag));
        assert_eq!(board(&app).layout.swimlanes, Some(LaneBy::Tag));
        let id = app.current.clone().unwrap();
        assert_eq!(app.store.load_board(&id).unwrap().board.layout.swimlanes, Some(LaneBy::Tag));
        let _ = app.update(Message::Key(keys::Action::Undo));
        assert_eq!(board(&app).layout.swimlanes, None);
    }

    #[test]
    fn collapse_hides_lane_cards() {
        let (_d, mut app) = test_app();
        let first = app.current.clone().unwrap();
        set_lanes(&mut app, Some(LaneBy::Priority));
        let _ = app.update(Message::ToggleLane(None));
        assert!(app.lane_collapsed(&None));
        assert!(!app.lane_collapsed(&Some("other".into())));
        new_board(&mut app);
        assert!(!app.lane_collapsed(&None), "collapse is per board");
        app.select_board(first);
        assert!(app.lane_collapsed(&None));
        let _ = app.update(Message::ToggleLane(None));
        assert!(!app.lane_collapsed(&None));
    }

    #[test]
    fn add_card_in_lane_sets_field() {
        let (_d, mut app) = test_app();
        let p1 = board(&app).settings.priorities[1].id.clone();
        set_lanes(&mut app, Some(LaneBy::Priority));
        let col = first_col(&app);
        let _ = app.update(Message::StartEdit(Editing::NewCard { column_id: col, value: String::new(), lane: Some(Some(p1.clone())) }));
        let _ = app.update(Message::EditChanged("laned".into()));
        let _ = app.update(Message::CommitEdit);
        let card = &board(&app).columns[0].cards[0];
        assert_eq!((card.title.as_str(), card.priority.as_deref()), ("laned", Some(p1.as_str())));
        let _ = app.update(Message::Key(keys::Action::Undo));
        assert!(card_ids(&app, 0).is_empty(), "one undo removes the card and its field");
    }

    #[test]
    fn drop_into_other_lane_moves_and_sets_priority() {
        let (_d, mut app) = test_app();
        let p0 = board(&app).settings.priorities[0].id.clone();
        let a = add_card(&mut app, 0, "a");
        set_lanes(&mut app, Some(LaneBy::Priority));
        let id = app.current.clone().unwrap();
        let before = app.activity(&id).len();
        let item = drag::Item::Card { id: a.clone(), from_col: 0, from_idx: 0 };
        drag(&mut app, item, drag::Event::HoverColumnEnd { col: 1, len: 0, lane: Some(0) });
        assert_eq!(card_ids(&app, 1), std::slice::from_ref(&a));
        assert_eq!(board(&app).columns[1].cards[0].priority.as_deref(), Some(p0.as_str()));
        assert_eq!(app.activity(&id).len(), before + 1, "one entry for move and field");
        let _ = app.update(Message::Key(keys::Action::Undo));
        assert_eq!(card_ids(&app, 0), [a]);
        assert_eq!(board(&app).columns[0].cards[0].priority, None);
    }

    #[test]
    fn drop_into_no_tag_lane_clears_and_undo_restores() {
        let (_d, mut app) = test_app();
        for (i, name) in ["t1", "t2"].into_iter().enumerate() {
            let entry = kanban_core::model::Entry { id: name.into(), name: name.into(), color: "violet".into(), icon: None };
            app.run_op(Op::AddEntry { kind: EntryKind::Tag, entry, index: i, restore_on: vec![] }).unwrap();
        }
        let a = add_card(&mut app, 0, "a");
        app.run_op(Op::UpdateCard { card_id: a.clone(), patch: CardPatch { tags: Some(vec!["t1".into(), "t2".into()]), ..Default::default() } }).unwrap();
        set_lanes(&mut app, Some(LaneBy::Tag));
        let item = drag::Item::Card { id: a.clone(), from_col: 0, from_idx: 0 };
        drag(&mut app, item, drag::Event::HoverColumnEnd { col: 0, len: 1, lane: Some(2) });
        assert!(board(&app).columns[0].cards[0].tags.is_empty());
        let _ = app.update(Message::Key(keys::Action::Undo));
        assert_eq!(board(&app).columns[0].cards[0].tags, ["t1", "t2"]);
    }

    #[test]
    fn drop_within_lane_is_plain_move() {
        let (_d, mut app) = test_app();
        let a = add_card(&mut app, 0, "a");
        add_card(&mut app, 0, "b");
        set_lanes(&mut app, Some(LaneBy::Priority));
        let none = board(&app).settings.priorities.len();
        let item = drag::Item::Card { id: a, from_col: 0, from_idx: 0 };
        let op = drag::drop_op(&item, &Target::CardSlot { col: 0, idx: 2, lane: Some(none) }, board(&app));
        assert!(matches!(op, Some(Op::MoveCard { to_index: 1, .. })), "{op:?}");
    }

    #[test]
    fn arrows_skip_hidden_cards() {
        let (_d, mut app) = test_app();
        let a = add_card(&mut app, 0, "apple");
        add_card(&mut app, 0, "box");
        let c = add_card(&mut app, 0, "avocado");
        let _ = app.update(Message::SearchChanged("a".into()));
        app.selected = Some(a);
        let _ = app.update(Message::Key(keys::Action::Select(keys::Dir::Down)));
        assert_eq!(app.selected, Some(c));
    }

    #[test]
    fn hidden_selection_is_not_acted_on() {
        let (_d, mut app) = test_app();
        let b = add_card(&mut app, 0, "box");
        app.selected = Some(b.clone());
        let _ = app.update(Message::SearchChanged("zzz".into()));
        let _ = app.update(Message::Key(keys::Action::Delete));
        let _ = app.update(Message::Key(keys::Action::Edit));
        assert!(matches!(app.modal, Modal::None));
        assert_eq!(card_ids(&app, 0), [b]);
    }

    #[test]
    fn card_shortcuts_ignored_on_archive_tab() {
        let (_d, mut app) = test_app();
        let a = add_card(&mut app, 0, "a");
        app.selected = Some(a.clone());
        let _ = app.update(Message::Tab(BoardTab::Archive));
        for k in [keys::Action::Delete, keys::Action::New, keys::Action::Edit, keys::Action::Move(keys::Dir::Right)] {
            let _ = app.update(Message::Key(k));
        }
        assert!(matches!(app.modal, Modal::None));
        assert_eq!(app.editing, Editing::None);
        assert_eq!(card_ids(&app, 0), [a]);
    }

    #[test]
    fn newly_over_only_on_crossing() {
        let (_d, mut app) = test_app();
        let col = first_col(&app);
        let _ = app.update(Message::SetWip(col, Some(3)));
        for t in ["a", "b", "c"] {
            add_card(&mut app, 0, t);
        }
        let at = board(&app).clone();
        add_card(&mut app, 0, "d");
        let over = board(&app).clone();
        assert_eq!(board_view::newly_over(&at, &over), vec![over.columns[0].name.clone()]);
        add_card(&mut app, 0, "e");
        assert!(board_view::newly_over(&over, board(&app)).is_empty());
        let mut unlimited = board(&app).clone();
        unlimited.columns[0].wip_limit = None;
        assert!(board_view::newly_over(&at, &unlimited).is_empty());
    }

    #[test]
    fn move_over_limit_is_allowed_and_toasts() {
        let (_d, mut app) = test_app();
        let doing = board(&app).columns[1].id.clone();
        let _ = app.update(Message::SetWip(doing.clone(), Some(1)));
        let a = add_card(&mut app, 0, "a");
        let b = add_card(&mut app, 0, "b");
        app.run_op(Op::MoveCard { card_id: a, to_column: doing.clone(), to_index: 0 }).unwrap();
        app.run_op(Op::MoveCard { card_id: b, to_column: doing, to_index: 0 }).unwrap();
        assert_eq!(card_ids(&app, 1).len(), 2);
        let texts: Vec<String> = app.toasts.items.iter().map(|t| t.text.clone()).collect();
        assert!(texts.iter().any(|t| t.contains("is over its WIP limit (2 / 1)")), "{texts:?}");
    }

    #[test]
    fn opening_board_already_over_is_silent() {
        let (_d, mut app) = test_app();
        let first = app.current.clone().unwrap();
        let col = first_col(&app);
        let _ = app.update(Message::SetWip(col, Some(1)));
        add_card(&mut app, 0, "a");
        add_card(&mut app, 0, "b");
        new_board(&mut app);
        let n = app.toasts.items.len();
        app.select_board(first);
        assert_eq!(app.toasts.items.len(), n);
    }

    #[test]
    fn drag_to_own_slot_does_nothing() {
        let (_d, mut app) = test_app();
        let a = add_card(&mut app, 0, "a");
        add_card(&mut app, 0, "b");
        let toasts = app.toasts.items.len();
        let log = std::fs::read_to_string(app.store.activity_path(app.current.as_ref().unwrap())).unwrap();
        let item = drag::Item::Card { id: a, from_col: 0, from_idx: 0 };
        drag(&mut app, item, drag::Event::HoverCard { col: 0, idx: 1, y: 5.0, height: 60.0, lane: None });
        assert_eq!(app.toasts.items.len(), toasts);
        assert_eq!(std::fs::read_to_string(app.store.activity_path(app.current.as_ref().unwrap())).unwrap(), log);
    }

    #[test]
    fn click_on_card_selects_it() {
        let (_d, mut app) = test_app();
        let a = add_card(&mut app, 0, "a");
        let _ = app.update(Message::Drag(drag::Event::Press(drag::Item::Card { id: a.clone(), from_col: 0, from_idx: 0 })));
        let _ = app.update(Message::Drag(drag::Event::Release));
        assert_eq!(app.selected.as_deref(), Some(a.as_str()));
    }

    #[test]
    fn board_drag_reorders_and_undoes() {
        let (_d, mut app) = test_app();
        let first = app.boards[0].0.clone();
        new_board(&mut app);
        drag(&mut app, drag::Item::Board { id: first.clone(), from_idx: 0 }, drag::Event::HoverBoard { idx: 1, y: 30.0, height: 32.0 });
        assert_eq!(app.boards[1].0, first);
        let toast = app.toasts.items.last().unwrap().id;
        let _ = app.update(Message::UndoToast(toast));
        assert_eq!(app.boards[0].0, first);
    }

    #[test]
    fn escape_cancels_drag() {
        let (_d, mut app) = test_app();
        let a = add_card(&mut app, 0, "a");
        let _ = app.update(Message::Drag(drag::Event::Press(drag::Item::Card { id: a, from_col: 0, from_idx: 0 })));
        let _ = app.update(Message::CursorMoved(iced::Point::new(0.0, 0.0)));
        let _ = app.update(Message::CursorMoved(iced::Point::new(30.0, 0.0)));
        let _ = app.update(Message::Drag(drag::Event::Cancel));
        assert!(app.drag.is_idle());
    }

    #[test]
    fn add_card_via_edit_flow() {
        let (_d, mut app) = test_app();
        let col = first_col(&app);
        let _ = app.update(Message::StartEdit(Editing::NewCard { column_id: col, value: String::new(), lane: None }));
        let _ = app.update(Message::EditChanged("Write tests".into()));
        let _ = app.update(Message::CommitEdit);
        assert_eq!(board(&app).columns[0].cards[0].title, "Write tests");
        assert!(app.toasts.items.last().unwrap().undo.is_some());
        assert!(matches!(&app.editing, Editing::NewCard { value, .. } if value.is_empty()), "the next card is ready");
        let _ = app.update(Message::CommitEdit);
        assert_eq!(app.editing, Editing::None, "Enter on an empty one ends it");
        assert_eq!(card_ids(&app, 0).len(), 1);
    }

    #[test]
    fn a_new_card_takes_its_details_and_is_kept_when_clicking_away() {
        let (_d, mut app) = test_app();
        let col = first_col(&app);
        let edit = || Message::StartEdit(Editing::NewCard { column_id: col.clone(), value: String::new(), lane: None });
        let p = board(&app).settings.priorities[0].id.clone();
        let _ = app.update(edit());
        let _ = app.update(Message::Detail(details::Pick::Priority(Some(p.clone()))));
        let _ = app.update(Message::EditChanged("a".into()));
        let _ = app.view();
        let _ = app.update(Message::LeaveEdit(app.edits));
        assert_eq!(app.editing, Editing::None);
        let a = board(&app).columns[0].cards[0].clone();
        assert_eq!((a.title.as_str(), a.priority), ("a", Some(p)));
        assert_eq!(app.toasts.items.len(), 1, "one change, one message");
        let _ = app.update(edit());
        assert_eq!(app.blank.priority, None, "the next one starts empty");
        let _ = app.update(Message::EditChanged("b".into()));
        app.open_card(a.id);
        assert_eq!(card_ids(&app, 0).len(), 2, "opening a card keeps it too");
        app.modal = Modal::None;
        let _ = app.update(edit());
        let _ = app.update(Message::LeaveEdit(app.edits));
        assert_eq!(card_ids(&app, 0).len(), 2);
    }

    #[test]
    fn empty_commit_sends_nothing() {
        let (_d, mut app) = test_app();
        let col = first_col(&app);
        let _ = app.update(Message::StartEdit(Editing::NewCard { column_id: col, value: String::new(), lane: None }));
        let _ = app.update(Message::EditChanged("   ".into()));
        let _ = app.update(Message::CommitEdit);
        assert!(card_ids(&app, 0).is_empty());
        assert!(app.toasts.items.is_empty());
        assert_eq!(app.editing, Editing::None);
    }

    #[test]
    fn rename_column_and_board() {
        let (_d, mut app) = test_app();
        let col = first_col(&app);
        let _ = app.update(Message::StartEdit(Editing::ColumnName { column_id: col, value: "Backlog".into() }));
        let _ = app.update(Message::CommitEdit);
        assert_eq!(board(&app).columns[0].name, "Backlog");
        let id = app.current.clone().unwrap();
        let _ = app.update(Message::StartEdit(Editing::BoardName { board_id: id, value: "Work".into() }));
        let _ = app.update(Message::CommitEdit);
        assert_eq!(board(&app).name, "Work");
        assert_eq!(app.boards[0].1, "Work");
    }

    #[test]
    fn add_column_flow() {
        let (_d, mut app) = test_app();
        let n = board(&app).columns.len();
        let _ = app.update(Message::StartEdit(Editing::NewColumn { value: "Review".into() }));
        let _ = app.update(Message::CommitEdit);
        assert_eq!(board(&app).columns.len(), n + 1);
        assert_eq!(board(&app).columns[n].name, "Review");
    }

    #[test]
    fn ctrl_z_then_redo() {
        let (_d, mut app) = test_app();
        add_card(&mut app, 0, "a");
        let _ = app.update(Message::Key(crate::app::keys::Action::Undo));
        assert!(card_ids(&app, 0).is_empty());
        let _ = app.update(Message::Key(crate::app::keys::Action::Redo));
        assert_eq!(card_ids(&app, 0).len(), 1);
    }

    #[test]
    fn undo_from_toast() {
        let (_d, mut app) = test_app();
        add_card(&mut app, 0, "a");
        let toast = app.toasts.items.last().unwrap().id;
        let _ = app.update(Message::UndoToast(toast));
        assert!(card_ids(&app, 0).is_empty());
    }

    #[test]
    fn undo_refusal_shows_toast() {
        let (_d, mut app) = test_app();
        let _ = app.update(Message::Key(crate::app::keys::Action::Undo));
        assert!(app.toasts.items.last().unwrap().error);

        let id = add_card(&mut app, 0, "a");
        let check = |done| Op::UpdateCard {
            card_id: id.clone(),
            patch: CardPatch { checklist: Some(vec![ChecklistItem::new("x".into(), done)]), ..Default::default() },
        };
        let first = app.run_op(check(false)).unwrap();
        app.run_op(check(true)).unwrap();
        let n = app.toasts.items.len();
        app.undo_entry(app.current.clone().unwrap(), first.id);
        let last = app.toasts.items.last().unwrap();
        assert_eq!(app.toasts.items.len(), n + 1);
        assert!(last.error && last.text.contains("changed again"), "{}", last.text);
    }

    #[test]
    fn deleted_board_falls_back_to_first() {
        let (_d, mut app) = test_app();
        let first = app.current.clone().unwrap();
        new_board(&mut app);
        let second = app.current.clone().unwrap();
        assert_ne!(first, second);
        let _ = app.update(Message::DeleteBoard(second));
        assert_eq!(app.current.as_deref(), Some(first.as_str()));
        assert_eq!(app.boards.len(), 1);
        assert!(app.toasts.items.last().unwrap().undo.is_some());
    }

    #[test]
    fn deleting_the_last_board_shows_no_board_and_undo_brings_it_back() {
        let (_d, mut app) = test_app();
        let only = app.current.clone().unwrap();
        let _ = app.update(Message::DeleteBoard(only.clone()));
        assert!(app.boards.is_empty() && app.ctx.is_none() && app.current.is_none());
        let _ = app.view();
        let toast = app.toasts.items.last().unwrap().id;
        let _ = app.update(Message::UndoToast(toast));
        assert_eq!(app.current, Some(only));
    }

    #[test]
    fn a_board_gets_a_color_and_goes_back_to_its_own() {
        let (_d, mut app) = test_app();
        let id = app.current.clone().unwrap();
        let own = app.glances[&id].color.clone();
        let _ = app.update(Message::OpenPicker(PickTarget::Board(id.clone())));
        let other = *PALETTE.iter().find(|c| **c != own).unwrap();
        let _ = app.update(Message::Color(color_picker::Msg::Palette(other)));
        assert_eq!((app.glances[&id].color.as_str(), board(&app).color.as_deref()), (other, Some(other)));
        let _ = app.update(Message::Color(color_picker::Msg::Clear));
        assert_eq!((app.glances[&id].color.as_str(), board(&app).color.as_deref()), (own.as_str(), None));
    }

    #[test]
    fn the_list_counts_the_cards() {
        let (_d, mut app) = test_app();
        let id = app.current.clone().unwrap();
        assert_eq!(app.glances[&id].note, "No cards yet");
        add_card(&mut app, 0, "a");
        add_card(&mut app, 2, "b");
        assert_eq!(app.glances[&id].note, "1 to do, 1 done");
    }

    #[test]
    fn select_board_reports_backup() {
        let (_d, mut app) = test_app();
        let id = app.current.clone().unwrap();
        let _ = app.update(Message::StartEdit(Editing::BoardName { board_id: id.clone(), value: "Q".into() }));
        let _ = app.update(Message::CommitEdit);
        std::fs::write(app.store.board_dir(&id).join("board.json"), b"{").unwrap();
        app.select_board(id);
        assert!(app.toasts.items.last().unwrap().text.contains("damaged"));
    }
}

#[cfg(test)]
mod disk_reload {
    use super::tests::{add_card, board, card_ids, test_app};
    use super::*;
    use watch::DiskEvent;

    fn claude(app: &App) -> Store {
        Store::open(app.store.data_dir().to_path_buf(), Author::Claude).unwrap()
    }
    fn disk(app: &mut App) {
        let id = app.current.clone().unwrap();
        let _ = app.update(Message::Disk(vec![DiskEvent::Board(id)]));
    }

    #[test]
    fn own_write_is_silent() {
        let (_d, mut app) = test_app();
        let a = add_card(&mut app, 0, "a");
        let toasts = app.toasts.items.len();
        disk(&mut app);
        assert_eq!(app.toasts.items.len(), toasts);
        assert_eq!(app.anims.seen(&a, Instant::now()).wash, 0.0);
    }

    #[test]
    fn claude_change_fades_over_and_toasts_with_undo() {
        let (_d, mut app) = test_app();
        let a = add_card(&mut app, 0, "a");
        disk(&mut app);
        let id = app.current.clone().unwrap();
        let to = board(&app).columns[1].id.clone();
        claude(&app).execute(&id, Op::MoveCard { card_id: a.clone(), to_column: to, to_index: 0 }).unwrap();
        disk(&mut app);
        assert_eq!(card_ids(&app, 0), std::slice::from_ref(&a), "fading out first");
        std::thread::sleep(anim::FADE_OUT);
        let _ = app.update(Message::Frame);
        assert_eq!(card_ids(&app, 1), std::slice::from_ref(&a));
        assert_eq!(app.anims.landing(&a, Instant::now()), None, "Claude's moves stay quiet");
        let seen = app.anims.seen(&a, Instant::now());
        assert!(seen.hidden > 0.0 && seen.wash > 0.0, "{seen:?}");
        let t = app.toasts.items.last().unwrap().clone();
        assert!(t.text.starts_with("AI: "), "{}", t.text);
        let _ = app.update(Message::UndoToast(t.id));
        assert_eq!(card_ids(&app, 0), [a]);
    }

    #[test]
    fn unreadable_prefs_keep_claude_settings() {
        let (_d, mut app) = test_app();
        let id = app.current.clone().unwrap();
        app.prefs.mcp.hidden_boards = vec![id.clone()];
        app.prefs.save(&app.prefs_dir).unwrap();
        let dir = app.store.data_dir().to_path_buf();
        std::fs::write(dir.join("prefs.json"), "{ damaged").unwrap();
        std::fs::remove_file(dir.join("prefs.json.bak")).ok();
        let _ = app.update(Message::Disk(vec![DiskEvent::Prefs]));
        assert_eq!(app.prefs.mcp.hidden_boards, vec![id]);
    }

    #[test]
    fn outside_change_is_grey_without_undo() {
        let (_d, mut app) = test_app();
        add_card(&mut app, 0, "a");
        disk(&mut app);
        let id = app.current.clone().unwrap();
        let path = app.store.board_dir(&id).join("board.json");
        let text = std::fs::read_to_string(&path).unwrap().replace("\"a\"", "\"renamed\"");
        std::fs::write(&path, text).unwrap();
        disk(&mut app);
        assert_eq!(board(&app).columns[0].cards[0].title, "renamed");
        let t = app.toasts.items.last().unwrap();
        assert_eq!(t.text, "Changed outside the app");
        assert!(t.undo.is_none() && !t.error);
    }

    #[test]
    fn reload_waits_for_drag() {
        let (_d, mut app) = test_app();
        let a = add_card(&mut app, 0, "a");
        let b = add_card(&mut app, 0, "b");
        disk(&mut app);
        let id = app.current.clone().unwrap();
        let _ = app.update(Message::Drag(drag::Event::Press(drag::Item::Card { id: a.clone(), from_col: 0, from_idx: 0 })));
        let _ = app.update(Message::CursorMoved(Point::new(0.0, 0.0)));
        let _ = app.update(Message::CursorMoved(Point::new(30.0, 0.0)));
        assert!(!app.drag.is_idle());
        claude(&app).execute(&id, Op::UpdateCard { card_id: b.clone(), patch: CardPatch { title: Some("B!".into()), ..Default::default() } }).unwrap();
        disk(&mut app);
        assert_eq!(board(&app).columns[0].cards[1].title, "b", "no reload mid-drag");
        let _ = app.update(Message::Drag(drag::Event::HoverCard { col: 1, idx: 0, y: 10.0, height: 60.0, lane: None }));
        let _ = app.update(Message::Drag(drag::Event::Release));
        assert_eq!(card_ids(&app, 1), [a], "the drop landed");
        assert_eq!(board(&app).columns[0].cards[0].title, "B!", "Claude's change applied after the drop");
    }
}

/// Fills `KANBAN_SEED_DIR` with a demo board for manual checks:
/// `KANBAN_SEED_DIR=<dir> cargo test -p kanban seed_demo -- --ignored`
#[cfg(test)]
#[test]
#[ignore]
fn seed_demo() {
    use kanban_core::model::{ChecklistItem, Comment};
    use kanban_core::ops::CardPatch;
    let dir = PathBuf::from(std::env::var("KANBAN_SEED_DIR").expect("set KANBAN_SEED_DIR"));
    let (mut app, _) = App::open(dir.clone(), dir);
    app.make_board("My board", Template::Simple).unwrap();
    let s = app.ctx.as_ref().unwrap().board.settings.clone();
    let titles = [
        ["Set up CI", "Write README", "Pick icon set", "Plan stage 3"],
        ["Board UI", "Drag and drop", "Color picker", "Undo toasts"],
        ["Core storage", "Activity log", "Presets", "Two-process test"],
    ];
    for (col, list) in titles.iter().enumerate() {
        for (i, title) in list.iter().enumerate() {
            let id = tests::add_card(&mut app, col, title);
            let patch = CardPatch {
                description: (i % 2 == 0).then(|| "Some longer notes about this card.\nSecond line of notes.\nThird line.".into()),
                card_type: Some(s.types.get(i % s.types.len()).map(|e| e.id.clone())),
                priority: Some(s.priorities.get((i + col) % s.priorities.len()).map(|e| e.id.clone())),
                tags: Some(s.tags.iter().take(i % 3).map(|e| e.id.clone()).collect()),
                due: (i == 1).then(|| Some(jiff::ZonedDateTime::now().date().saturating_add(jiff::Span::new().days(col as i64 - 1)))),
                checklist: (i == 2).then(|| vec![ChecklistItem::new("a".into(), true), ChecklistItem::new("b".into(), false)]),
                color: (i == 3 && col == 1).then(|| Some("cyan".into())),
                ..Default::default()
            };
            app.run_op(Op::UpdateCard { card_id: id.clone(), patch }).unwrap();
            if i == 0 {
                let c = Comment { id: new_id(), author: Author::Claude, text: "Looks good".into(), at: jiff::Timestamp::now(), who: None };
                app.run_op(Op::AddComment { card_id: id, comment: c }).unwrap();
            }
        }
    }
    let col = app.ctx.as_ref().unwrap().board.columns[1].id.clone();
    app.run_op(Op::UpdateColumn { column_id: col, patch: ColumnPatch { wip_limit: Some(Some(4)), ..Default::default() } });
    app.store.create_from("Personal", Template::Week).unwrap();
}

/// Final review fixes.
#[cfg(test)]
mod review_fixes {
    use super::tests::{add_card, board, new_board, test_app};
    use super::*;

    #[test]
    fn unreadable_board_is_skipped_not_replaced() {
        let (d, mut app) = test_app();
        let first = app.current.clone().unwrap();
        new_board(&mut app);
        let second = app.current.clone().unwrap();
        for f in std::fs::read_dir(app.store.board_dir(&first)).unwrap().flatten() {
            if f.file_name().to_string_lossy().starts_with("board.json") {
                std::fs::write(f.path(), b"garbage").unwrap();
            }
        }
        let app = App::open(d.path().to_path_buf(), d.path().to_path_buf()).0;
        assert_eq!(app.boards.iter().map(|b| b.0.clone()).collect::<Vec<_>>(), std::slice::from_ref(&second));
        assert_eq!(app.current.as_deref(), Some(second.as_str()));
        assert!(app.toasts.items.iter().any(|t| t.error));
        let again = App::open(d.path().to_path_buf(), d.path().to_path_buf()).0;
        assert_eq!(again.boards.len(), 1, "no extra My board on relaunch");
    }

    #[test]
    fn shortcuts_ignored_while_a_menu_is_open() {
        let (_d, mut app) = test_app();
        add_card(&mut app, 0, "a");
        let col = board(&app).columns[0].id.clone();
        let _ = app.update(Message::Menu(menus::Msg::Toggle(menus::MenuId::Column(col))));
        let _ = app.update(Message::RawKey(keyboard::Key::Character("z".into()), keyboard::Modifiers::CTRL));
        assert_eq!(board(&app).columns[0].cards.len(), 1);
    }

    #[test]
    fn new_board_focuses_its_name() {
        let (_d, mut app) = test_app();
        let task = app.update(Message::AddBoard);
        assert!(task.units() > 0);
    }

    /// What the whole window looks like and answers.
    fn ui(app: &App) -> iced_test::Simulator<'_, Message> {
        iced_test::Simulator::with_size(iced::Settings { default_font: iced::Font::with_name("Segoe UI"), ..Default::default() }, app.size, app.view())
    }

    fn claude(app: &App) -> Store {
        Store::open(app.store.data_dir().to_path_buf(), Author::Claude).unwrap()
    }

    /// Nothing can be saved to the open board until the returned function ran.
    fn break_saving(app: &App) -> impl FnOnce() + use<> {
        let dir = app.store.board_dir(app.current.as_ref().unwrap());
        let (file, kept) = (dir.join("board.json"), dir.join("kept"));
        std::fs::rename(&file, &kept).unwrap();
        for f in std::fs::read_dir(&dir).unwrap().flatten().filter(|f| f.file_name().to_string_lossy().starts_with("board.json")) {
            std::fs::remove_file(f.path()).unwrap();
        }
        std::fs::create_dir(&file).unwrap();
        move || {
            std::fs::remove_dir(&file).unwrap();
            std::fs::rename(&kept, &file).unwrap();
        }
    }

    /// What a real right click on `words` asks for, done.
    fn right_click(app: &mut App, words: &str) {
        let at = ui(app).find(words).unwrap_or_else(|e| panic!("{words}: {e}")).bounds().center();
        right_click_at(app, at);
    }

    fn right_click_at(app: &mut App, at: iced::Point) {
        app.menu = None;
        let messages: Vec<_> = {
            let mut ui = ui(app);
            ui.point_at(at);
            let _ = ui.simulate([Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right)), Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Right))]);
            ui.into_messages().collect()
        };
        for m in messages {
            let _ = app.update(m);
        }
    }

    fn labels(app: &App) -> Vec<String> {
        let id = &app.menu.as_ref().expect("a menu").id;
        app.menu_groups(id).into_iter().flat_map(|g| g.strips).map(|s| format!("{}{}", if s.press.is_none() && s.steps.is_none() { "-" } else { "" }, s.label)).collect()
    }

    #[test]
    fn right_clicks_open_menus() {
        use menus::{MenuId, Target};
        let (_d, mut app) = test_app();
        anim::set_on(false);
        app.size = iced::Size::new(1280.0, 800.0);
        let card = add_card(&mut app, 0, "Buy milk");
        let cols: Vec<_> = board(&app).columns.iter().map(|c| (c.id.clone(), c.name.clone())).collect();
        let (id, name) = app.boards[0].clone();
        let space = |lane| Target::Space { column: cols[1].0.clone(), lane };
        for (words, want) in [("Buy milk", Target::Card(card)), (cols[1].1.as_str(), Target::Column(cols[1].0.clone())), (&name, Target::Board(id)), ("No cards yet", space(None))] {
            right_click(&mut app, words);
            let open = app.menu.take().unwrap_or_else(|| panic!("{words}: no menu"));
            assert_eq!(open.id, MenuId::Context(want));
            assert!(open.point.x > 0.0 && open.point.y > 0.0, "{words}: it opens at the pointer");
        }
        // Beside the columns.
        right_click_at(&mut app, iced::Point::new(1270.0, 700.0));
        assert_eq!(app.menu.as_ref().map(|m| &m.id), Some(&MenuId::Context(Target::Empty)));
        let _ = app.update(Message::Menu(menus::Msg::Pick(Box::new(Message::Menu(menus::Msg::Toggle(MenuId::View))))));
        assert!(app.menu_open(&MenuId::View), "one menu opens the next");
        app.menu = None;
        // In a lane, the new card goes into that lane.
        let lane = Some(board(&app).settings.priorities[0].id.clone());
        let _ = app.update(Message::Context(space(Some(lane.clone()))));
        assert_eq!(labels(&app)[0], "Add a card");
        let add = app.menu_groups(&MenuId::Context(space(Some(lane.clone())))).remove(0).strips.remove(0).press.unwrap();
        let _ = app.update(add);
        assert!(matches!(&app.editing, Editing::NewCard { lane: l, .. } if *l == Some(lane)));
    }

    #[test]
    fn right_clicks_in_docs_know_the_page_the_line_and_the_file() {
        use menus::{MenuId, Target};
        let (_d, mut app) = test_app();
        anim::set_on(false);
        app.size = iced::Size::new(1280.0, 800.0);
        let files = kanban_core::ops::files::files_dir(&app.ctx.as_ref().unwrap().docs_dir);
        std::fs::create_dir_all(&files).unwrap();
        std::fs::write(files.join("trip.mp4"), b"x").unwrap();
        for (t, text) in [("One", "some words\n\n![[trip.mp4]]\n"), ("Two", "x")] {
            app.run_op(Op::WriteDoc { title: t.into(), text: Some(text.into()) }).unwrap();
        }
        let _ = app.update(Message::Tab(BoardTab::Docs));
        app.refresh_docs();
        let _ = app.update(Message::Docs(docs::Msg::List(true)));
        right_click(&mut app, "Two");
        assert_eq!(labels(&app), ["Open", "New page", "Rename", "Color and icon", "Move to folder…", "Show in Explorer", "Delete"]);
        right_click(&mut app, "trip.mp4");
        assert_eq!(labels(&app), ["Open", "Delete"]);
        let _ = app.update(Message::Docs(docs::Msg::Open("One".into())));
        let _ = app.update(Message::Docs(docs::Msg::Loaded(files.join("trip.mp4"), crate::media::Loaded::Broken("odd kind".into()))));
        right_click(&mut app, "Opens in your video player");
        assert_eq!(labels(&app), ["Remove from page"]);
        // A line of text gets the keyboard, and its own choices.
        let at = line(&app, 0);
        right_click_at(&mut app, at);
        let want = Target::Text { block: Some(0), selected: false };
        assert_eq!(app.menu.as_ref().map(|m| &m.id), Some(&MenuId::Context(want)));
        assert_eq!(app.docs.open.as_ref().unwrap().focus, Some(0));
        assert_eq!(labels(&app), ["-Cut", "-Copy", "Paste", "Select all", "Link a card or page", "Link a file", "Link a folder", "Turn into…", "Remove from page"]);
        let _ = app.update(Message::Docs(docs::Msg::Editor(docs::editor::Msg::Edit(0, iced::widget::text_editor::Action::SelectAll))));
        app.menu = None;
        let field = crate::widgets::right_click::Field { id: Some(docs::editor::block_id(0).into()), selected: None };
        let _ = app.update(Message::Field(field));
        assert_eq!(labels(&app), ["Cut", "Copy", "Paste", "Select all", "Link a card or page", "Link a file", "Link a folder", "Make it a link", "Turn into…", "Remove from page"]);
        // Deleting from the page brings out the list, which asks first.
        let _ = app.update(Message::Docs(docs::Msg::AskDelete("One".into())));
        assert!(app.docs.list_open && app.docs.pages.len() == 2);
    }

    /// The middle of a page's line.
    fn line(app: &App, i: usize) -> iced::Point {
        ui(app).find(iced::widget::Id::from(docs::editor::block_id(i))).unwrap().bounds().center()
    }

    #[test]
    fn every_menu_icon_exists() {
        for name in ["scissors", "copy", "clipboard-paste", "square-dashed-text", "link", "shapes", "trash-2", "external-link", "file-text", "globe", "square-check", "expand", "image", "plus", "pencil", "columns-3", "settings-2"] {
            assert!(crate::icons::builtin(name).is_some(), "{name}");
        }
    }

    #[test]
    fn a_click_on_another_add_card_opens_that_one() {
        let (_d, mut app) = test_app();
        anim::set_on(false);
        app.size = iced::Size::new(1280.0, 800.0);
        let cols: Vec<_> = board(&app).columns.iter().map(|c| c.id.clone()).collect();
        for (open, words) in [(1, "+ Add card"), (0, "New board")] {
            let _ = app.update(Message::StartEdit(Editing::NewCard { column_id: cols[open].clone(), value: String::new(), lane: None }));
            let messages: Vec<_> = {
                let mut ui = ui(&app);
                ui.click(words).unwrap();
                ui.into_messages().collect()
            };
            for m in messages {
                let _ = app.update(m);
            }
            match (&app.editing, open) {
                (Editing::NewCard { column_id, .. }, 1) => assert_eq!(*column_id, cols[0]),
                (Editing::NewBoard { .. }, 0) => {}
                e => panic!("{words}: {e:?}"),
            }
        }
    }

    #[test]
    fn a_menu_closes_when_its_page_or_board_changes_under_it() {
        let (_d, mut app) = test_app();
        app.run_op(Op::WriteDoc { title: "P".into(), text: Some("a\n\n```rust\nb\n```\n".into()) }).unwrap();
        let _ = app.update(Message::Tab(BoardTab::Docs));
        let _ = app.update(Message::Docs(docs::Msg::Open("P".into())));
        let id = app.current.clone().unwrap();
        for text in ["b\n\n```python\nb\n```\n\nc\n", "only text\n"] {
            let _ = app.update(Message::Menu(menus::Msg::Toggle(menus::MenuId::Lang(1))));
            assert!(app.menu.is_some());
            claude(&app).execute(&id, Op::WriteDoc { title: "P".into(), text: Some(text.into()) }).unwrap();
            let _ = app.update(Message::Disk(vec![watch::DiskEvent::Board(id.clone())]));
            assert!(app.menu.is_none(), "{text}");
        }
        new_board(&mut app);
        let _ = app.update(Message::Menu(menus::Msg::Toggle(menus::MenuId::Context(menus::Target::Board(id.clone())))));
        assert!(app.menu.is_some());
        std::fs::remove_dir_all(app.store.board_dir(&id)).unwrap();
        let _ = app.update(Message::Disk(vec![watch::DiskEvent::Boards]));
        let _ = app.update(Message::Disk(vec![watch::DiskEvent::Board(id)]));
        assert!(app.menu.is_none());
    }

    #[test]
    fn what_could_not_be_saved_is_tried_again_and_kept() {
        let (_d, mut app) = test_app();
        let a = add_card(&mut app, 0, "a");
        let _ = app.update(Message::OpenPicker(PickTarget::Card(a.clone())));
        let pick = |app: &mut App| drop(app.update(Message::Color(color_picker::Msg::Palette("cyan"))));
        let mend = break_saving(&app);
        pick(&mut app);
        mend();
        pick(&mut app);
        let saved = app.store.load_board(app.current.as_ref().unwrap()).unwrap().board;
        assert_eq!(saved.columns[0].cards[0].color.as_deref(), Some("cyan"));

        // The card's window stays when it can't be archived.
        app.modal = Modal::None;
        app.open_card(a.clone());
        let mend = break_saving(&app);
        let _ = app.update(Message::Card(card_editor::Msg::Archive));
        assert!(matches!(app.modal, Modal::CardEditor(_)));
        mend();
        let _ = app.update(Message::Card(card_editor::Msg::Archive));
        assert!(matches!(app.modal, Modal::None));

        // So does a new card.
        let col = board(&app).columns[0].id.clone();
        let _ = app.update(Message::StartEdit(Editing::NewCard { column_id: col, value: "typed".into(), lane: None }));
        let mend = break_saving(&app);
        let _ = app.update(Message::LeaveEdit(app.edits));
        assert!(matches!(&app.editing, Editing::NewCard { value, .. } if value == "typed"), "{:?}", app.editing);
        mend();
        let _ = app.update(Message::LeaveEdit(app.edits));
        assert_eq!(board(&app).columns[0].cards.last().unwrap().title, "typed");
    }

    #[test]
    fn closing_saves_what_is_being_typed() {
        let close = || Message::Window(titlebar::Msg::Close);
        let (_d, mut app) = test_app();
        let col = board(&app).columns[0].id.clone();
        let edit = Message::StartEdit(Editing::NewCard { column_id: col, value: "typed".into(), lane: None });
        let _ = app.update(edit.clone());
        assert!(app.update(close()).units() > 0);
        assert_eq!(board(&app).columns[0].cards[0].title, "typed");
        let _ = app.update(edit);
        let _mend = break_saving(&app);
        assert_eq!(app.update(close()).units(), 0, "held up once");
        assert!(app.update(close()).units() > 0, "but never locked in");
    }

    #[test]
    fn the_second_of_two_quick_moves_lands_in_its_own_column() {
        let (_d, mut app) = test_app();
        app.anims.enabled = true;
        let a = add_card(&mut app, 0, "a");
        app.selected = Some(a.clone());
        for last in [false, true] {
            let _ = app.update(Message::Key(Action::Move(Dir::Right)));
            assert_eq!(app.anims.landing(&a, Instant::now()).unwrap().last, last);
        }
    }

    #[test]
    fn a_dropped_cards_column_lights_up_when_it_has_landed() {
        let mut a = anim::Anims::with_enabled(true);
        let t = Instant::now();
        a.start_fall("k".into(), iced::Vector::ZERO, t);
        a.land("k".into(), "c".into(), Color::WHITE, false, t + Duration::from_millis(2));
        assert_eq!(a.glow("c", t + Duration::from_millis(100)), 0.0);
        assert!(a.glow("c", t + Duration::from_millis(160)) > 0.9);
    }

    #[test]
    fn board_settings_can_all_be_reached_in_a_small_window() {
        let (_d, mut app) = test_app();
        anim::set_on(false);
        app.size = iced::Size::new(480.0, 400.0);
        let _ = app.update(Message::OpenSettings);
        for n in 0..12 {
            let _ = app.update(Message::Settings(settings::Msg::NewName(format!("p{n}"))));
            let _ = app.update(Message::Settings(settings::Msg::Add));
        }
        let mut ui = ui(&app);
        assert!(ui.find("Software").unwrap().bounds().height > 10.0);
    }
}
