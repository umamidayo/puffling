//! Every menu of the app: at most one is open, shown as floating strips (right-click menus, the column
//! menu, View, Filter, Settings and all dropdowns).
use super::details::Detail;
use crate::prefs::CloudDue;
use super::{App, Editing, Message, cloud, docs, filter_bar, preferences};
use crate::code::Lang;
use crate::theme::{self, SEMIBOLD, SOFT, resolve, tok, ts};
use crate::widgets::controls::{self, Badge, Strip, strip, strip_height, well};
use crate::widgets::popup::{At, Menu, Press, popup};
use crate::widgets::right_click::{Edit, Field};
use crate::widgets::scroll::scroll;
use iced::widget::{column, container, row, scrollable, text, text_input};
use iced::{Color, Element, Length, Point, Task};
use kanban_core::markdown::{CARD, Kind, Style};
use kanban_core::model::{CardHeight, CardWidth, Entry, LaneBy, Layout, LayoutMode, is_web};
use kanban_core::ops::docs::{folder, folder_key};
use kanban_core::search::DueFilter;
use super::docs::same_folder;

pub const SEARCH: &str = "menu-search";
const LIST: &str = "menu-list";
/// More choices than this get a search box, and a list that scrolls.
const MANY: usize = 8;
const WIDTH: f32 = 224.0;

/// What was right-clicked.
#[derive(Debug, Clone, PartialEq)]
pub enum Target {
    Card(String),
    Column(String),
    Board(String),
    /// A column below its top, or its part of a lane.
    Space { column: String, lane: Option<Option<String>> },
    /// The board beside its columns.
    Empty,
    /// The box being typed in; `block` when it is a line of the open page.
    Text { block: Option<usize>, selected: bool },
    /// Part of a page that isn't typed in: a picture, a line, a folded snippet.
    Block(usize),
    /// A page, in the list or around its text.
    Page(String),
    /// Where the pages are, beside them.
    Pages,
    Folder(String),
    /// Which folder a page should go to.
    Move(String),
    File(String),
}

#[derive(Debug, Clone, PartialEq)]
pub enum MenuId {
    Context(Target),
    /// A column's three-dot button.
    Column(String),
    View,
    Filter,
    Settings,
    /// Whose boards are shown.
    Profile,
    /// What has to be looked at in Cloud.
    Messages,
    /// Changes the server hasn't taken yet.
    Waits,
    /// Who else is at the boards.
    Here,
    /// The choices for one of a card's details.
    Detail(Detail),
    QuietFrom,
    QuietTo,
    /// Which of the team's due cards are told of.
    CloudDue,
    /// The kinds a line of a page can become.
    Doc(docs::toolbar::Menu),
    /// The language of this code block.
    Lang(usize),
    /// `[[`: the cards and pages this line can link to.
    Mention(usize),
}

#[derive(Debug, Clone)]
pub struct Open {
    pub id: MenuId,
    pub query: String,
    /// The strip the keyboard is on.
    pub at: Option<usize>,
    /// Where a right-click menu opened.
    pub point: Point,
    /// A card detail's "New…" was clicked, so a name is being typed.
    pub naming: bool,
    /// What was typed isn't a date.
    pub bad: bool,
    /// Deleting was clicked once; the second click does it.
    pub sure: bool,
}

#[derive(Debug, Clone)]
pub enum Msg {
    Toggle(MenuId),
    Close,
    Query(String),
    Key(Press),
    /// A strip was picked: close the menu (unless it's one that stays), then do this.
    Pick(Box<Message>),
    /// Do this and stay open (− and +).
    Stay(Box<Message>),
}

#[derive(Default)]
pub struct Group {
    pub title: &'static str,
    pub strips: Vec<Strip<Message>>,
}

pub(super) fn pick(m: Message) -> Option<Message> {
    Some(Message::Menu(Msg::Pick(Box::new(m))))
}

pub(super) fn stay(m: Message) -> Message {
    Message::Menu(Msg::Stay(Box::new(m)))
}

fn item(label: impl Into<String>, icon: &str, m: Message) -> Strip<Message> {
    Strip::new(label, Badge::new(icon, tok().accent), pick(m))
}

fn one(strips: Vec<Strip<Message>>) -> Vec<Group> {
    vec![Group { title: "", strips }]
}

