//! The application: state, messages, update and view.
pub mod alerts;
pub mod anim;
pub mod board_view;
pub mod activity_panel;
pub mod archive_view;
pub mod docs;
pub mod card_editor;
pub mod connect;
pub mod filter_bar;
pub mod fit;
pub mod menus;
pub mod top_bar;
pub mod drag;
pub mod keys;
pub mod preferences;
pub mod settings;
pub mod sidebar;
pub mod titlebar;
pub mod reload;
pub mod watch;
pub mod toasts;

use crate::theme;
use crate::icons;
use iced::widget::{Space, button, center, column, container, float, mouse_area, opaque, pin, row, stack, text};
use iced::{Alignment, Element, Event, Fill, Point, Subscription, Task, Vector, keyboard, mouse, window};
use kanban_core::activity::ActivityEntry;
use kanban_core::ids::new_id;
use kanban_core::model::{Author, Card, Column, EntryKind, PALETTE};
use crate::prefs::Prefs;
use crate::widgets::{color_picker, icon_picker};
use kanban_core::ops::{BoardCtx, CardPatch, ColumnPatch, Op};
use kanban_core::presets::Preset;
use kanban_core::store::{Store, StoreError};
use anim::Anims;
use drag::{Drag, Item, Outcome, Target};
use keys::{Action, Dir};
use std::collections::HashMap;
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
}

impl Editing {
    fn value_mut(&mut self) -> Option<&mut String> {
        match self {
            Editing::None => None,
            Editing::ColumnName { value, .. }
            | Editing::BoardName { value, .. }
            | Editing::NewCard { value, .. }
            | Editing::NewColumn { value } => Some(value),
        }
    }
}

/// What the color and icon panel changes. Cards and the accent only have a color, boards only an icon.
#[derive(Debug, Clone, PartialEq)]
pub enum PickTarget {
    /// The app-wide accent (Preferences).
    Accent,
    Board(String),
    Column(String),
    Card(String),
    Entry(EntryKind, String),
}