impl MenuId {
    /// Settings you go through, so the menu stays open while you pick.
    fn stays(&self) -> bool {
        matches!(self, MenuId::View | MenuId::Filter | MenuId::Detail(Detail::Tags | Detail::Links | Detail::People))
    }
    /// Shown as circles instead of strips.
    fn circles(&self) -> Option<Detail> {
        match self {
            MenuId::Detail(d) if *d != Detail::Links => Some(*d),
            _ => None,
        }
    }
}

impl App {
    pub(super) fn menu_open(&self, id: &MenuId) -> bool {
        self.menu.as_ref().is_some_and(|m| m.id == *id)
    }

    /// The menu's strips; none when what it belongs to is gone.
    pub fn menu_groups(&self, id: &MenuId) -> Vec<Group> {
        match id {
            MenuId::Context(Target::Card(id)) => one(self.card_strips(id)),
            MenuId::Context(Target::Column(id)) | MenuId::Column(id) => one(self.column_strips(id)),
            MenuId::Context(Target::Board(id)) => one(self.board_strips(id)),
            MenuId::Context(Target::Space { column, lane }) => {
                let mut v = self.column_strips(column);
                if !v.is_empty() {
                    v.insert(0, item("Add a card", "plus", Message::StartEdit(Editing::NewCard { column_id: column.clone(), value: String::new(), lane: lane.clone() })));
                }
                one(v)
            }
            MenuId::Context(Target::Empty) => one(vec![
                item("Add a column", "plus", Message::StartEdit(Editing::NewColumn { value: String::new() })),
                item("View", "columns-3", Message::Menu(Msg::Toggle(MenuId::View))),
                item("Board settings", "settings-2", Message::OpenSettings),
            ]),
            MenuId::Context(Target::Text { block, selected }) => one(self.text_strips(*block, *selected)),
            MenuId::Context(Target::Block(i)) => one(self.block_strips(*i)),
            MenuId::Context(Target::Page(title)) => one(self.page_strips(title)),
            MenuId::Context(Target::Pages) => one(vec![item("New page", "plus", Message::Docs(docs::Msg::New)), item("New folder", "folder-plus", Message::Docs(docs::Msg::NewFolder(None)))]),
            MenuId::Context(Target::Folder(name)) => one(self.folder_strips(name)),
            MenuId::Context(Target::Move(title)) => one(self.move_strips(title)),
            MenuId::Context(Target::File(name)) => one(self.file_strips(name)),
            MenuId::View => self.ctx.as_ref().map_or_else(Vec::new, |c| view_groups(&c.board.layout)),
            MenuId::Filter => self.filter_groups(),
            MenuId::Settings => {
                let mut s = vec![item("Preferences", "sliders-horizontal", Message::OpenPrefs)];
                if self.ctx.is_some() {
                    s.insert(0, item("Board settings", "settings-2", Message::OpenSettings));
                }
                one(s)
            }
            MenuId::Profile => one(self.profile_strips()),
            MenuId::Messages => self.message_groups(),
            MenuId::Waits => super::messages::waits_groups(self),
            MenuId::Here => self.here_groups(),
            MenuId::Detail(d) => one(self.detail_strips(*d)),
            MenuId::QuietFrom => one(preferences::half_hours().map(|t| time_strip(t, t == self.prefs.notify.quiet_from, preferences::Msg::QuietFrom(t))).collect()),
            MenuId::QuietTo => one(preferences::half_hours().map(|t| time_strip(t, t == self.prefs.notify.quiet_to, preferences::Msg::QuietTo(t))).collect()),
            MenuId::CloudDue => one(CloudDue::ALL.map(|c| item(c.name(), c.icon(), Message::Prefs(preferences::Msg::CloudDue(c))).on(c == self.prefs.notify.cloud_due)).into()),
            MenuId::Doc(m) => one(self.docs.open.as_ref().map_or_else(Vec::new, |e| docs::toolbar::strips(e, *m))),
            MenuId::Mention(i) => one(self.mention_strips(*i)),
            MenuId::Lang(block) => one(self.docs.open.as_ref().and_then(|e| e.language(*block)).map_or_else(Vec::new, |now| {
                Lang::ALL.iter().map(|l| item(l.to_string(), "code", Message::Docs(docs::Msg::Editor(docs::editor::Msg::SetLang(*block, *l)))).on(Some(*l) == now)).collect()
            })),
        }
    }

    fn mention_strips(&self, i: usize) -> Vec<Strip<Message>> {
        let (Some(ctx), Some(open)) = (&self.ctx, &self.docs.open) else { return Vec::new() };
        let put = |style, words| Message::Docs(docs::Msg::Editor(docs::editor::Msg::Mention(i, style, words)));
        let mut v: Vec<_> = self.docs.pages.iter().filter(|p| **p != open.title).map(|p| item(p.clone(), "file-text", put(Style::Page(p.clone()), p.clone()))).collect();
        for col in &ctx.board.columns {
            v.extend(col.cards.iter().filter_map(|c| {
                let words = self.card_words(&c.id)?;
                Some(Strip::new(words.clone(), Badge::new("square-check", resolve(&col.color)), pick(put(Style::Link(format!("{CARD}{}", c.id)), words))))
            }));
        }
        v
    }

    fn card_strips(&self, id: &str) -> Vec<Strip<Message>> {
        let Some(b) = self.ctx.as_ref().map(|c| &c.board) else { return Vec::new() };
        let Some((ci, _)) = b.find_card(id) else { return Vec::new() };
        let id = id.to_string();
        let mut v = vec![item("Open", "square-pen", Message::OpenCard(id.clone()))];
        for (_, col) in b.columns.iter().enumerate().filter(|(i, _)| *i != ci) {
            v.push(Strip::new(format!("Move to {}", col.name), Badge::new("arrow-right", resolve(&col.color)), pick(Message::MoveCardTo(id.clone(), col.id.clone()))));
        }
        v.push(item("Archive", "archive", Message::ArchiveCard(id.clone())));
        v.push(item("Delete", "trash-2", Message::DeleteCard(id)).danger());
        v
    }

    fn column_strips(&self, id: &str) -> Vec<Strip<Message>> {
        let Some(col) = self.ctx.as_ref().and_then(|c| c.board.columns.iter().find(|c| c.id == id)) else { return Vec::new() };
        let (id, empty) = (id.to_string(), col.cards.is_empty());
        let mut limit = Strip::new("Card limit", Badge::new("gauge", resolve("yellow")), None);
        let set = |l: Option<u32>| Some(stay(Message::SetWip(id.clone(), l)));
        let more = col.wip_limit.map_or((col.cards.len() as u32).max(1), |l| l.saturating_add(1));
        limit.steps = Some((col.wip_limit.and_then(|l| set((l > 1).then(|| l - 1))), col.wip_limit.map_or("–".into(), |l| l.to_string()), set(Some(more))));
        let mut archive = item("Archive all cards", "archive", Message::ArchiveColumn(id.clone()));
        let mut delete = item("Delete column", "trash-2", Message::DeleteColumn(id.clone())).danger();
        if empty {
            archive.press = None;
        } else {
            delete.press = None;
            delete.label = "Delete (move its cards first)".into();
        }
        let board = self.ctx.as_ref().map(|c| &c.board).filter(|b| !self.shows_cloud() && b.columns.len() > 1 && b.columns.last().is_some_and(|c| c.id == id));
        let tidy = board.map(|b| {
            let now = self.prefs.tidy.get(&b.id).copied();
            let at = now.map_or(0, |d| super::TIDY.iter().position(|t| *t == d).map_or(1, |n| n + 1));
            let to = |n: usize| Some(stay(Message::Tidy(b.id.clone(), n.checked_sub(1).map(|n| super::TIDY[n]))));
            let mut s = Strip::new("Archive old", Badge::new("archive", resolve("green")), None);
            s.note = "If untouched".into();
            s.steps = Some(((at > 0).then(|| to(at - 1)).flatten(), now.map_or("Off".into(), |d| format!("{d} d")), (at < super::TIDY.len()).then(|| to(at + 1)).flatten()));
            s
        });
        let mut all = vec![
            item("Rename", "pencil", Message::StartEdit(Editing::ColumnName { column_id: id.clone(), value: col.name.clone() })),
            Strip::new("Color and icon", Badge::new("palette", resolve(&col.color)), pick(Message::OpenPicker(super::PickTarget::Column(id.clone())))),
            limit,
            archive,
            delete,
        ];
        if let Some(s) = tidy {
            all.insert(3, s);
        }
        all
    }