/// Boards, columns and entries (on any board, readable ones) that show this icon.
fn icon_uses(store: &Store, icon_ref: &str) -> usize {
    let Ok((boards, _)) = store.list_boards_lenient() else { return 0 };
    let is = |i: &Option<String>| i.as_deref() == Some(icon_ref);
    boards
        .iter()
        .filter_map(|(id, _)| store.load_board(id).ok())
        .map(|ctx| {
            let b = ctx.board;
            let entries = [EntryKind::Type, EntryKind::Priority, EntryKind::Tag].iter().flat_map(|k| b.settings.list(*k).iter()).filter(|e| is(&e.icon)).count();
            usize::from(is(&b.icon)) + b.columns.iter().filter(|c| is(&c.icon)).count() + entries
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
    Connect(connect::State),
    Preferences(preferences::State),
}

pub struct App {
    pub store: Store,
    /// Where `prefs.json` lives (not the data folder).
    pub prefs_dir: PathBuf,
    /// (id, name) in sidebar order.
    pub boards: Vec<(String, String)>,
    pub current: Option<String>,
    pub ctx: Option<BoardCtx>,
    pub selected: Option<String>,
    pub editing: Editing,
    pub toasts: Toasts,
    pub drag: Drag,
    pub anims: Anims,
    /// Last cursor position in window coordinates (tracked only while a drag is active).
    pub cursor: Point,
    pub card_heights: HashMap<String, f32>,
    /// The card or board row under the pointer.
    pub hovered: Option<String>,
    pub modal: Modal,
    pub prefs: Prefs,
    /// The window's size; the layout follows it (`fit`).
    pub size: iced::Size,
    /// The sidebar is open over the board (narrow windows only).
    pub sidebar_open: bool,
    /// The window is maximized (title bar shows "restore", resize edges hide).
    pub maximized: bool,
    /// The open menu: a right-click menu, a dropdown, or one of the top bar's.
    pub menu: Option<menus::Open>,
    pub bar: top_bar::Bar,
    /// The newest activity entry seen for the current board.
    pub last_entry: Option<String>,
    /// A disk change arrived mid-drag or mid-edit; apply it once that ends.
    pub reload_pending: bool,
    pub mcp_status: crate::mcp::status::McpStatus,
    /// `%APPDATA%` and `%LOCALAPPDATA%` (replaced in tests).
    pub claude_dirs: (PathBuf, PathBuf),
    /// Search text and filters for the open board; cleared when switching boards.
    pub filter: kanban_core::search::Filter,
    /// The search field has the keyboard (iced can't be asked, so this tracks focus moves we make or see).
    pub search_focused: bool,
    pub tab: BoardTab,
    /// The archived card whose "Delete forever?" confirmation is showing.
    pub purge_ask: Option<String>,
    pub activity_open: bool,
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
}

#[derive(Debug, Clone)]
pub enum Message {
    AddBoard,
    DeleteBoard(String),
    StartEdit(Editing),
    EditChanged(String),
    CommitEdit,
    DeleteCard(String),
    UndoToast(u64),
    DismissToast(u64),
    Tick(Instant),
    Drag(drag::Event),
    CursorMoved(Point),
    /// Only wakes `view` while something animates.
    Frame,
    CardSize(String, f32),
    Hover(String),
    Unhover(String),
    RawKey(keyboard::Key, keyboard::Modifiers),
    Key(keys::Action),
    Card(card_editor::Msg),
    OpenPicker(PickTarget),
    Color(color_picker::Msg),
    Icon(icon_picker::Msg),
    OpenSettings,
    Settings(settings::Msg),
    SetWip(String, Option<u32>),
    ArchiveColumn(String),
    DeleteColumn(String),
    Window(titlebar::Msg),
    /// A right-click.
    Context(menus::Target),
    Menu(menus::Msg),
    Bar(top_bar::Msg),
    /// Pointer position, tracked only while over something right-clickable.
    Pointer(Point),
    OpenCard(String),
    MoveCardTo(String, String),
    ArchiveCard(String),
    CloseModal,
    OpenConnect,
    Connect(connect::Msg),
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
    /// Shows or hides the sidebar in a narrow window.
    Sidebar(bool),
    ToggleLane(Option<String>),
    /// Files changed in the data folder.
    Disk(Vec<watch::DiskEvent>),
}

/// Runs slow work off the UI thread. `None` if it crashed.
async fn blocking<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    tokio::task::spawn_blocking(work).await.ok()
}

impl App {
    pub fn boot() -> (App, Task<Message>) {
        let (mut app, task) = App::start(std::env::var_os("KANBAN_DATA_DIR"), crate::paths::prefs_dir());
        app.apply_look();
        app.check_due(jiff::ZonedDateTime::now().datetime());
        let alerts = app.flush_alerts();
        (app, Task::batch([task, alerts]))
    }

    /// Opens the data folder the prefs name (or `env`'s); a saved folder that's gone falls back to the default, with a notice.
    pub fn start(env: Option<std::ffi::OsString>, prefs_dir: PathBuf) -> (App, Task<Message>) {
        let (dir, missing) = crate::paths::resolve_data_dir(env, &prefs_dir);
        let (mut app, task) = App::open(dir, prefs_dir);
        if let Some(m) = missing {
            app.error(format!("Data folder {} wasn't found or can't be written; showing the default folder.", m.display()));
        }
        (app, task)
    }

    /// Shows the boards in `folder` (`None`: the default) and remembers the choice. Boards aren't moved.
    pub fn switch_data_folder(&mut self, folder: Option<PathBuf>) -> Result<(), String> {
        if !self.leave_doc() {
            return Err("The open page has unsaved typing".into());
        }
        let dir = folder.clone().unwrap_or_else(|| self.prefs_dir.clone());
        let choice = folder.filter(|f| *f != self.prefs_dir);
        let same_folder = dir == self.store.data_dir();
        if same_folder && self.prefs.data_folder == choice {
            return Ok(());
        }
        crate::paths::writable(&dir).map_err(|e| format!("Kanban can't use {}: {e}", dir.display()))?;
        let mut prefs = self.prefs.clone();
        prefs.data_folder = choice;
        prefs.save(&self.prefs_dir).map_err(|e| format!("Couldn't save the choice: {e}"))?;
        // Already showing it (e.g. after falling back from a missing folder): only the choice changes.
        if same_folder {
            self.prefs = prefs;
            return Ok(());
        }
        let (mut app, _) = App::open(dir, self.prefs_dir.clone());
        app.modal = std::mem::take(&mut self.modal);
        *self = app;
        self.check_due(jiff::ZonedDateTime::now().datetime());
        Ok(())
    }

    /// Makes the saved theme, accent and text size the active look.
    pub fn apply_look(&self) {
        let accent = self.prefs.accent.as_deref().map(theme::resolve);
        theme::apply(self.prefs.theme, accent, self.prefs.text_size);
        anim::set_on(self.prefs.animations);
    }

    pub fn open(dir: PathBuf, prefs_dir: PathBuf) -> (App, Task<Message>) {
        let prefs = Prefs::load(&prefs_dir);
        let store = Store::open(dir, Author::User).expect("open data folder");
        let mut app = App {
            store,
            prefs_dir,
            boards: Vec::new(),
            current: None,
            ctx: None,
            selected: None,
            editing: Editing::None,
            toasts: Toasts::default(),
            drag: Drag::default(),
            anims: Anims::with_enabled(prefs.animations),
            cursor: Point::ORIGIN,
            card_heights: HashMap::new(),
            hovered: None,
            modal: Modal::None,
            prefs,
            size: fit::DEFAULT,
            sidebar_open: false,
            maximized: false,
            menu: None,
            bar: Default::default(),
            last_entry: None,
            reload_pending: false,
            mcp_status: crate::mcp::status::McpStatus::default(),
            claude_dirs: connect::claude_dirs(),
            filter: Default::default(),
            search_focused: false,
            tab: BoardTab::Board,
            docs: Default::default(),
            alerts: Default::default(),
            purge_ask: None,
            activity_open: false,
            log: Vec::new(),
            log_undoable: Default::default(),
            collapsed: Default::default(),
        };
        app.mcp_status = crate::mcp::status::load(app.store.data_dir());
        app.refresh_boards();
        for (id, _) in &app.boards {
            let _ = app.store.trim_activity(id);
        }
        app.select_fallback();
        app.start_alerts();
        (app, Task::none())
    }

    /// Reload the sidebar list. Returns the ids of boards that couldn't be read,
    /// or `None` when the list itself couldn't be read.
    fn refresh_boards(&mut self) -> Option<Vec<String>> {
        match self.store.list_boards_lenient() {
            Ok((b, bad)) => {
                self.boards = b;
                Some(bad)
            }
            Err(e) => {
                self.error(e);
                None
            }
        }
    }

    /// Select the first board, creating "My board" only when there truly is none.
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
        if self.boards.is_empty() && unreadable.is_empty() {
            match self.store.create_board("My board", Preset::Software) {
                Ok(_) => {
                    self.refresh_boards();
                }
                Err(e) => return self.error(e),
            }
        }
        if let Some((id, _)) = self.boards.first().cloned() {
            self.select_board(id);
        }
    }

    fn select_board(&mut self, id: String) {
        if !self.leave_doc() {
            return;
        }
        match self.store.load_board_checked(&id) {
            Ok((ctx, from_backup)) => {
                if from_backup {
                    let msg = format!("“{}” was damaged on disk; loaded the last good copy", ctx.board.name);
                    self.toasts.push(msg, None, true, Instant::now());
                }
                self.set_ctx(ctx);
                self.last_entry = self.newest_entry(&id);
                self.current = Some(id);
                self.sidebar_open = false;
                self.selected = None;
                self.editing = Editing::None;
                self.filter = Default::default();
                self.tab = BoardTab::Board;
                self.purge_ask = None;
                self.docs = Default::default();
                self.refresh_docs();
            }
            Err(e) => self.error(e),
        }
    }

    fn activity(&self, board_id: &str) -> Vec<ActivityEntry> {
        kanban_core::activity::read(&self.store.activity_path(board_id)).unwrap_or_default()
    }

    fn newest_entry(&self, board_id: &str) -> Option<String> {
        self.activity(board_id).last().map(|e| e.id.clone())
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
                    let mut all = vec![DiskEvent::Boards, DiskEvent::Status, DiskEvent::Prefs];
                    all.extend(self.current.clone().map(DiskEvent::Board));
                    self.on_disk(all);
                }
                DiskEvent::Boards => {
                    self.refresh_boards();
                    if self.current.as_ref().is_some_and(|c| !self.boards.iter().any(|(id, _)| id == c)) {
                        self.select_fallback();
                    }
                }
                DiskEvent::Status => self.mcp_status = crate::mcp::status::load(self.store.data_dir()),
                // Only Claude's access settings; UI prefs aren't overwritten mid-session.
                // An unreadable file keeps what's in memory, so the next save doesn't write defaults over it.
                DiskEvent::Prefs => {
                    if let Ok(p) = Prefs::try_load(&self.prefs_dir) {
                        self.prefs.mcp = p.mcp;
                    }
                }
                DiskEvent::Board(id) if self.current.as_ref() == Some(&id) => {
                    if self.drag.is_idle() && self.editing == Editing::None {
                        self.disk_reload();
                    } else {
                        self.reload_pending = true;
                    }
                }
                DiskEvent::Board(_) => {
                    self.refresh_boards();
                }
            }
        }
    }

    /// Reload the open board from disk and say who changed it: silent for our own writes, a violet
    /// glow and "Claude: …" toasts with Undo for Claude's, one grey toast for anything else.
    fn disk_reload(&mut self) {
        self.reload_pending = false;
        let Some(id) = self.current.clone() else { return };
        let ctx = match self.store.load_board(&id) {
            Ok(c) => c,
            Err(StoreError::BoardNotFound(_)) => {
                self.refresh_boards();
                return self.select_fallback();
            }
            // Mid-write or unreadable: the next change event tries again.
            Err(_) => return,
        };
        let log = self.activity(&id);
        let fresh = kanban_core::activity::entries_after(&log, self.last_entry.as_deref());
        let now = Instant::now();
        let old = self.ctx.as_ref().map(|c| c.board.clone());
        let changed = old.as_ref().map_or_else(Vec::new, |o| reload::changed_cards(o, &ctx.board));
        let differs = self.ctx.as_ref() != Some(&ctx);
        match reload::classify(fresh, self.store.write_id()) {
            _ if fresh.is_empty() && !differs => {}
            reload::Source::Own => {}
            reload::Source::Claude(entries) => {
                let on_board = |c: &String| ctx.board.find_card(c).is_some();
                let mut glow: Vec<String> = changed;
                glow.extend(entries.iter().filter_map(|e| e.card_id.clone()).filter(on_board));
                for c in glow {
                    self.anims.glow(c, now);
                }
                let skip = entries.len().saturating_sub(3);
                for e in entries.into_iter().skip(skip) {
                    let undo = UndoTarget::Board { board_id: id.clone(), entry_id: e.id.clone() };
                    self.toasts.push(format!("Claude: {}", e.text), Some(undo), false, now);
                }
            }
            reload::Source::Outside => {
                if differs {
                    self.toasts.push("Changed outside the app".into(), None, false, now);
                }
            }
        }
        self.last_entry = log.last().map(|e| e.id.clone());
        // Pages aren't part of the board, so a page Claude wrote shows up here even when nothing else changed.
        self.refresh_docs();
        if differs {
            if let Some(sel) = &self.selected
                && ctx.board.find_card(sel).is_none()
            {
                self.selected = None;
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

    fn save_prefs(&mut self) {
        if let Err(e) = self.prefs.save(&self.prefs_dir) {
            self.error(e);
        }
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
        let cue = self.ctx.as_ref().filter(|c| c.board.id == board_id).and_then(|c| alerts::cue(&op, &c.board));
        let result = self.store.execute(board_id, op);
        self.reload();
        match result {
            Ok(entry) => {
                self.alerts.cues.extend(cue);
                // No Undo button for a change that can't be undone (Delete forever).
                let undo = entry.inverse.is_some().then(|| UndoTarget::Board { board_id: board_id.into(), entry_id: entry.id.clone() });
                self.toasts.push(entry.text.clone(), undo, false, Instant::now());
                Some(entry)
            }
            Err(e) => {
                self.error(e);
                None
            }
        }
    }

    pub fn undo_entry(&mut self, board_id: String, entry_id: String) {
        let result = self.store.undo(&board_id, &entry_id);
        self.reload();
        match result {
            Ok(e) => {
                let undo = UndoTarget::Board { board_id, entry_id: e.id.clone() };
                self.toasts.push(e.text, Some(undo), false, Instant::now());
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

    fn undo_last(&mut self, redo: bool) {
        let Some(board) = self.current.clone() else { return };
        let found = if redo {
            self.store.last_redoable(&board, Author::User)
        } else {
            self.store.last_undoable(&board, Author::User)
        };
        match found {
            Ok(Some(e)) => self.undo_entry(board, e.id),
            Ok(None) => self.error(if redo { "Nothing to redo" } else { "Nothing to undo" }),
            Err(e) => self.error(e),
        }
    }

    fn commit_edit(&mut self) {
        let editing = std::mem::take(&mut self.editing);
        let Some(board) = self.ctx.as_ref().map(|c| &c.board) else { return };
        let op = match editing {
            Editing::None => return,
            Editing::ColumnName { value, .. }
            | Editing::BoardName { value, .. }
            | Editing::NewCard { value, .. }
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
            Editing::NewCard { column_id, value, lane } => {
                let Some(col) = board.columns.iter().find(|c| c.id == column_id) else { return };
                let card = Card::new(value.trim(), jiff::Timestamp::now());
                let patch = lane.zip(board.layout.swimlanes).map(|(key, by)| kanban_core::lanes::lane_patch(&card, by, key.as_deref()));
                let card_id = card.id.clone();
                let add = Op::AddCard { column_id, index: col.cards.len(), card };
                match patch {
                    Some(patch) => Op::Batch { ops: vec![add, Op::UpdateCard { card_id, patch }] },
                    None => add,
                }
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
        let outcome = self.drag.handle(ev);
        let now = Instant::now();
        let after = self.effective_target();
        if before != after {
            self.anims.set_target(after, now);
        }
        match outcome {
            Outcome::None | Outcome::Started => {}
            Outcome::Cancelled => self.anims.clear(),
            Outcome::Click(Item::Card { id, .. }) => self.open_card(id),
            Outcome::Click(Item::Board { id, .. }) => {
                if self.current.as_ref() != Some(&id) {
                    self.select_board(id);
                }
            }
            Outcome::Click(Item::Column { .. } | Item::Entry { .. }) => {}
            Outcome::Drop(Item::Entry { id, from_idx }, Target::EntrySlot(slot)) => {
                self.anims.clear();
                if let (Modal::Settings(s), Some(to_index)) = (&self.modal, drag::board_drop_index(from_idx, slot)) {
                    let kind = s.tab;
                    self.run_op(Op::MoveEntry { kind, entry_id: id, to_index });
                }
            }
            Outcome::Drop(Item::Board { id, from_idx }, Target::BoardSlot(slot)) => {
                self.anims.clear();
                if let Some(to) = drag::board_drop_index(from_idx, slot) {
                    match self.store.move_board(&id, to) {
                        Ok(e) => {
                            self.toasts.push(e.text, Some(UndoTarget::Root(e.id)), false, now);
                        }
                        Err(e) => self.error(e),
                    }
                    self.refresh_boards();
                }
            }
            Outcome::Drop(item, target) => {
                self.anims.clear();
                let op = self.ctx.as_ref().and_then(|c| drag::drop_op(&item, &target, &c.board));
                if let Some(op) = op
                    && self.run_op(op).is_some()
                    && let Item::Card { id, .. } = item
                {
                    self.anims.start_settle(id, now);
                }
            }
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
        let entries = kanban_core::activity::read(&self.store.activity_path(board)).unwrap_or_default();
        entries.into_iter().rev().filter(|e| e.card_id.as_deref() == Some(card_id)).take(20).map(|e| (e.text, card_editor::ago(e.at))).collect()
    }

    pub(crate) fn open_card(&mut self, id: String) {
        if let Some(card) = self.card(&id).cloned() {
            self.selected = Some(id.clone());
            self.editing = Editing::None;
            let mut state = card_editor::State::new(&card, self.card_history(&id));
            state.pages = self.docs.pages.clone();
            self.modal = Modal::CardEditor(state);
        }
    }

    fn card_msg(&mut self, msg: card_editor::Msg) {
        use card_editor::Msg;
        let Modal::CardEditor(s) = &mut self.modal else { return };
        let id = s.card_id.clone();
        match msg {
            Msg::Title(v) => s.draft.title = v,
            Msg::Description(a) => s.description.perform(a),
            Msg::SetType(t) => s.draft.card_type = t,
            Msg::SetPriority(p) => s.draft.priority = p,
            Msg::ToggleTag(t) => match s.draft.tags.iter().position(|x| *x == t) {
                Some(i) => {
                    s.draft.tags.remove(i);
                }
                None => s.draft.tags.push(t),
            },
            Msg::SetColor(c) => s.draft.color = c,
            Msg::SetLinkedDoc(d) => s.draft.linked_doc = d,
            Msg::Due(v) => s.due_text = v,
            Msg::CheckToggle(i) => {
                if let Some(item) = s.draft.checklist.get_mut(i) {
                    item.done = !item.done;
                }
            }
            Msg::CheckText(i, v) => {
                if let Some(item) = s.draft.checklist.get_mut(i) {
                    item.text = v;
                }
            }
            Msg::CheckAdd => {
                let t = std::mem::take(&mut s.new_check);
                if !t.trim().is_empty() {
                    s.draft.checklist.push(kanban_core::model::ChecklistItem { text: t.trim().to_string(), done: false });
                }
            }
            Msg::CheckRemove(i) => {
                if i < s.draft.checklist.len() {
                    s.draft.checklist.remove(i);
                }
            }
            Msg::NewCheck(v) => s.new_check = v,
            Msg::NewComment(a) => s.comment_action(a),
            Msg::CommentEnter => {
                let (text, caret, _) = s.comment();
                if kanban_core::markdown::fence_open(&text[..caret]) {
                    s.new_comment.perform(iced::widget::text_editor::Action::Edit(iced::widget::text_editor::Edit::Enter));
                } else {
                    self.card_msg(Msg::PostComment);
                }
            }
            Msg::CommentFence => s.comment_fence(),
            Msg::CopyCode(_) => {}
            Msg::ShowCode(id, n) => {
                if !s.open_code.remove(&(id.clone(), n)) {
                    s.open_code.insert((id, n));
                }
            }
            Msg::PostComment => {
                let t = s.comment().0;
                if t.trim().is_empty() {
                    return;
                }
                let comment = kanban_core::model::Comment { id: new_id(), author: Author::User, text: t.trim().to_string(), at: jiff::Timestamp::now() };
                // A failed post keeps the text.
                if self.run_op(Op::AddComment { card_id: id.clone(), comment }).is_none() {
                    return;
                }
                let history = self.card_history(&id);
                if let Modal::CardEditor(s) = &mut self.modal {
                    s.history = history;
                    s.new_comment = iced::widget::text_editor::Content::new();
                }
            }
            Msg::StartNewEntry(kind) => s.inline_new = Some((kind, String::new())),
            Msg::NewEntryName(v) => {
                if let Some((_, value)) = &mut s.inline_new {
                    *value = v;
                }
            }
            Msg::CommitNewEntry => {
                let Some((kind, name)) = s.inline_new.take() else { return };
                let name = name.trim().to_string();
                let Some(list) = self.ctx.as_ref().map(|c| c.board.settings.list(kind).to_vec()) else { return };
                if name.is_empty() {
                    return;
                }
                // An existing name is picked instead of duplicated.
                let entry_id = match list.iter().find(|e| e.name.eq_ignore_ascii_case(&name)) {
                    Some(e) => e.id.clone(),
                    None => {
                        let entry = card_editor::new_entry(&list, &name);
                        let entry_id = entry.id.clone();
                        if self.run_op(Op::AddEntry { kind, entry, index: list.len(), restore_on: Vec::new() }).is_none() {
                            return;
                        }
                        entry_id
                    }
                };
                if let Modal::CardEditor(s) = &mut self.modal {
                    match kind {
                        EntryKind::Type => s.draft.card_type = Some(entry_id),
                        EntryKind::Priority => s.draft.priority = Some(entry_id),
                        EntryKind::Tag => {
                            if !s.draft.tags.contains(&entry_id) {
                                s.draft.tags.push(entry_id);
                            }
                        }
                    }
                }
            }
            Msg::Save => {
                if !s.can_save() {
                    return;
                }
                let op = card_editor::save_ops(&s.original, &s.finished());
                // If the save fails (say Claude archived the card meanwhile), keep the editor and its text open.
                if op.is_none_or(|op| self.run_op(op).is_some()) {
                    self.modal = Modal::None;
                }
            }
            Msg::Cancel => self.close_modal(),
            Msg::Archive => {
                self.modal = Modal::None;
                self.run_op(Op::ArchiveCard { card_id: id });
            }
            Msg::Delete => {
                self.modal = Modal::None;
                self.run_op(Op::RemoveCard { card_id: id });
            }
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
        self.modal = match std::mem::take(&mut self.modal) {
            Modal::Picker { target, color, back, .. } => {
                // A color still being dragged was only shown, not saved.
                if color.is_some_and(|c| c.value() != c.saved) {
                    if target == PickTarget::Accent { self.apply_look() } else { self.reload() }
                }
                back.map_or(Modal::None, |b| *b)
            }
            _ => Modal::None,
        };
    }

    fn open_picker(&mut self, target: PickTarget) {
        let b = self.ctx.as_ref().map(|c| &c.board);
        let current = match (&target, &self.modal) {
            (PickTarget::Accent, _) => Some((self.prefs.accent.clone(), None)),
            (PickTarget::Card(id), Modal::CardEditor(e)) if e.card_id == *id => Some((e.draft.color.clone(), None)),
            (PickTarget::Card(id), _) => self.card(id).map(|c| (c.color.clone(), None)),
            (PickTarget::Board(id), _) => self.board_icon(id).map(|i| (None, i)),
            (PickTarget::Column(id), _) => b.and_then(|b| b.columns.iter().find(|c| c.id == *id)).map(|c| (Some(c.color.clone()), c.icon.clone())),
            (PickTarget::Entry(kind, id), _) => b.and_then(|b| b.settings.list(*kind).iter().find(|e| e.id == *id)).map(|e| (Some(e.color.clone()), e.icon.clone())),
        };
        let Some((color, icon)) = current else { return };
        let color = (!matches!(target, PickTarget::Board(_))).then(|| color_picker::State::new(color.as_deref()));
        let icon = matches!(target, PickTarget::Board(_) | PickTarget::Column(_) | PickTarget::Entry(..)).then(|| icon_picker::State::new(icons::list_custom(self.store.data_dir()), icon));
        self.menu = None;
        let back = self.take_back();
        self.modal = Modal::Picker { target, color, icon, back };
    }

    /// The icon of board `id`, if there is such a board.
    fn board_icon(&self, id: &str) -> Option<Option<String>> {
        if let Some(c) = self.ctx.as_ref().filter(|c| c.board.id == id) {
            return Some(c.board.icon.clone());
        }
        self.store.load_board(id).ok().map(|c| c.board.icon)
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
                    picker.error = Some(format!("That icon is used in {uses} place{}. Change those first.", if uses == 1 { "" } else { "s" }));
                    return Task::none();
                }
                match icons::delete_custom(self.store.data_dir(), &r) {
                    Ok(()) => picker.mine.retain(|x| *x != r),
                    Err(e) => picker.error = Some(format!("Couldn't delete that icon: {e}")),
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
        picker.saved = value.clone();
        if value.is_none() {
            *picker = color_picker::State::new(None);
        }
        if let Some(hex) = value.as_deref().filter(|v| v.starts_with('#')) {
            self.prefs.push_recent(hex);
            if let Err(e) = self.prefs.save(&self.prefs_dir) {
                self.error(e);
            }
        }
        let op = match (target, value) {
            // None means the theme's own accent.
            (PickTarget::Accent, accent) => {
                self.prefs.accent = accent;
                self.save_prefs();
                return self.apply_look();
            }
            (PickTarget::Card(card_id), color) => {
                // From the card editor: the color goes into the draft, saved with the rest.
                if let Modal::Picker { back: Some(back), .. } = &mut self.modal
                    && let Modal::CardEditor(editor) = &mut **back
                    && editor.card_id == card_id
                {
                    editor.draft.color = color;
                    return;
                }
                Op::UpdateCard { card_id, patch: CardPatch { color: Some(color), ..Default::default() } }
            }
            (PickTarget::Column(column_id), Some(c)) => Op::UpdateColumn { column_id, patch: ColumnPatch { color: Some(c), ..Default::default() } },
            (PickTarget::Entry(kind, entry_id), Some(c)) => Op::UpdateEntry { kind, entry_id, name: None, color: Some(c), icon: None },
            (_, _) => return,
        };
        self.run_op(op);
    }

    /// Shows a color where it will go, without saving it (dragging in the color square).
    fn show_color(&mut self, target: &PickTarget, value: Option<&str>) {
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
            // The card is behind its editor, whose draft takes the color once it's picked.
            PickTarget::Card(_) | PickTarget::Board(_) => {}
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
        let b = &self.ctx.as_ref()?.board;
        // Scrolls when the window is too low for all of it.
        let low = |e| crate::widgets::scroll::scroll(iced::widget::scrollable(e).id("dialog-scroll").auto_scroll(true));
        let dialog = match &self.modal {
            Modal::None => return None,
            Modal::CardEditor(s) => container(card_editor::view(self, s, b, self.card(&s.card_id))).width(760).height(Fill).max_height(760.0),
            Modal::Picker { target, color, icon, .. } => {
                let clear = match target {
                    PickTarget::Card(_) => Some("No color"),
                    PickTarget::Accent => Some("The theme's own"),
                    _ => None,
                };
                let halves = row![].push(color.as_ref().map(|c| color_picker::view(c, &self.prefs.recent_colors, clear))).push(icon.as_ref().map(|i| icon_picker::view(i, self.store.data_dir())));
                container(low(container(halves.spacing(26).wrap().vertical_spacing(18)).padding(22).into()))
            }
            Modal::Settings(s) => container(settings::view(self, s, b)).max_height(720.0),
            Modal::Connect(s) => container(connect::view(self, s)).max_height(760.0),
            Modal::Preferences(s) => container(low(preferences::view(self, s))),
        };
        let scrim = mouse_area(container(Space::new()).width(Fill).height(Fill).style(theme::scrim)).on_press(Message::CloseModal);
        Some(stack![scrim, center(opaque(dialog.style(theme::dialog).id("dialog"))).padding(if self.narrow() { 12 } else { 30 })].into())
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
        self.ctx = Some(ctx);
        self.drop_stale_menu();
        self.prune_filter();
        self.refresh_docs();
    }

    /// Whether the open board's lane `key` is collapsed.
    pub fn lane_collapsed(&self, key: &Option<String>) -> bool {
        self.current.as_ref().is_some_and(|b| self.collapsed.contains(&(b.clone(), key.clone())))
    }

    fn prune_filter(&mut self) {
        if let Some(ctx) = &self.ctx {
            filter_bar::prune(&mut self.filter, &ctx.board.settings);
        }
    }

    /// Whether `card` passes the search and filters.
    pub fn is_visible(&self, card: &Card) -> bool {
        let Some(ctx) = &self.ctx else { return true };
        kanban_core::search::matches(card, &ctx.board.settings, &self.filter, jiff::ZonedDateTime::now().date())
    }

    /// (column, index) of the selected card.
    /// Where the selected card is, if the search and filters let it show (a hidden selection is ignored).
    fn selected_pos(&self) -> Option<(usize, usize)> {
        let b = &self.ctx.as_ref()?.board;
        let (c, i) = b.find_card(self.selected.as_ref()?)?;
        self.is_visible(&b.columns[c].cards[i]).then_some((c, i))
    }

    /// Indices of the visible cards of column `c`.
    fn visible_in(&self, c: usize) -> Vec<usize> {
        let Some(b) = self.ctx.as_ref().map(|c| &c.board) else { return Vec::new() };
        b.columns.get(c).map(|col| col.cards.iter().enumerate().filter(|(_, k)| self.is_visible(k)).map(|(i, _)| i).collect()).unwrap_or_default()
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
            Action::Search => {
                self.search_focused = true;
                return iced::widget::operation::focus(board_view::SEARCH_ID);
            }
            Action::Undo => self.undo_last(false),
            Action::Redo => self.undo_last(true),
            Action::Escape => {
                if self.menu.is_some() {
                    self.menu = None;
                } else if !matches!(self.modal, Modal::None) {
                    self.close_modal();
                } else if self.sidebar_open {
                    self.sidebar_open = false;
                } else if self.docs.rename.is_some() || self.docs.delete_ask.is_some() || self.docs.open.as_ref().is_some_and(|e| e.link.is_some() || e.slash.is_some()) {
                    self.docs.rename = None;
                    self.docs.delete_ask = None;
                    if let Some(open) = &mut self.docs.open {
                        open.link = None;
                        open.slash = None;
                    }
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
        Task::batch([task, self.load_media(), self.flush_alerts()])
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
                self.tab = t;
                self.purge_ask = None;
                self.menu = None;
                self.docs.rename = None;
                self.docs.delete_ask = None;
            }
            Message::Archive(m) => self.archive_msg(m),
            Message::Docs(m) => return self.docs_msg(m),
            Message::Activity(m) => self.activity_msg(m),
            Message::Alerts(m) => return self.alerts_msg(m),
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
            Message::AddBoard => match self.store.create_board("New board", Preset::Software) {
                Ok(id) => {
                    self.refresh_boards();
                    self.select_board(id.clone());
                    self.editing = Editing::BoardName { board_id: id, value: "New board".into() };
                    return iced::widget::operation::focus(board_view::EDIT_ID);
                }
                Err(e) => self.error(e),
            },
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
                self.editing = e;
                return iced::widget::operation::focus(board_view::EDIT_ID);
            }
            Message::EditChanged(v) => {
                if let Some(value) = self.editing.value_mut() {
                    *value = v;
                }
            }
            Message::CommitEdit => self.commit_edit(),
            Message::DeleteCard(card_id) => {
                if self.selected.as_ref() == Some(&card_id) {
                    self.selected = None;
                }
                self.run_op(Op::RemoveCard { card_id });
            }
            Message::UndoToast(id) => match self.toasts.take(id).and_then(|t| t.undo) {
                Some(UndoTarget::Board { board_id, entry_id }) => self.undo_entry(board_id, entry_id),
                Some(UndoTarget::Root(entry_id)) => self.undo_root(&entry_id),
                None => {}
            },
            Message::DismissToast(id) => {
                self.toasts.take(id);
            }
            Message::Tick(now) => {
                self.toasts.expire(now);
                self.docs_tick(now);
            }
            Message::Drag(ev) => self.drag_event(ev),
            Message::CursorMoved(p) => {
                self.cursor = p;
                self.drag_event(drag::Event::Move(p));
            }
            Message::Frame => {}
            Message::CardSize(id, h) => {
                self.card_heights.insert(id, h);
            }
            Message::RawKey(key, mods) => {
                if !self.drag.is_idle() {
                    return Task::none();
                }
                if let Some(action) = keys::map(&key, mods, self.text_focused(), !matches!(self.modal, Modal::None)) {
                    return self.update(Message::Key(action));
                }
            }
            Message::Key(action) => return self.key_action(action),
            Message::Card(card_editor::Msg::CopyCode(t)) => return iced::clipboard::write(t),
            Message::Card(card_editor::Msg::CommentFence) => {
                self.card_msg(card_editor::Msg::CommentFence);
                return iced::widget::operation::focus(card_editor::COMMENT_ID);
            }
            Message::Card(m) => self.card_msg(m),
            Message::OpenPicker(t) => self.open_picker(t),
            Message::Color(m) => self.color_msg(m),
            Message::Icon(m) => return self.icon_msg(m),
            Message::Context(t) => {
                if matches!(self.modal, Modal::None) && self.drag.is_idle() {
                    return self.open_menu(menus::MenuId::Context(t));
                }
            }
            Message::Menu(m) => return self.menu_msg(m),
            Message::Bar(m) => return self.bar_msg(m),
            Message::Pointer(p) => self.cursor = p,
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
                self.sidebar_open &= self.narrow();
                return titlebar::task(m);
            }
            Message::Sidebar(open) => self.sidebar_open = open,
            Message::Window(titlebar::Msg::Close) => {
                if self.leave_doc() {
                    return titlebar::task(titlebar::Msg::Close);
                }
            }
            Message::Window(m) => return titlebar::task(m),
            Message::OpenSettings => {
                self.modal = Modal::Settings(settings::State::new(EntryKind::Priority));
            }
            Message::Settings(m) => return self.settings_msg(m),
            Message::OpenConnect => {
                self.modal = Modal::Connect(connect::State::default());
            }
            Message::Connect(m) => return self.connect_msg(m),
            Message::OpenPrefs => self.modal = Modal::Preferences(preferences::State::default()),
            Message::Prefs(m) => return self.prefs_msg(m),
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
                // A stray click outside the card editor must not throw away unsaved edits.
                let dirty = matches!(&self.modal, Modal::CardEditor(s) if card_editor::save_ops(&s.original, &s.finished()).is_some() || !s.new_comment.text().trim().is_empty());
                if !dirty {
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
        let mut subs = vec![iced::event::listen_with(|event, status, _| match event {
            // Keys a focused text field used (typing) never become shortcuts; Escape always gets through.
            Event::Keyboard(keyboard::Event::KeyPressed { key, modifiers, .. })
                if status == iced::event::Status::Ignored || key == keyboard::Key::Named(keyboard::key::Named::Escape) =>
            {
                Some(Message::RawKey(key, modifiers))
            }
            Event::Window(window::Event::Opened { size, .. } | window::Event::Resized(size)) => Some(Message::Window(titlebar::Msg::Resized(size))),
            Event::Window(window::Event::Focused) => Some(Message::Alerts(alerts::Msg::Focus(true))),
            Event::Window(window::Event::Unfocused) => Some(Message::Alerts(alerts::Msg::Focus(false))),
            Event::Window(window::Event::FileDropped(path)) => Some(Message::Docs(docs::Msg::Dropped(path))),
            _ => None,
        })];
        if !self.toasts.items.is_empty() || self.docs.open.as_ref().is_some_and(|e| e.dirty_at.is_some()) {
            subs.push(iced::time::every(Duration::from_millis(500)).map(Message::Tick));
        }
        if self.docs.audio.as_ref().is_some_and(|a| !a.paused()) {
            subs.push(iced::time::every(Duration::from_millis(250)).map(|_| Message::Docs(docs::Msg::AudioTick)));
        }
        // No cursor tracking and no frame loop while nothing is moving.
        if !self.drag.is_idle() {
            subs.push(iced::event::listen_with(|event, _, _| match event {
                Event::Mouse(mouse::Event::CursorMoved { position }) => Some(Message::CursorMoved(position)),
                Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => Some(Message::Drag(drag::Event::Release)),
                Event::Keyboard(keyboard::Event::KeyPressed { key: keyboard::Key::Named(keyboard::key::Named::Escape), .. })
                | Event::Window(window::Event::Unfocused) => Some(Message::Drag(drag::Event::Cancel)),
                _ => None,
            }));
        }
        // Right-click menus open at the pointer, so track it only while over something right-clickable.
        if self.drag.is_idle() && self.hovered.is_some() {
            subs.push(iced::event::listen_with(|event, _, _| match event {
                Event::Mouse(mouse::Event::CursorMoved { position }) => Some(Message::Pointer(position)),
                _ => None,
            }));
        }
        subs.push(iced::time::every(Duration::from_secs(60 * 60)).map(|_| Message::Alerts(alerts::Msg::Hourly)));
        subs.push(crate::winnotify::clicks().map(|t| Message::Alerts(alerts::Msg::Clicked(t))));
        subs.push(watch::subscription(self.store.data_dir().to_path_buf()).map(Message::Disk));
        subs.push(window::open_events().map(|id| Message::Window(titlebar::Msg::Opened(id))));
        if self.anims.is_animating(Instant::now()) {
            subs.push(window::frames().map(|_| Message::Frame));
        }
        Subscription::batch(subs)
    }

    pub fn view(&self) -> Element<'_, Message> {
        // Both sides keep their place in the row when they move over the board: the search box in between keeps its focus.
        let side = if self.narrow() { Space::new().into() } else { sidebar::view(self) };
        let (beside, over) = if self.activity_over() { (None, activity_panel::view(self)) } else { (activity_panel::view(self), None) };
        let main = row![side, container(board_view::view(self)).width(Fill).height(Fill).style(theme::main_area)].push(beside);
        let mut layers = stack![column![titlebar::view(self.maximized), main]];
        let below_title = |e| column![Space::new().height(titlebar::HEIGHT), e];
        if let Some(panel) = over {
            layers = layers.push(below_title(container(opaque(panel)).align_right(Fill)));
        }
        if self.drawer() {
            let scrim = mouse_area(container(Space::new()).width(Fill).height(Fill).style(theme::scrim)).on_press(Message::Sidebar(false));
            layers = layers.push(below_title(container(stack![scrim, opaque(sidebar::view(self))])));
        }
        if let Some(modal) = self.modal_layer() {
            layers = layers.push(modal);
        }
        if let Some(ghost) = self.ghost() {
            layers = layers.push(ghost);
        }
        // Always there, so that opening a right-click menu doesn't shift the layers above it.
        layers = layers.push(self.context_menu().unwrap_or_else(|| Space::new().into()));
        crate::widgets::fx::layer(crate::widgets::hold_scroll::hold_scroll(layers.push(self.toast_layer())))
    }

    /// The floating copy of what is being dragged, under the cursor.
    fn ghost(&self) -> Option<Element<'_, Message>> {
        let b = &self.ctx.as_ref()?.board;
        let dir = self.store.data_dir();
        let (content, width): (Element<'_, Message>, f32) = match self.drag.item()? {
            Item::Card { id, .. } => {
                let (c, i) = b.find_card(id)?;
                let w = board_view::inner_card_width(board_view::card_width(b.layout.card_width));
                (board_view::card_face(self, b, &b.columns[c].cards[i], w, dir, 1.0), w)
            }
            Item::Column { id, .. } => {
                let col = b.columns.iter().find(|c| c.id == *id)?;
                let w = board_view::card_width(b.layout.card_width);
                (container(board_view::column_header(self, col, dir)).padding(12).width(w).style(theme::lifted).into(), w)
            }
            Item::Entry { id, .. } => {
                let Modal::Settings(s) = &self.modal else { return None };
                let e = b.settings.list(s.tab).iter().find(|e| e.id == *id)?;
                let content = row![container(Space::new().width(12).height(12)).style(theme::fill(theme::resolve(&e.color), 6.0)), text(&e.name).size(theme::ts(13.0))]
                    .spacing(10)
                    .align_y(Alignment::Center);
                (container(content).padding([8, 12]).width(240).style(theme::lifted).into(), 240.0)
            }
            Item::Board { id, .. } => {
                let (id, name) = self.boards.iter().find(|(b, _)| b == id)?;
                let w = sidebar::WIDTH - 24.0;
                let content = container(sidebar::row_content(self, id, name, false)).padding([0, 8]).height(sidebar::ROW_H).align_y(Alignment::Center);
                (container(content).width(w).style(theme::lifted).into(), w)
            }
        };
        let grab = Vector::new(width / 2.0, 18.0);
        Some(pin(float(content).scale(1.03)).x(self.cursor.x - grab.x).y(self.cursor.y - grab.y).into())
    }

    fn toast_layer(&self) -> Element<'_, Message> {
        let mut list = column![].spacing(8).align_x(Alignment::Center);
        for t in self.toasts.visible() {
            let mut r = row![text(&t.text).size(theme::ts(13.0))].spacing(14).align_y(Alignment::Center);
            if t.undo.is_some() {
                r = r.push(button(text("Undo").size(theme::ts(13.0)).font(theme::SEMIBOLD)).style(theme::button_link).padding(0).on_press(Message::UndoToast(t.id)));
            }
            r = r.push(button(icons::ui("x", 13.0, theme::tok().muted)).style(theme::button_ghost).padding(2).on_press(Message::DismissToast(t.id)));
            list = list.push(container(r).padding([8, 14]).max_width(560).style(theme::toast(t.error)));
        }
        container(list).width(Fill).height(Fill).align_x(Alignment::Center).align_y(Alignment::End).padding(20).into()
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
        let app = App::open(d.path().to_path_buf(), d.path().to_path_buf()).0;
        (d, app)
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
        let _ = app.update(Message::AddBoard);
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
        let _ = app.update(Message::AddBoard);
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
        let _ = app.update(Message::AddBoard);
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
        let _ = app.update(Message::AddBoard);
        let _ = app.update(Message::Key(crate::app::keys::Action::Escape));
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
    fn boot_creates_first_board() {
        let (_d, app) = test_app();
        assert_eq!(app.boards.len(), 1);
        assert_eq!(app.boards[0].1, "My board");
        assert!(app.ctx.is_some());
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
        assert_eq!(app.editing, Editing::None);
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
            patch: CardPatch { checklist: Some(vec![ChecklistItem { text: "x".into(), done }]), ..Default::default() },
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
        let _ = app.update(Message::AddBoard);
        let second = app.current.clone().unwrap();
        assert_ne!(first, second);
        let _ = app.update(Message::DeleteBoard(second));
        assert_eq!(app.current.as_deref(), Some(first.as_str()));
        assert_eq!(app.boards.len(), 1);
        assert!(app.toasts.items.last().unwrap().undo.is_some());
    }

    #[test]
    fn delete_last_board_creates_my_board() {
        let (_d, mut app) = test_app();
        let only = app.current.clone().unwrap();
        let _ = app.update(Message::DeleteBoard(only.clone()));
        assert_eq!(app.boards.len(), 1);
        assert_eq!(app.boards[0].1, "My board");
        assert_ne!(app.current.as_deref(), Some(only.as_str()));
    }

    #[test]
    fn add_board_starts_rename() {
        let (_d, mut app) = test_app();
        let _ = app.update(Message::AddBoard);
        assert_eq!(app.boards.len(), 2);
        assert!(matches!(app.editing, Editing::BoardName { .. }));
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
        assert_eq!(app.anims.glow_amount(&a, Instant::now()), 0.0);
    }

    #[test]
    fn claude_change_glows_and_toasts_with_undo() {
        let (_d, mut app) = test_app();
        let a = add_card(&mut app, 0, "a");
        disk(&mut app);
        let id = app.current.clone().unwrap();
        let to = board(&app).columns[1].id.clone();
        claude(&app).execute(&id, Op::MoveCard { card_id: a.clone(), to_column: to, to_index: 0 }).unwrap();
        disk(&mut app);
        assert_eq!(card_ids(&app, 1), std::slice::from_ref(&a));
        assert!(app.anims.glow_amount(&a, Instant::now()) > 0.0);
        let t = app.toasts.items.last().unwrap().clone();
        assert!(t.text.starts_with("Claude: "), "{}", t.text);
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
    fn editor_stays_open_when_claude_archives_its_card() {
        let (_d, mut app) = test_app();
        let a = add_card(&mut app, 0, "a");
        app.open_card(a.clone());
        let _ = app.update(Message::Card(card_editor::Msg::Title("typed text".into())));
        let id = app.current.clone().unwrap();
        claude(&app).execute(&id, Op::ArchiveCard { card_id: a }).unwrap();
        disk(&mut app);
        let _ = app.update(Message::Card(card_editor::Msg::Save));
        let Modal::CardEditor(s) = &app.modal else { panic!("editor closed, typed text lost") };
        assert_eq!(s.draft.title, "typed text");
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
                checklist: (i == 2).then(|| vec![ChecklistItem { text: "a".into(), done: true }, ChecklistItem { text: "b".into(), done: false }]),
                color: (i == 3 && col == 1).then(|| Some("cyan".into())),
                ..Default::default()
            };
            app.run_op(Op::UpdateCard { card_id: id.clone(), patch }).unwrap();
            if i == 0 {
                let c = Comment { id: new_id(), author: Author::Claude, text: "Looks good".into(), at: jiff::Timestamp::now() };
                app.run_op(Op::AddComment { card_id: id, comment: c }).unwrap();
            }
        }
    }
    let col = app.ctx.as_ref().unwrap().board.columns[1].id.clone();
    app.run_op(Op::UpdateColumn { column_id: col, patch: ColumnPatch { wip_limit: Some(Some(4)), ..Default::default() } });
    app.store.create_board("Personal", Preset::Personal).unwrap();

}

/// Final review fixes.
#[cfg(test)]
mod review_fixes {
    use super::tests::{add_card, board, test_app};
    use super::*;

    #[test]
    fn unreadable_board_is_skipped_not_replaced() {
        let d = tempfile::tempdir().unwrap();
        let mut app = App::open(d.path().to_path_buf(), d.path().to_path_buf()).0;
        let first = app.current.clone().unwrap();
        let _ = app.update(Message::AddBoard);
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
    fn scrim_click_keeps_a_changed_draft() {
        let (_d, mut app) = test_app();
        let id = add_card(&mut app, 0, "a");
        app.open_card(id.clone());
        let _ = app.update(Message::Card(card_editor::Msg::Title("Changed".into())));
        let _ = app.update(Message::CloseModal);
        assert!(matches!(app.modal, Modal::CardEditor(_)));
        let _ = app.update(Message::Card(card_editor::Msg::Title("a".into())));
        let _ = app.update(Message::CloseModal);
        assert!(matches!(app.modal, Modal::None));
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
}