    fn board_strips(&self, id: &str) -> Vec<Strip<Message>> {
        let Some((_, name)) = self.boards.iter().find(|(b, _)| b == id) else { return Vec::new() };
        let mut v = vec![
            item("Rename", "pencil", Message::StartEdit(Editing::BoardName { board_id: id.into(), value: name.clone() })),
            item("Color and icon", "palette", Message::OpenPicker(super::PickTarget::Board(id.into()))),
        ];
        v.push(item(if self.prefs.projects.contains_key(id) { "Change project folder" } else { "Choose project folder" }, "folder-git", Message::Branches(super::branches::Msg::Choose(id.into()))));
        let copy = |label: &str, icon: &str, m: cloud::Msg| Strip::new(label, Badge::new(icon, resolve("violet")), pick(Message::Copies(m)));
        let delete = Message::DeleteBoard(id.into());
        if !self.shows_cloud() {
            let mut up = copy("Copy to cloud", "cloud-upload", cloud::Msg::ToCloud(id.into()));
            if let Some(why) = self.cant_bring() {
                (up.press, up.note) = (None, why.into());
            }
            v.extend([up, item("Delete board", "trash-2", delete).danger()]);
            return v;
        }
        v.push(copy("Copy to this computer", "monitor-down", cloud::Msg::ToHere(id.into())));
        if self.account.as_ref().is_some_and(|a| super::team::owner(&a.team, &a.me)) {
            let sure = self.menu.as_ref().is_some_and(|m| m.sure);
            let mut strip = if sure {
                item("Delete for everyone?", "trash-2", delete).note("You can bring it back for 30 days".into())
            } else {
                Strip::new("Delete board", Badge::new("trash-2", resolve("red")), Some(stay(delete)))
            };
            if !self.can_ask() {
                (strip.press, strip.note) = (None, crate::cloud::line::OFFLINE.into());
            }
            v.push(strip.danger());
        }
        v
    }

    fn text_strips(&self, block: Option<usize>, selected: bool) -> Vec<Strip<Message>> {
        let only = |mut s: Strip<Message>| {
            if !selected {
                s.press = None;
            }
            s
        };
        let mut v = vec![
            only(item("Cut", "scissors", Message::Typed(Edit::Cut))),
            only(item("Copy", "copy", Message::Typed(Edit::Copy))),
            item("Paste", "clipboard-paste", Message::Typed(Edit::Paste)),
            item("Select all", "square-dashed-text", Message::Typed(Edit::SelectAll)),
        ];
        if let Some(i) = block {
            let code = self.docs.open.as_ref().is_some_and(|e| e.language(i).is_some() || e.raw(i));
            if !code {
                if let Some(goal) = self.docs.open.as_ref().and_then(|e| e.link_here(i)) {
                    v.insert(0, item("Open link", "external-link", Message::Docs(docs::Msg::Go(goal))));
                }
                v.push(item("Link a card or page", "link", Message::Docs(docs::Msg::AskMention(i))));
                v.push(item("Link a file", "file-symlink", Message::Docs(docs::Msg::PickLink(false))));
                v.push(item("Link a folder", "folder-symlink", Message::Docs(docs::Msg::PickLink(true))));
            }
            if selected && !code {
                v.push(item("Make it a link", "link", Message::Docs(docs::Msg::Editor(docs::editor::Msg::LinkAsk(i)))));
            }
            v.extend(self.block_strips(i));
        }
        v
    }

    /// What can be done with a whole line or piece of the open page.
    fn block_strips(&self, i: usize) -> Vec<Strip<Message>> {
        let Some(b) = self.docs.open.as_ref().and_then(|e| e.page.blocks.get(i)) else { return Vec::new() };
        let edit = |m| Message::Docs(docs::Msg::Editor(m));
        let mut v = Vec::new();
        if matches!(b.kind, Kind::Code { .. }) {
            v.push(item("Copy the code", "copy", edit(docs::editor::Msg::Copy(i))));
        }
        if b.kind == Kind::Markdown {
            let done = self.docs.open.as_ref().is_some_and(|e| e.raw(i));
            v.push(item(if done { "Done" } else { "Edit as Markdown" }, if done { "check" } else { "pencil" }, edit(docs::editor::Msg::Raw(i))));
            v.push(item("Copy as Markdown", "copy", edit(docs::editor::Msg::Copy(i))));
        }
        if b.kind == Kind::Text && is_web(b.text.trim()) {
            v.push(item("Show as a picture", "image", Message::Docs(docs::Msg::FetchPicture(i))));
        }
        if docs::editor::editable(&b.kind) {
            v.push(item("Turn into…", "shapes", Message::Menu(Msg::Toggle(MenuId::Doc(docs::toolbar::Menu::Kind(i))))));
        }
        v.push(item("Remove from page", "trash-2", edit(docs::editor::Msg::Remove(i))).danger());
        v
    }

    fn page_strips(&self, title: &str) -> Vec<Strip<Message>> {
        if !self.docs.pages.iter().any(|p| p == title) {
            return Vec::new();
        }
        let mut v = vec![
            item("New page", "plus", Message::Docs(docs::Msg::New)),
            item("Rename", "pencil", Message::Docs(docs::Msg::StartRename(title.into()))),
            item("Color and icon", "palette", Message::OpenPicker(super::PickTarget::Doc(title.into()))),
            item("Move to folder…", "folder-input", Message::Menu(Msg::Toggle(MenuId::Context(Target::Move(title.into()))))),
            item("Show in Explorer", "folder-open", Message::Docs(docs::Msg::Show(title.into()))),
            item("Delete", "trash-2", Message::Docs(docs::Msg::AskDelete(title.into()))).danger(),
        ];
        if self.docs.open.as_ref().is_none_or(|e| e.title != title) {
            v.insert(0, item("Open", "file-text", Message::Docs(docs::Msg::Open(title.into()))));
        }
        v
    }

    fn folder_strips(&self, name: &str) -> Vec<Strip<Message>> {
        if !self.docs.folders().iter().any(|f| f == name) {
            return Vec::new();
        }
        let mut v = vec![
            item("New page here", "plus", Message::Docs(docs::Msg::NewIn(name.into()))),
            item("Rename", "pencil", Message::Docs(docs::Msg::NameFolder(name.into()))),
            item("Color and icon", "palette", Message::OpenPicker(super::PickTarget::Doc(folder_key(name)))),
            item("New folder", "folder-plus", Message::Docs(docs::Msg::NewFolder(None))),
        ];
        v.push(item("Remove folder, keep pages", "folder-x", Message::Docs(docs::Msg::Unfold(name.into()))));
        v
    }

    fn move_strips(&self, title: &str) -> Vec<Strip<Message>> {
        if !self.docs.pages.iter().any(|p| p == title) {
            return Vec::new();
        }
        let now = folder(title).map(|f| f.0);
        let to = |f: Option<&str>| Message::Docs(docs::Msg::MoveTo(title.into(), f.map(String::from)));
        let mut v: Vec<_> = self.docs.folders().iter().map(|f| item(f.clone(), "folder", to(Some(f))).on(now.is_some_and(|n| same_folder(n, f)))).collect();
        v.push(item("New folder", "folder-plus", Message::Docs(docs::Msg::NewFolder(Some(title.into())))));
        if now.is_some() {
            v.push(item("No folder", "folder-output", to(None)));
        }
        v
    }

    fn file_strips(&self, name: &str) -> Vec<Strip<Message>> {
        if !self.docs.has_file(name) {
            return Vec::new();
        }
        let mut v = vec![item("Delete", "trash-2", Message::Docs(docs::Msg::RemoveFile(name.into()))).danger()];
        if kanban_core::markdown::media_kind(name).is_some() {
            v.insert(0, item("Open", "external-link", Message::Docs(docs::Msg::OpenFile(name.into()))));
        }
        v
    }

    /// A text box was right-clicked.
    pub(super) fn field_menu(&mut self, f: Field) -> Task<Message> {
        if !self.drag.is_idle() {
            return Task::none();
        }
        let page = self.docs.open.as_ref().filter(|_| self.tab == super::BoardTab::Docs && matches!(self.modal, super::Modal::None));
        let block = page.and_then(|e| (0..e.contents.len()).find(|i| f.id == Some(docs::editor::block_id(*i).into())));
        let text = match &self.modal {
            super::Modal::CardEditor(s) => s.typing.as_ref().map(|t| &t.text),
            _ => page.zip(block).map(|(e, i)| &e.contents[i]),
        };
        let selected = f.selected.unwrap_or_else(|| text.is_some_and(|t| t.selection().is_some()));
        self.open_menu(MenuId::Context(Target::Text { block, selected }))
    }

    fn filter_groups(&self) -> Vec<Group> {
        use filter_bar::Msg as F;
        let Some(ctx) = &self.ctx else { return Vec::new() };
        let (s, f, dir) = (&ctx.board.settings, &self.filter, self.store.data_dir());
        let p = |m: F| pick(Message::Filter(m));
        let group = |title: &'static str, list: &[Entry], none: &str, chosen: &[Option<String>], make: fn(Option<String>) -> F| {
            let mut strips: Vec<_> = list
                .iter()
                .map(|e| {
                    let v = Some(e.id.clone());
                    Strip::new(e.name.clone(), Badge::entry(e, dir), p(make(v.clone()))).on(chosen.contains(&v))
                })
                .collect();
            strips.push(Strip::new(none, Badge::new("ban", tok().muted), p(make(None))).on(chosen.contains(&None)));
            Group { title, strips }
        };
        let due = [(DueFilter::Overdue, "Overdue", "red"), (DueFilter::Next7Days, "Next 7 days", "yellow"), (DueFilter::NoDate, "No date", "slate")]
            .map(|(d, label, c)| Strip::new(label, Badge::new("calendar", resolve(c)), p(F::Due(d))).on(f.due == Some(d)));
        let mut more = vec![item("Touched by AI", "sparkles", Message::Filter(F::Claude)).on(f.touched_by_claude)];
        let mut clear = item("Clear all", "x", Message::Filter(F::Clear));
        if filter_bar::active_count(f) == 0 {
            clear.press = None;
        }
        more.push(clear);
        let who: Vec<_> = (self.teammates().into_iter())
            .map(|(id, w)| {
                let on = f.people.contains(&id);
                Strip::new(if w.me { "Mine".into() } else { w.name }, Badge::letter(w.letter, w.color), p(F::Person(id))).on(on)
            })
            .collect();
        let who = (!who.is_empty()).then_some(Group { title: "Who", strips: who });
        who.into_iter().chain([
            group("Priority", &s.priorities, "No priority", &f.priorities, F::Priority),
            group("Type", &s.types, "No type", &f.types, F::Type),
            group("Tag", &s.tags, "No tag", &f.tags, F::Tag),
            Group { title: "Due", strips: due.into() },
            Group { title: "More", strips: more },
        ])
        .collect()
    }

    /// The open menu's strips that match what was typed.
    fn menu_shown(&self) -> Vec<Group> {
        let Some(open) = &self.menu else { return Vec::new() };
        let mut groups = self.menu_groups(&open.id);
        let q = open.query.trim().to_lowercase();
        if !q.is_empty() && open.id.circles().is_none() {
            for g in &mut groups {
                g.strips.retain(|s| s.label.to_lowercase().contains(&q));
            }
        }
        groups
    }

    pub(super) fn open_menu(&mut self, id: MenuId) -> Task<Message> {
        let strips: Vec<_> = self.menu_groups(&id).into_iter().flat_map(|g| g.strips).collect();
        if strips.is_empty() {
            self.menu = None;
            return Task::none();
        }
        let now = strips.iter().position(|s| s.on).unwrap_or(0);
        let many = id.circles().is_none() && has_search(&id, strips.len());
        self.menu = Some(Open { id, query: String::new(), at: None, point: self.cursor, naming: false, bad: false, sure: false });
        if !many {
            return Task::none();
        }
        let y = (now as f32 - 2.0).max(0.0) * (strip_height() + GAP);
        Task::batch([
            iced::widget::operation::focus(SEARCH),
            iced::widget::operation::scroll_to(LIST, iced::widget::operation::AbsoluteOffset { x: 0.0, y }),
        ])
    }

    /// Leaving the list of `[[` without a pick goes on typing after it.
    pub(super) fn close_menu(&mut self) -> Task<Message> {
        match self.menu.take().map(|o| o.id) {
            Some(MenuId::Mention(i)) => iced::widget::operation::focus(docs::editor::block_id(i)),
            _ => Task::none(),
        }
    }

    pub(super) fn menu_msg(&mut self, m: Msg) -> Task<Message> {
        match m {
            Msg::Toggle(id) if self.menu_open(&id) => self.menu = None,
            Msg::Toggle(id) => {
                if id == MenuId::Profile {
                    // Nothing tells of the team while this computer's boards show.
                    self.read_account();
                }
                return self.open_menu(id);
            }
            Msg::Close => return self.close_menu(),
            Msg::Query(q) => {
                if let Some(o) = &mut self.menu {
                    o.query = q;
                    o.bad = false;
                    o.at = o.id.circles().is_none().then_some(0);
                }
            }
            Msg::Key(k) => {
                let strips: Vec<_> = self.menu_shown().into_iter().flat_map(|g| g.strips).collect();
                let Some(o) = &mut self.menu else { return Task::none() };
                let can = |i: &usize| strips[*i].press.is_some();
                let n = strips.len();
                // From nowhere, the arrows start at the current choice.
                let at = o.at.filter(|a| *a < n);
                let first = strips.iter().position(|s| s.on && s.press.is_some());
                match k {
                    Press::Down => o.at = at.map_or(first.or((0..n).find(can)), |a| (a + 1..n).chain(0..=a).find(can)),
                    Press::Up => o.at = at.map_or(first.or((0..n).rev().find(can)), |a| (0..a).rev().chain((a..n).rev()).find(can)),
                    Press::Enter => {
                        if let Some(m) = at.and_then(|a| strips.into_iter().nth(a)).and_then(|s| s.press) {
                            return self.update(m);
                        }
                        if let Some(d) = o.id.circles()
                            && (o.naming || !o.query.trim().is_empty())
                        {
                            return self.detail_typed(d);
                        }
                    }
                }
                let many = o.id.circles().is_none() && has_search(&o.id, n);
                if let (true, Some(a)) = (many, o.at) {
                    let y = (a as f32 - 2.0).max(0.0) * (strip_height() + GAP);
                    return iced::widget::operation::scroll_to(LIST, iced::widget::operation::AbsoluteOffset { x: 0.0, y });
                }
            }
            Msg::Pick(m) => {
                if self.menu.as_ref().is_some_and(|o| !o.id.stays()) {
                    self.menu = None;
                }
                return self.update(*m);
            }
            Msg::Stay(m) => return self.update(*m),
        }
        Task::none()
    }

    /// Closes a menu whose card, column or board is gone.
    pub(super) fn drop_stale_menu(&mut self) {
        if let Some(o) = &self.menu
            && self.menu_groups(&o.id).iter().all(|g| g.strips.is_empty())
        {
            self.menu = None;
        }
    }

    /// `anchor`, with menu `id` next to it while that is open.
    pub fn with_menu<'a>(&'a self, id: MenuId, at: At, anchor: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
        let open = self.menu.as_ref().filter(|o| o.id == id);
        popup(anchor, open.map(|o| Menu { content: self.menu_view(o), at, close: Message::Menu(Msg::Close), key: Box::new(|k| Message::Menu(Msg::Key(k))), across: (o.id.circles().is_some() || matches!(o.id, MenuId::Doc(_))) && o.query.is_empty() }))
    }

    /// The open right-click menu.
    pub fn context_menu(&self) -> Option<Element<'_, Message>> {
        let o = self.menu.as_ref().filter(|o| matches!(o.id, MenuId::Context(_)))?;
        Some(self.with_menu(o.id.clone(), At::Point(o.point), iced::widget::Space::new()))
    }

    fn menu_view<'a>(&'a self, o: &'a Open) -> Element<'a, Message> {
        if let Some(d) = o.id.circles() {
            return self.circles(d, o);
        }
        if let MenuId::Doc(_) = o.id {
            return super::details::ring(self.menu_groups(&o.id).into_iter().flat_map(|g| g.strips).collect(), o.at, None);
        }
        // Room for shadows, which a scrolling area would cut off.
        let padding = iced::Padding::new(2.0).right(16.0).bottom(14.0);
        if o.id == MenuId::Messages && !self.said().is_empty() {
            return scroll(scrollable(container(self.message_list(o.at)).padding(padding)).id(LIST));
        }
        let groups = self.menu_shown();
        let all = self.menu_groups(&o.id).iter().map(|g| g.strips.len()).sum::<usize>();
        let mut i = 0;
        let grouped = groups.len() > 1;
        let mut lists: Vec<Element<'a, Message>> = groups
            .into_iter()
            .map(|g| {
                let mut c = column![].spacing(GAP).width(ts(if grouped { 190.0 } else { WIDTH }));
                if !g.title.is_empty() {
                    c = c.push(container(text(g.title).size(ts(12.0)).font(SEMIBOLD)).padding([3, 10]).style(theme::fill(theme::alpha(tok().bg, 0.88), 10.0)));
                }
                for (n, s) in g.strips.into_iter().enumerate() {
                    c = c.push(strip(s, o.at == Some(i), if grouped { n } else { i }));
                    i += 1;
                }
                c.into()
            })
            .collect();
        if grouped {
            return scroll(scrollable(container(row(lists).spacing(12).wrap().vertical_spacing(14)).padding(padding)).id(LIST));
        }
        let list = lists.pop().unwrap_or_else(|| column![].into());
        let above = if o.id == MenuId::Waits { self.waits_list() } else { None };
        let list = column![].push(above).push(list).spacing(GAP).width(ts(WIDTH));
        if !has_search(&o.id, all) {
            return scroll(scrollable(container(list).padding(padding)).id(LIST));
        }
        let none = (i == 0).then(|| container(text("Nothing matches").size(ts(13.0)).color(SOFT)).padding([8, 12]).style(theme::fill(tok().strip, 14.0)));
        let find = container(well(text_input(if o.id == MenuId::Detail(Detail::Links) { "Find a page, or paste an address or path" } else { "Find…" }, &o.query).id(SEARCH).on_input(|q| Message::Menu(Msg::Query(q))).size(ts(13.0)).padding([10, 14]).style(theme::text_input_style), false)).width(ts(WIDTH));
        let all = column![find, none, container(scroll(scrollable(container(list).padding(padding)).id(LIST))).max_height(ts(330.0))].spacing(GAP).width(Length::Shrink);
        container(all).id("menu-back").padding(8).style(theme::menu_back).into()
    }
}

const GAP: f32 = 6.0;

/// Long lists get a search box; a card's links always do.
fn has_search(id: &MenuId, strips: usize) -> bool {
    matches!(id, MenuId::Detail(Detail::Links) | MenuId::Mention(_)) || (strips > MANY && *id != MenuId::Messages && !id.stays() && !matches!(id, MenuId::Doc(_)))
}

fn time_strip(t: jiff::civil::Time, on: bool, m: preferences::Msg) -> Strip<Message> {
    item(preferences::clock(t), "clock", Message::Prefs(m)).on(on)
}

/// Today's layout choices and the swimlanes.
fn view_groups(l: &Layout) -> Vec<Group> {
    let set = |l: Layout| pick(Message::SetLayout(l));
    let l = *l;
    let lanes = l.swimlanes.is_some();
    let s = |label: &str, icon: &str, on: bool, to: Option<Layout>| Strip::new(label, Badge::new(icon, tok().accent), to.and_then(set)).on(on);
    let mut arrange: Vec<_> = [(LayoutMode::Row, "One row", "columns-3"), (LayoutMode::Wrap, "Rows", "layout-grid"), (LayoutMode::Stack, "Stacked", "rows-3")]
        .map(|(mode, label, icon)| s(label, icon, !lanes && l.mode == mode, (!lanes).then_some(Layout { mode, ..l })))
        .into();
    if !lanes && l.mode == LayoutMode::Wrap {
        let n = super::board_view::per_row(&l) as u8;
        let step = |n: u8| stay(Message::SetLayout(Layout { per_row: n, ..l }));
        let mut per = s("Per row", "grip", false, None);
        per.steps = Some(((n > 2).then(|| step(n - 1)), n.to_string(), (n < 6).then(|| step(n + 1))));
        arrange.push(per);
    }
    let by = [(None, "No lanes", "ban"), (Some(LaneBy::Priority), "By priority", "flag"), (Some(LaneBy::Type), "By type", "shapes"), (Some(LaneBy::Tag), "By tag", "tag")]
        .map(|(by, label, icon)| s(label, icon, l.swimlanes == by, Some(Layout { swimlanes: by, ..l })));
    let width = [(CardWidth::S, "Narrow"), (CardWidth::M, "Normal"), (CardWidth::L, "Wide"), (CardWidth::Xl, "Extra wide")]
        .map(|(w, label)| s(label, "move-horizontal", l.card_width == w, Some(Layout { card_width: w, ..l })));
    let height = [(CardHeight::Compact, "Compact"), (CardHeight::Comfortable, "Comfortable"), (CardHeight::Tall, "Tall")]
        .map(|(h, label)| s(label, "move-vertical", l.card_height == h, Some(Layout { card_height: h, ..l })));
    vec![
        Group { title: if lanes { "Columns (lanes use one row)" } else { "Columns" }, strips: arrange },
        Group { title: "Lanes", strips: by.into() },
        Group { title: "Card width", strips: width.into() },
        Group { title: "Card height", strips: height.into() },
    ]
}

/// A closed dropdown that opens menu `id`.
pub fn dropdown<'a>(app: &'a App, id: MenuId, label: String, icon: &str, color: Color, width: impl Into<Length>) -> Element<'a, Message> {
    let f = controls::field(label, Badge::new(icon, color), width, app.menu_open(&id), Message::Menu(Msg::Toggle(id.clone())));
    app.with_menu(id, At::Below, f)
}
