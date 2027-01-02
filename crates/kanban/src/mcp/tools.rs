//! Every MCP tool. Each is one core op (or a read), made as Claude.
use super::{Server, out, resolve};
use kanban_core::activity::ActivityEntry;
use kanban_core::ids::new_id;
use kanban_core::model::{Card, ChecklistItem, Column, Comment, EntryKind, PALETTE};
use kanban_core::ops::{CardPatch, ColumnPatch, Op};
use kanban_core::presets::Preset;
use kanban_core::ops::docs;
use kanban_core::search::{DueFilter, Filter, matches};
use rmcp::handler::server::wrapper::Parameters;
use rmcp::{tool, tool_router};
use schemars::JsonSchema;
use serde::Deserialize;

pub type ToolResult = Result<String, String>;

pub(super) fn json(v: &impl serde::Serialize) -> ToolResult {
    serde_json::to_string(v).map_err(|e| e.to_string())
}

#[derive(Deserialize, JsonSchema)]
pub struct BoardArg {
    /// Board id or name.
    pub board: String,
}

#[derive(Deserialize, JsonSchema)]
pub struct CardArg {
    /// Board id or name.
    pub board: String,
    /// Card id or title.
    pub card: String,
}

#[derive(Deserialize, JsonSchema)]
pub struct SearchArg {
    /// Board id or name.
    pub board: String,
    /// Words to find in titles and descriptions.
    pub text: Option<String>,
    /// Priority names or ids; "none" = no priority. Any of them matches.
    #[serde(default)]
    pub priorities: Vec<String>,
    /// Type names or ids; "none" = no type.
    #[serde(default)]
    pub types: Vec<String>,
    /// Tag names or ids; "none" = no tags.
    #[serde(default)]
    pub tags: Vec<String>,
    /// "overdue", "next_7_days" or "no_date".
    pub due: Option<String>,
    /// Only cards Claude moved or commented on.
    #[serde(default)]
    pub touched_by_claude: bool,
}

#[derive(Deserialize, JsonSchema)]
pub struct DocArg {
    /// Board id or name.
    pub board: String,
    /// Page title.
    pub title: String,
}

/// Lets JSON `null` ("clear it") differ from a missing field ("leave it").
fn double<'de, T: Deserialize<'de>, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Option<T>>, D::Error> {
    Option::<T>::deserialize(d).map(Some)
}

fn date(s: &str) -> Result<jiff::civil::Date, String> {
    s.trim().parse().map_err(|_| format!("\"{s}\" isn't a date; use YYYY-MM-DD"))
}

/// `{"done": <activity text>}` plus any ids.
fn done(e: &ActivityEntry, extra: serde_json::Value) -> ToolResult {
    let mut v = serde_json::json!({"done": e.text});
    if let (Some(m), serde_json::Value::Object(x)) = (v.as_object_mut(), extra) {
        m.extend(x);
    }
    json(&v)
}

#[derive(Deserialize, JsonSchema)]
pub struct NewBoardArg {
    pub name: String,
    /// "software", "personal" or "simple" (default).
    pub preset: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
pub struct RenameBoardArg {
    /// Board id or name.
    pub board: String,
    pub name: String,
}

#[derive(Deserialize, JsonSchema)]
pub struct AddColumnArg {
    /// Board id or name.
    pub board: String,
    pub name: String,
    /// 0-based; the end if left out.
    pub position: Option<usize>,
}

#[derive(Deserialize, JsonSchema)]
pub struct ColumnNameArg {
    /// Board id or name.
    pub board: String,
    /// Column id or name.
    pub column: String,
    pub name: String,
}

#[derive(Deserialize, JsonSchema)]
pub struct MoveColumnArg {
    /// Board id or name.
    pub board: String,
    /// Column id or name.
    pub column: String,
    /// 0-based final position.
    pub position: usize,
}

#[derive(Deserialize, JsonSchema)]
pub struct WipArg {
    /// Board id or name.
    pub board: String,
    /// Column id or name.
    pub column: String,
    /// 1 or more, or null to clear.
    pub limit: Option<u32>,
}

#[derive(Deserialize, JsonSchema)]
pub struct CheckItem {
    pub text: String,
    #[serde(default)]
    pub done: bool,
}

#[derive(Deserialize, JsonSchema)]
pub struct NewCardArg {
    /// Board id or name.
    pub board: String,
    /// Column id or name.
    pub column: String,
    pub title: String,
    pub description: Option<String>,
    /// Type id or name.
    #[serde(rename = "type")]
    pub card_type: Option<String>,
    /// Priority id or name.
    pub priority: Option<String>,
    /// Tag ids or names.
    #[serde(default)]
    pub tags: Vec<String>,
    /// YYYY-MM-DD.
    pub due: Option<String>,
    /// 0-based; the end if left out.
    pub position: Option<usize>,
}

/// Each field: leave it out to keep, `null` to clear (where clearing makes sense).
#[derive(Deserialize, JsonSchema)]
pub struct UpdateCardArg {
    /// Board id or name.
    pub board: String,
    /// Card id or title.
    pub card: String,
    pub title: Option<String>,
    pub description: Option<String>,
    /// Type id or name, or null.
    #[serde(rename = "type", default, deserialize_with = "double")]
    pub card_type: Option<Option<String>>,
    /// Priority id or name, or null.
    #[serde(default, deserialize_with = "double")]
    pub priority: Option<Option<String>>,
    /// Replaces all tags (ids or names).
    pub tags: Option<Vec<String>>,
    /// A palette name or #rrggbb, or null.
    #[serde(default, deserialize_with = "double")]
    pub color: Option<Option<String>>,
    /// YYYY-MM-DD, or null.
    #[serde(default, deserialize_with = "double")]
    pub due: Option<Option<String>>,
    /// Replaces the whole checklist.
    pub checklist: Option<Vec<CheckItem>>,
    /// Replaces all links: doc page titles, web addresses (https://…), and files or folders of this computer (file:src/main.rs from the board's project folder, or file:///C:/a%20b.txt), git branches (branch:feature/x) and commits (commit:1a2b3c4). Link a card to the branch it is worked on: the app then shows how far that is.
    pub links: Option<Vec<String>>,
}

#[derive(Deserialize, JsonSchema)]
pub struct MoveCardArg {
    /// Board id or name.
    pub board: String,
    /// Card id or title.
    pub card: String,
    /// Target column id or name.
    pub column: String,
    /// 0-based final position in that column; the end if left out.
    pub position: Option<usize>,
}

#[derive(Deserialize, JsonSchema)]
pub struct CommentArg {
    /// Board id or name.
    pub board: String,
    /// Card id or title.
    pub card: String,
    pub text: String,
}

#[derive(Deserialize, JsonSchema)]
pub struct RestoreArg {
    /// Board id or name.
    pub board: String,
    /// Archived card id or title.
    pub card: String,
    /// Column id or name; its old column if left out.
    pub column: Option<String>,
    /// 0-based; the end if left out.
    pub position: Option<usize>,
}

#[derive(Deserialize, JsonSchema)]
pub struct NewEntryArg {
    /// Board id or name.
    pub board: String,
    pub name: String,
    /// A palette name (violet, blue, cyan, green, yellow, orange, red, pink, slate) or #rrggbb.
    pub color: Option<String>,
    /// Types only: "builtin:<lucide icon name>".
    pub icon: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
pub struct UpdateEntryArg {
    /// Board id or name.
    pub board: String,
    /// Id or current name.
    pub entry: String,
    pub name: Option<String>,
    pub color: Option<String>,
    /// Types only; null removes the icon.
    #[serde(default, deserialize_with = "double")]
    pub icon: Option<Option<String>>,
}

#[derive(Deserialize, JsonSchema)]
pub struct EntryArg {
    /// Board id or name.
    pub board: String,
    /// Id or name.
    pub entry: String,
}

#[derive(Deserialize, JsonSchema)]
pub struct EditDocArg {
    /// Board id or name.
    pub board: String,
    /// Page title.
    pub title: String,
    /// Text that is on the page exactly once, such as one table row.
    pub old_text: String,
    /// What takes its place; empty removes it.
    pub new_text: String,
}

#[derive(Deserialize, JsonSchema)]
pub struct RenameDocArg {
    /// Board id or name.
    pub board: String,
    /// Page title.
    pub title: String,
    /// The whole new title. "Folder - Name" puts the page in that folder, "Name" in none.
    pub new_title: String,
}

#[derive(Deserialize, JsonSchema)]
pub struct FindDocArg {
    /// Board id or name.
    pub board: String,
    /// Words as they stand together on a line; upper and lower case are the same.
    pub text: String,
}

fn page_key(board: &str, title: &str) -> (String, String) {
    (board.into(), title.to_lowercase())
}

fn fingerprint(text: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::hash::DefaultHasher::new();
    text.hash(&mut h);
    h.finish()
}

#[derive(Deserialize, JsonSchema)]
pub struct WriteDocArg {
    /// Board id or name.
    pub board: String,
    /// Page title (an existing page is matched case-insensitively).
    pub title: String,
    pub markdown: String,
}

#[derive(Deserialize, JsonSchema)]
pub struct ColumnArg {
    /// Board id or name.
    pub board: String,
    /// Column id or name.
    pub column: String,
}

fn ids(settings: &kanban_core::model::Settings, kind: EntryKind, keys: &[String]) -> Result<Vec<Option<String>>, String> {
    keys.iter()
        .map(|k| if k.trim().eq_ignore_ascii_case("none") { Ok(None) } else { resolve::entry(settings, kind, k).map(Some) })
        .collect()
}

#[tool_router(router = tools_router, vis = "pub(super)")]
impl Server {
    #[tool(description = "List the boards you can see, as [{id, name}].")]
    async fn list_boards(&self) -> ToolResult {
        let hidden = self.hidden()?;
        let boards = self.store.list_boards().map_err(|e| e.to_string())?;
        let v: Vec<_> = boards
            .into_iter()
            .filter(|(id, _)| !hidden.contains(id))
            .map(|(id, name)| serde_json::json!({"id": id, "name": name}))
            .collect();
        json(&v)
    }

    #[tool(description = "A board's columns with their cards, plus its types, priorities and tags, and the project's folder if it has one.")]
    async fn get_board(&self, Parameters(a): Parameters<BoardArg>) -> ToolResult {
        let (_, ctx) = self.board(&a.board)?;
        json(&out::board(&ctx.board, self.prefs()?.projects.get(&ctx.board.id).map(|p| p.as_path())))
    }

    #[tool(description = "One card in full: description, checklist, comments.")]
    async fn get_card(&self, Parameters(a): Parameters<CardArg>) -> ToolResult {
        let (_, ctx) = self.board(&a.board)?;
        let id = resolve::card(&ctx.board, &a.card)?;
        let (ci, ki) = ctx.board.find_card(&id).ok_or("card vanished")?;
        let col = &ctx.board.columns[ci];
        json(&out::card_full(&ctx.board, &col.cards[ki], &col.name))
    }

    #[tool(description = "Cards matching every given filter (values within one filter are alternatives).")]
    async fn search_cards(&self, Parameters(a): Parameters<SearchArg>) -> ToolResult {
        let (_, ctx) = self.board(&a.board)?;
        let s = &ctx.board.settings;
        let due = match a.due.as_deref().map(str::trim) {
            None | Some("") => None,
            Some("overdue") => Some(DueFilter::Overdue),
            Some("next_7_days") => Some(DueFilter::Next7Days),
            Some("no_date") => Some(DueFilter::NoDate),
            Some(other) => return Err(format!("due must be overdue, next_7_days or no_date, not \"{other}\"")),
        };
        let f = Filter {
            text: a.text,
            priorities: ids(s, EntryKind::Priority, &a.priorities)?,
            types: ids(s, EntryKind::Type, &a.types)?,
            tags: ids(s, EntryKind::Tag, &a.tags)?,
            due,
            people: Vec::new(),
            touched_by_claude: a.touched_by_claude,
        };
        let today = jiff::ZonedDateTime::now().date();
        let hits: Vec<_> = ctx
            .board
            .columns
            .iter()
            .flat_map(|col| col.cards.iter().filter(|c| matches(c, &ctx.board.settings, &f, today)).map(|c| out::card(&ctx.board, c, &col.name)))
            .collect();
        json(&hits)
    }

    #[tool(description = "Archived cards, newest first, as [{id, title, archived_at, from_column}].")]
    async fn list_archive(&self, Parameters(a): Parameters<BoardArg>) -> ToolResult {
        let (_, ctx) = self.board(&a.board)?;
        let mut v: Vec<_> = ctx
            .archive
            .iter()
            .map(|x| serde_json::json!({"id": x.card.id, "title": x.card.title, "archived_at": x.archived_at, "from_column": x.from_column_name}))
            .collect();
        v.reverse();
        json(&v)
    }

    #[tool(description = "The board's doc page titles. \"Folder - Name\" is a page in a folder; its name alone finds it too, when only one page has it.")]
    async fn list_docs(&self, Parameters(a): Parameters<BoardArg>) -> ToolResult {
        let (_, ctx) = self.board(&a.board)?;
        json(&docs::list_docs(&ctx.docs_dir).map_err(|e| e.to_string())?)
    }

    #[tool(description = "A doc page as Markdown. [[Page title]] links to another page, [words](card:<card id>) to a card, [words](src/main.rs) or [words](file:///C:/a%20b.txt) to a file or folder (a plain path starts at the board's project folder), [words](branch:feature/x) to a git branch, [words](commit:1a2b3c4) to a commit.")]
    async fn read_doc(&self, Parameters(a): Parameters<DocArg>) -> ToolResult {
        let (_, ctx) = self.board(&a.board)?;
        let titles = docs::list_docs(&ctx.docs_dir).map_err(|e| e.to_string())?;
        let title = resolve::doc(&titles, &a.title)?;
        let markdown = docs::read_doc(&ctx.docs_dir, &title).map_err(|e| e.to_string())?;
        self.knows(&ctx.board.id, &title, &markdown);
        json(&serde_json::json!({"title": title, "markdown": markdown}))
    }

    #[tool(description = "Create a board. Returns its id.")]
    async fn create_board(&self, Parameters(a): Parameters<NewBoardArg>) -> ToolResult {
        let preset = match a.preset.as_deref().map(|p| p.trim().to_lowercase()).as_deref() {
            None | Some("") | Some("simple") => Preset::Simple,
            Some("software") => Preset::Software,
            Some("personal") => Preset::Personal,
            Some(other) => return Err(format!("preset must be software, personal or simple, not \"{other}\"")),
        };
        let name = a.name.trim();
        if name.is_empty() {
            return Err("A board needs a name".into());
        }
        let id = self.store.create_board(name, preset).map_err(|e| e.to_string())?;
        json(&serde_json::json!({"done": format!("Created board {name}"), "id": id}))
    }

    #[tool(description = "Rename a board.")]
    async fn rename_board(&self, Parameters(a): Parameters<RenameBoardArg>) -> ToolResult {
        let (id, _) = self.board(&a.board)?;
        done(&self.exec(&id, Op::RenameBoard { name: a.name.trim().into() })?, serde_json::json!({}))
    }

    #[tool(description = "Add a column. Returns its id.")]
    async fn add_column(&self, Parameters(a): Parameters<AddColumnArg>) -> ToolResult {
        let (id, ctx) = self.board(&a.board)?;
        let n = ctx.board.columns.len();
        let column = Column {
            id: new_id(),
            name: a.name.trim().into(),
            color: PALETTE[n % PALETTE.len()].into(),
            icon: None,
            wip_limit: None,
            cards: Vec::new(),
        };
        let cid = column.id.clone();
        done(&self.exec(&id, Op::AddColumn { column, index: a.position.unwrap_or(n) })?, serde_json::json!({"id": cid}))
    }

    #[tool(description = "Rename a column.")]
    async fn rename_column(&self, Parameters(a): Parameters<ColumnNameArg>) -> ToolResult {
        let (id, ctx) = self.board(&a.board)?;
        let column_id = resolve::column(&ctx.board, &a.column)?;
        let patch = ColumnPatch { name: Some(a.name.trim().into()), ..Default::default() };
        done(&self.exec(&id, Op::UpdateColumn { column_id, patch })?, serde_json::json!({}))
    }

    #[tool(description = "Move a column to a 0-based position.")]
    async fn move_column(&self, Parameters(a): Parameters<MoveColumnArg>) -> ToolResult {
        let (id, ctx) = self.board(&a.board)?;
        let column_id = resolve::column(&ctx.board, &a.column)?;
        let to_index = a.position.min(ctx.board.columns.len().saturating_sub(1));
        done(&self.exec(&id, Op::MoveColumn { column_id, to_index })?, serde_json::json!({}))
    }

    #[tool(description = "Set a column's WIP limit (soft: it warns, never blocks), or null to clear it.")]
    async fn set_wip_limit(&self, Parameters(a): Parameters<WipArg>) -> ToolResult {
        if a.limit == Some(0) {
            return Err("WIP limit must be 1 or more, or null to clear".into());
        }
        let (id, ctx) = self.board(&a.board)?;
        let column_id = resolve::column(&ctx.board, &a.column)?;
        let patch = ColumnPatch { wip_limit: Some(a.limit), ..Default::default() };
        done(&self.exec(&id, Op::UpdateColumn { column_id, patch })?, serde_json::json!({}))
    }

    #[tool(description = "Create a card. Returns its id.")]
    async fn create_card(&self, Parameters(a): Parameters<NewCardArg>) -> ToolResult {
        let (id, ctx) = self.board(&a.board)?;
        let b = &ctx.board;
        let column_id = resolve::column(b, &a.column)?;
        let title = a.title.trim();
        if title.is_empty() {
            return Err("A card needs a title".into());
        }
        let mut card = Card::new(title, jiff::Timestamp::now());
        card.description = a.description.unwrap_or_default();
        card.card_type = a.card_type.map(|t| resolve::entry(&b.settings, EntryKind::Type, &t)).transpose()?;
        card.priority = a.priority.map(|p| resolve::entry(&b.settings, EntryKind::Priority, &p)).transpose()?;
        card.tags = a.tags.iter().map(|t| resolve::entry(&b.settings, EntryKind::Tag, t)).collect::<Result<_, _>>()?;
        card.due = a.due.as_deref().map(date).transpose()?;
        let len = b.columns[b.column_index(&column_id).ok_or("column vanished")?].cards.len();
        let card_id = card.id.clone();
        let op = Op::AddCard { column_id, index: a.position.unwrap_or(len), card };
        done(&self.exec(&id, op)?, serde_json::json!({"id": card_id}))
    }

    #[tool(description = "Change any of a card's fields.")]
    async fn update_card(&self, Parameters(a): Parameters<UpdateCardArg>) -> ToolResult {
        let (id, ctx) = self.board(&a.board)?;
        let s = &ctx.board.settings;
        let card_id = resolve::card(&ctx.board, &a.card)?;
        let entry = |kind, v: Option<Option<String>>| v.map(|o| o.map(|k| resolve::entry(s, kind, &k)).transpose()).transpose();
        let patch = CardPatch {
            title: a.title.map(|t| t.trim().to_string()),
            description: a.description,
            card_type: entry(EntryKind::Type, a.card_type)?,
            priority: entry(EntryKind::Priority, a.priority)?,
            color: a.color,
            links: a.links,
            tags: a.tags.map(|t| t.iter().map(|k| resolve::entry(s, EntryKind::Tag, k)).collect::<Result<_, _>>()).transpose()?,
            due: a.due.map(|o| o.as_deref().map(date).transpose()).transpose()?,
            checklist: a.checklist.map(|l| l.into_iter().map(|i| ChecklistItem::new(i.text, i.done)).collect()),
            people: None,
        };
        if patch == CardPatch::default() {
            return Err("Nothing to change: give at least one field".into());
        }
        done(&self.exec(&id, Op::UpdateCard { card_id, patch })?, serde_json::json!({}))
    }

    #[tool(description = "Move a card to a column, at a 0-based final position (the end if left out).")]
    async fn move_card(&self, Parameters(a): Parameters<MoveCardArg>) -> ToolResult {
        let (id, ctx) = self.board(&a.board)?;
        let b = &ctx.board;
        let card_id = resolve::card(b, &a.card)?;
        let to_column = resolve::column(b, &a.column)?;
        let target = &b.columns[b.column_index(&to_column).ok_or("column vanished")?];
        // The card leaves its own column first, so that column has one slot fewer.
        let len = target.cards.len() - usize::from(target.cards.iter().any(|k| k.id == card_id));
        let to_index = a.position.unwrap_or(len).min(len);
        done(&self.exec(&id, Op::MoveCard { card_id, to_column, to_index })?, serde_json::json!({}))
    }

    #[tool(description = "Comment on a card. It is shown as written by AI.")]
    async fn add_comment(&self, Parameters(a): Parameters<CommentArg>) -> ToolResult {
        let (id, ctx) = self.board(&a.board)?;
        let card_id = resolve::card(&ctx.board, &a.card)?;
        if a.text.trim().is_empty() {
            return Err("A comment needs text".into());
        }
        let comment = Comment { id: new_id(), author: kanban_core::model::Author::Claude, text: a.text, at: jiff::Timestamp::now(), who: None };
        done(&self.exec(&id, Op::AddComment { card_id, comment })?, serde_json::json!({}))
    }

    #[tool(description = "Archive a card (it can be restored).")]
    async fn archive_card(&self, Parameters(a): Parameters<CardArg>) -> ToolResult {
        let (id, ctx) = self.board(&a.board)?;
        let card_id = resolve::card(&ctx.board, &a.card)?;
        done(&self.exec(&id, Op::ArchiveCard { card_id })?, serde_json::json!({}))
    }

    #[tool(description = "Bring an archived card back, to its old column unless one is given.")]
    async fn restore_card(&self, Parameters(a): Parameters<RestoreArg>) -> ToolResult {
        let (id, ctx) = self.board(&a.board)?;
        let card_id = resolve::archived(&ctx.archive, &a.card)?;
        let to_column = a.column.map(|c| resolve::column(&ctx.board, &c)).transpose()?;
        done(&self.exec(&id, Op::RestoreCard { card_id, to_column, to_index: a.position })?, serde_json::json!({}))
    }

    #[tool(description = "Add a priority (last = least important). Returns its id.")]
    async fn add_priority(&self, Parameters(a): Parameters<NewEntryArg>) -> ToolResult {
        self.add_entry(EntryKind::Priority, a)
    }
    #[tool(description = "Add a card type. Returns its id.")]
    async fn add_type(&self, Parameters(a): Parameters<NewEntryArg>) -> ToolResult {
        self.add_entry(EntryKind::Type, a)
    }
    #[tool(description = "Add a tag. Returns its id.")]
    async fn add_tag(&self, Parameters(a): Parameters<NewEntryArg>) -> ToolResult {
        self.add_entry(EntryKind::Tag, a)
    }
    #[tool(description = "Rename or recolor a priority.")]
    async fn update_priority(&self, Parameters(a): Parameters<UpdateEntryArg>) -> ToolResult {
        self.update_entry(EntryKind::Priority, a)
    }
    #[tool(description = "Rename, recolor or re-icon a card type.")]
    async fn update_type(&self, Parameters(a): Parameters<UpdateEntryArg>) -> ToolResult {
        self.update_entry(EntryKind::Type, a)
    }
    #[tool(description = "Rename or recolor a tag.")]
    async fn update_tag(&self, Parameters(a): Parameters<UpdateEntryArg>) -> ToolResult {
        self.update_entry(EntryKind::Tag, a)
    }
    #[tool(description = "Delete a priority; cards using it lose it (undoable).")]
    async fn delete_priority(&self, Parameters(a): Parameters<EntryArg>) -> ToolResult {
        self.delete_entry(EntryKind::Priority, a)
    }
    #[tool(description = "Delete a card type; cards using it lose it (undoable).")]
    async fn delete_type(&self, Parameters(a): Parameters<EntryArg>) -> ToolResult {
        self.delete_entry(EntryKind::Type, a)
    }
    #[tool(description = "Delete a tag; cards using it lose it (undoable).")]
    async fn delete_tag(&self, Parameters(a): Parameters<EntryArg>) -> ToolResult {
        self.delete_entry(EntryKind::Tag, a)
    }

    #[tool(description = "Write a whole doc page as Markdown (creates it if new). An existing page must be read with read_doc first, and is not replaced when it changed since. For a small change use edit_doc. Link to another page with [[Page title]] to a card with [words](card:<card id>), and to a file or folder with [words](src/main.rs), which starts at the board's project folder, or [words](file:///C:/a%20b.txt), [words](branch:feature/x) to a git branch, [words](commit:1a2b3c4) to a commit. A page called \"Folder - Name\" is shown in that folder. Tables, numbered and nested lists, tasks (- [ ]) and ### headings are shown formatted.")]
    async fn write_doc(&self, Parameters(a): Parameters<WriteDocArg>) -> ToolResult {
        let (id, title, was) = self.doc_title(&a.board, &a.title)?;
        if let Some(now) = &was {
            match self.pages.lock().unwrap_or_else(|e| e.into_inner()).get(&page_key(&id, &title)) {
                None => return Err(format!("There's already a page called \"{title}\". Read it with read_doc before you replace it, or change a part of it with edit_doc")),
                Some(h) if *h != fingerprint(now) => return Err(kanban_core::store::StoreError::PageChanged(title).to_string()),
                _ => {}
            }
        }
        let e = self.store.write_page(&id, &title, a.markdown.clone(), was.as_deref()).map_err(|e| e.to_string())?;
        self.knows(&id, &title, &a.markdown);
        done(&e, serde_json::json!({}))
    }

    #[tool(description = "Change part of a doc page, such as one table row, and leave the rest: new_text takes the place of old_text, which must be on the page exactly once. To add a row, give the row before it as old_text and both rows as new_text. Prefer this to write_doc for small changes.")]
    async fn edit_doc(&self, Parameters(a): Parameters<EditDocArg>) -> ToolResult {
        self.change_page(&a.board, &a.title, |title, was| docs::replace_once(was.ok_or_else(|| format!("There's no page called \"{title}\""))?, &a.old_text, &a.new_text))
    }

    #[tool(description = "Find words in the doc pages, as [{title, line, text}].")]
    async fn search_docs(&self, Parameters(a): Parameters<FindDocArg>) -> ToolResult {
        let (_, ctx) = self.board(&a.board)?;
        let hits = docs::search(&ctx.docs_dir, &a.text).map_err(|e| e.to_string())?;
        json(&hits.iter().map(|h| serde_json::json!({"title": h.title, "line": h.line + 1, "text": h.text})).collect::<Vec<_>>())
    }

    #[tool(description = "Add Markdown to the end of a doc page (creates it if new).")]
    async fn append_to_doc(&self, Parameters(a): Parameters<WriteDocArg>) -> ToolResult {
        self.change_page(&a.board, &a.title, |_, was| Ok(match was {
            Some(old) if !old.is_empty() => format!("{old}\n\n{}", a.markdown),
            _ => a.markdown.clone(),
        }))
    }

    #[tool(description = "Rename a doc page, or move it: a page called \"Folder - Name\" is shown in that folder. Links to it follow. Returns the title it has now.")]
    async fn rename_doc(&self, Parameters(a): Parameters<RenameDocArg>) -> ToolResult {
        let (id, from, was) = self.doc_title(&a.board, &a.title)?;
        let Some(was) = was else { return Err(format!("There's no page called \"{from}\"")) };
        if a.new_title.trim().is_empty() {
            return Err("A doc page needs a title".into());
        }
        let known = self.pages.lock().unwrap_or_else(|e| e.into_inner()).get(&page_key(&id, &from)) == Some(&fingerprint(&was));
        let e = self.exec(&id, Op::RenameDoc { from, to: a.new_title.trim().into() })?;
        // A taken name got a number.
        let title = match &e.inverse {
            Some(Op::RenameDoc { from, .. }) => from.clone(),
            _ => a.new_title.trim().into(),
        };
        if known {
            self.knows(&id, &title, &was);
        }
        done(&e, serde_json::json!({"title": title}))
    }

    #[tool(description = "Delete a card for good (undoable from the app's activity). Prefer archive_card.")]
    async fn delete_card(&self, Parameters(a): Parameters<CardArg>) -> ToolResult {
        let (id, ctx) = self.board(&a.board)?;
        let card_id = resolve::card(&ctx.board, &a.card)?;
        done(&self.exec(&id, Op::RemoveCard { card_id })?, serde_json::json!({}))
    }

    #[tool(description = "Delete an empty column.")]
    async fn delete_column(&self, Parameters(a): Parameters<ColumnArg>) -> ToolResult {
        let (id, ctx) = self.board(&a.board)?;
        let column_id = resolve::column(&ctx.board, &a.column)?;
        let col = &ctx.board.columns[ctx.board.column_index(&column_id).ok_or("column vanished")?];
        if !col.cards.is_empty() {
            let n = col.cards.len();
            return Err(format!("Column {} still has {n} card{}; move or archive them first", col.name, if n == 1 { "" } else { "s" }));
        }
        done(&self.exec(&id, Op::RemoveColumn { column_id })?, serde_json::json!({}))
    }

    #[tool(description = "Delete a board (it goes to the Recycle Bin).")]
    async fn delete_board(&self, Parameters(a): Parameters<BoardArg>) -> ToolResult {
        let (id, _) = self.board(&a.board)?;
        let e = self.store.delete_board(&id).map_err(|e| e.to_string())?;
        json(&serde_json::json!({"done": e.text}))
    }

    #[tool(description = "Delete a doc page.")]
    async fn delete_doc(&self, Parameters(a): Parameters<DocArg>) -> ToolResult {
        let (id, ctx) = self.board(&a.board)?;
        let titles = docs::list_docs(&ctx.docs_dir).map_err(|e| e.to_string())?;
        let title = resolve::doc(&titles, &a.title)?;
        done(&self.exec(&id, Op::WriteDoc { title, text: None })?, serde_json::json!({}))
    }
}

/// Shared bodies of the priority/type/tag tools.
impl Server {
    fn name_free(list: &[kanban_core::model::Entry], name: &str, except: Option<&str>) -> Result<(), String> {
        match list.iter().find(|e| e.name.trim().eq_ignore_ascii_case(name.trim()) && Some(e.id.as_str()) != except) {
            Some(e) => Err(format!("\"{}\" already exists (id {})", e.name, e.id)),
            None => Ok(()),
        }
    }

    fn add_entry(&self, kind: EntryKind, a: NewEntryArg) -> ToolResult {
        let (id, ctx) = self.board(&a.board)?;
        let list = ctx.board.settings.list(kind);
        let name = a.name.trim();
        if name.is_empty() {
            return Err(format!("A {} needs a name", resolve::kind_name(kind)));
        }
        Self::name_free(list, name, None)?;
        let entry = kanban_core::model::Entry {
            id: new_id(),
            name: name.into(),
            color: a.color.unwrap_or_else(|| PALETTE[list.len() % PALETTE.len()].into()),
            icon: if kind == EntryKind::Type { a.icon } else { None },
        };
        let eid = entry.id.clone();
        done(&self.exec(&id, Op::AddEntry { kind, entry, index: list.len(), restore_on: Vec::new() })?, serde_json::json!({"id": eid}))
    }

    fn update_entry(&self, kind: EntryKind, a: UpdateEntryArg) -> ToolResult {
        let (id, ctx) = self.board(&a.board)?;
        let entry_id = resolve::entry(&ctx.board.settings, kind, &a.entry)?;
        if let Some(n) = &a.name {
            Self::name_free(ctx.board.settings.list(kind), n, Some(&entry_id))?;
        }
        let icon = if kind == EntryKind::Type { a.icon } else { None };
        if a.name.is_none() && a.color.is_none() && icon.is_none() {
            return Err("Nothing to change: give name, color or icon".into());
        }
        let op = Op::UpdateEntry { kind, entry_id, name: a.name.map(|n| n.trim().into()), color: a.color, icon };
        done(&self.exec(&id, op)?, serde_json::json!({}))
    }

    fn delete_entry(&self, kind: EntryKind, a: EntryArg) -> ToolResult {
        let (id, ctx) = self.board(&a.board)?;
        let entry_id = resolve::entry(&ctx.board.settings, kind, &a.entry)?;
        done(&self.exec(&id, Op::RemoveEntry { kind, entry_id })?, serde_json::json!({}))
    }

    /// (board id, the page's existing title or the new one, its current text).
    /// Notes what this client has seen a page say.
    fn knows(&self, board: &str, title: &str, text: &str) {
        self.pages.lock().unwrap_or_else(|e| e.into_inner()).insert(page_key(board, title), fingerprint(text));
    }

    /// Writes what `change` makes of the page's text; again when someone else wrote it in between.
    fn change_page(&self, board: &str, title: &str, change: impl Fn(&str, Option<&str>) -> Result<String, String>) -> ToolResult {
        let mut tries = 0;
        loop {
            let (id, title, was) = self.doc_title(board, title)?;
            let text = change(&title, was.as_deref())?;
            match self.store.write_page(&id, &title, text.clone(), was.as_deref()) {
                Ok(e) => {
                    // Someone else's edits that it hasn't read stay unread.
                    let current = was.is_none_or(|w| self.pages.lock().unwrap_or_else(|e| e.into_inner()).get(&page_key(&id, &title)) == Some(&fingerprint(&w)));
                    if current {
                        self.knows(&id, &title, &text);
                    }
                    return done(&e, serde_json::json!({}));
                }
                Err(kanban_core::store::StoreError::PageChanged(_)) if tries < 3 => tries += 1,
                Err(e) => return Err(e.to_string()),
            }
        }
    }

    fn doc_title(&self, board: &str, title: &str) -> Result<(String, String, Option<String>), String> {
        let (id, ctx) = self.board(board)?;
        if title.trim().is_empty() {
            return Err("A doc page needs a title".into());
        }
        let titles = docs::list_docs(&ctx.docs_dir).map_err(|e| e.to_string())?;
        match resolve::doc(&titles, title) {
            Ok(t) => {
                let text = docs::read_doc(&ctx.docs_dir, &t).map_err(|e| e.to_string())?;
                Ok((id, t, Some(text)))
            }
            Err(_) => Ok((id, title.trim().into(), None)),
        }
    }
}

#[cfg(test)]
mod read_tests {
    use super::super::test_client;
    use super::super::tests::{call, seeded};
    use kanban_core::model::{Author, Card};
    use kanban_core::ops::Op;
    use kanban_core::store::Store;
    use serde_json::json;

    fn add(dir: &std::path::Path, board: &str, title: &str, priority: Option<usize>) -> String {
        let s = Store::open(dir.to_path_buf(), Author::User).unwrap();
        let b = s.load_board(board).unwrap().board;
        let mut c = Card::new(title, jiff::Timestamp::now());
        c.priority = priority.map(|i| b.settings.priorities[i].id.clone());
        let id = c.id.clone();
        s.execute(board, Op::AddCard { column_id: b.columns[0].id.clone(), index: 0, card: c }).unwrap();
        id
    }

    #[tokio::test]
    async fn search_by_priority_name_and_text() {
        let (d, id) = seeded();
        add(d.path(), &id, "Fix login", Some(0));
        add(d.path(), &id, "Fix logout", Some(1));
        add(d.path(), &id, "Write docs", None);
        let p0 = Store::open(d.path().to_path_buf(), Author::User).unwrap().load_board(&id).unwrap().board.settings.priorities[0].name.clone();
        let c = test_client(d.path()).await;
        let hits = call(&c, "search_cards", json!({"board": "Work", "text": "fix", "priorities": [p0]})).await.unwrap();
        assert_eq!(hits.as_array().unwrap().len(), 1);
        assert_eq!(hits[0]["title"], "Fix login");
        let none = call(&c, "search_cards", json!({"board": "Work", "priorities": ["none"]})).await.unwrap();
        assert_eq!(none[0]["title"], "Write docs");
        assert_eq!(none.as_array().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn search_unknown_tag_name_is_error() {
        let (d, _) = seeded();
        let c = test_client(d.path()).await;
        let e = call(&c, "search_cards", json!({"board": "Work", "tags": ["nope"]})).await.unwrap_err();
        assert!(e.starts_with("No tag named"), "{e}");
        let e = call(&c, "search_cards", json!({"board": "Work", "due": "soon"})).await.unwrap_err();
        assert!(!e.is_empty());
    }

    #[tokio::test]
    async fn list_archive_after_archiving() {
        let (d, id) = seeded();
        let card = add(d.path(), &id, "Old thing", None);
        Store::open(d.path().to_path_buf(), Author::User).unwrap().execute(&id, Op::ArchiveCard { card_id: card.clone() }).unwrap();
        let c = test_client(d.path()).await;
        let a = call(&c, "list_archive", json!({"board": "Work"})).await.unwrap();
        assert_eq!(a[0]["id"], card.as_str());
        assert_eq!(a[0]["title"], "Old thing");
    }

    #[tokio::test]
    async fn read_doc_round_trip() {
        let (d, id) = seeded();
        Store::open(d.path().to_path_buf(), Author::User).unwrap()
            .execute(&id, Op::WriteDoc { title: "Notes".into(), text: Some("# Hi\n".into()) }).unwrap();
        let c = test_client(d.path()).await;
        assert_eq!(call(&c, "list_docs", json!({"board": "Work"})).await.unwrap(), json!(["Notes"]));
        let doc = call(&c, "read_doc", json!({"board": "Work", "title": "notes"})).await.unwrap();
        assert_eq!(doc["markdown"], "# Hi\n");
        assert!(call(&c, "read_doc", json!({"board": "Work", "title": "Nope"})).await.is_err());
    }
}

#[cfg(test)]
mod write_tests {
    use super::super::test_client;
    use super::super::tests::{call, seeded};
    use kanban_core::model::{Author, Board};
    use kanban_core::store::Store;
    use serde_json::json;

    fn board(dir: &std::path::Path, id: &str) -> Board {
        Store::open(dir.to_path_buf(), Author::User).unwrap().load_board(id).unwrap().board
    }

    #[tokio::test]
    async fn create_card_by_names_is_claudes() {
        let (d, id) = seeded();
        let b = board(d.path(), &id);
        let (first, last) = (b.columns[0].name.clone(), b.columns.last().unwrap().name.clone());
        let p0 = b.settings.priorities[0].name.clone();
        let c = test_client(d.path()).await;
        let r = call(&c, "create_card", json!({"board": "work", "column": first, "title": "New", "priority": p0, "due": "2026-12-20"})).await.unwrap();
        let card = r["id"].as_str().unwrap().to_string();
        assert!(r["done"].as_str().unwrap().contains("New"));
        call(&c, "move_card", json!({"board": "Work", "card": "new", "column": last})).await.unwrap();
        let b = board(d.path(), &id);
        let k = &b.columns.last().unwrap().cards.last().unwrap();
        assert_eq!(k.id, card);
        assert_eq!(k.last_moved_by, Author::Claude);
        assert_eq!(k.priority.as_deref(), Some(b.settings.priorities[0].id.as_str()));
        let log = kanban_core::activity::read(&Store::open(d.path().to_path_buf(), Author::User).unwrap().activity_path(&id)).unwrap();
        assert_eq!(log.last().unwrap().by, Author::Claude);
    }

    #[tokio::test]
    async fn update_card_null_clears_due() {
        let (d, id) = seeded();
        let col = board(d.path(), &id).columns[0].name.clone();
        let c = test_client(d.path()).await;
        call(&c, "create_card", json!({"board": "Work", "column": col, "title": "T", "due": "2026-12-20", "description": "keep"})).await.unwrap();
        call(&c, "update_card", json!({"board": "Work", "card": "T", "due": null, "title": "T2"})).await.unwrap();
        let k = board(d.path(), &id).columns[0].cards[0].clone();
        assert_eq!((k.title.as_str(), k.due, k.description.as_str()), ("T2", None, "keep"));
        assert!(call(&c, "update_card", json!({"board": "Work", "card": "T2", "due": "tomorrow"})).await.is_err());
        assert!(call(&c, "update_card", json!({"board": "Work", "card": "T2", "type": "nope"})).await.unwrap_err().starts_with("No type"));
    }

    #[tokio::test]
    async fn move_card_position_and_append() {
        let (d, id) = seeded();
        let cols: Vec<String> = board(d.path(), &id).columns.iter().map(|c| c.name.clone()).collect();
        let c = test_client(d.path()).await;
        for t in ["a", "b", "c"] {
            call(&c, "create_card", json!({"board": "Work", "column": cols[0], "title": t})).await.unwrap();
        }
        call(&c, "move_card", json!({"board": "Work", "card": "c", "column": cols[0], "position": 0})).await.unwrap();
        call(&c, "move_card", json!({"board": "Work", "card": "a", "column": cols[1]})).await.unwrap();
        call(&c, "move_card", json!({"board": "Work", "card": "b", "column": cols[1], "position": 99})).await.unwrap();
        let b = board(d.path(), &id);
        let titles = |i: usize| b.columns[i].cards.iter().map(|k| k.title.clone()).collect::<Vec<_>>();
        assert_eq!(titles(0), ["c"]);
        assert_eq!(titles(1), ["a", "b"]);
    }

    #[tokio::test]
    async fn set_wip_limit_zero_refused() {
        let (d, id) = seeded();
        let c = test_client(d.path()).await;
        let col = board(d.path(), &id).columns[1].name.clone();
        let e = call(&c, "set_wip_limit", json!({"board": "Work", "column": col, "limit": 0})).await.unwrap_err();
        assert!(e.contains("1 or more"), "{e}");
        call(&c, "set_wip_limit", json!({"board": "Work", "column": col, "limit": 3})).await.unwrap();
        assert_eq!(board(d.path(), &id).columns[1].wip_limit, Some(3));
        call(&c, "set_wip_limit", json!({"board": "Work", "column": col, "limit": null})).await.unwrap();
        assert_eq!(board(d.path(), &id).columns[1].wip_limit, None);
    }

    #[tokio::test]
    async fn boards_columns_comments_archive() {
        let (d, _) = seeded();
        let c = test_client(d.path()).await;
        let nb = call(&c, "create_board", json!({"name": "Home"})).await.unwrap()["id"].as_str().unwrap().to_string();
        call(&c, "rename_board", json!({"board": "home", "name": "House"})).await.unwrap();
        call(&c, "add_column", json!({"board": "House", "name": "Later", "position": 0})).await.unwrap();
        call(&c, "rename_column", json!({"board": "House", "column": "later", "name": "Someday"})).await.unwrap();
        call(&c, "move_column", json!({"board": "House", "column": "Someday", "position": 99})).await.unwrap();
        call(&c, "create_card", json!({"board": "House", "column": "Someday", "title": "Paint"})).await.unwrap();
        call(&c, "add_comment", json!({"board": "House", "card": "Paint", "text": "blue?"})).await.unwrap();
        call(&c, "archive_card", json!({"board": "House", "card": "Paint"})).await.unwrap();
        call(&c, "restore_card", json!({"board": "House", "card": "paint"})).await.unwrap();
        let b = board(d.path(), &nb);
        assert_eq!(b.name, "House");
        let last = b.columns.last().unwrap();
        assert_eq!(last.name, "Someday");
        assert_eq!(last.cards[0].comments[0].author, Author::Claude);
        assert!(call(&c, "create_board", json!({"name": "X", "preset": "weird"})).await.is_err());
    }

    #[tokio::test]
    async fn edits_are_undoable_by_user() {
        let (d, id) = seeded();
        let cols: Vec<String> = board(d.path(), &id).columns.iter().map(|c| c.name.clone()).collect();
        let c = test_client(d.path()).await;
        call(&c, "create_card", json!({"board": "Work", "column": cols[0], "title": "x"})).await.unwrap();
        call(&c, "move_card", json!({"board": "Work", "card": "x", "column": cols[1]})).await.unwrap();
        let user = Store::open(d.path().to_path_buf(), Author::User).unwrap();
        let last = kanban_core::activity::read(&user.activity_path(&id)).unwrap().pop().unwrap();
        user.undo(&id, &last.id).unwrap();
        assert_eq!(board(d.path(), &id).columns[0].cards[0].title, "x");
    }
}

#[cfg(test)]
mod t5_tests {
    use super::super::test_client;
    use super::super::tests::{call, seeded};
    use crate::prefs::{Level, Prefs};
    use kanban_core::model::{Author, Board};
    use kanban_core::store::Store;
    use serde_json::json;

    fn board(dir: &std::path::Path, id: &str) -> Board {
        Store::open(dir.to_path_buf(), Author::User).unwrap().load_board(id).unwrap().board
    }
    fn full(dir: &std::path::Path) {
        let mut p = Prefs::load(dir);
        p.mcp.level = Level::Full;
        p.save(dir).unwrap();
    }

    #[tokio::test]
    async fn router_has_37_tools() {
        let (d, _) = seeded();
        let all = super::super::Server::new(d.path().to_path_buf(), d.path().to_path_buf()).unwrap().all_tool_names();
        assert_eq!(all.len(), 37, "{all:?}");
        let classified = |n: &String| super::super::access::READ_TOOLS.contains(&n.as_str()) || super::super::access::DELETE_TOOLS.contains(&n.as_str());
        assert_eq!(all.iter().filter(|n| classified(n)).count(), 15);
    }

    #[tokio::test]
    async fn forbidden_call_refused_even_if_unlisted() {
        let (d, id) = seeded();
        let col = board(d.path(), &id).columns[0].name.clone();
        let c = test_client(d.path()).await;
        call(&c, "create_card", json!({"board": "Work", "column": col, "title": "keep"})).await.unwrap();
        let e = call(&c, "delete_card", json!({"board": "Work", "card": "keep"})).await.unwrap_err();
        assert!(e.contains("Preferences"), "{e}");
        assert_eq!(board(d.path(), &id).columns[0].cards.len(), 1);
        full(d.path());
        call(&c, "delete_card", json!({"board": "Work", "card": "keep"})).await.unwrap();
        assert!(board(d.path(), &id).columns[0].cards.is_empty());
    }

    #[tokio::test]
    async fn delete_column_nonempty_refused() {
        let (d, id) = seeded();
        full(d.path());
        let col = board(d.path(), &id).columns[0].name.clone();
        let c = test_client(d.path()).await;
        call(&c, "create_card", json!({"board": "Work", "column": col, "title": "x"})).await.unwrap();
        let e = call(&c, "delete_column", json!({"board": "Work", "column": col})).await.unwrap_err();
        assert!(e.contains("still has 1 card"), "{e}");
        call(&c, "archive_card", json!({"board": "Work", "card": "x"})).await.unwrap();
        call(&c, "delete_column", json!({"board": "Work", "column": col})).await.unwrap();
        assert!(board(d.path(), &id).columns.iter().all(|k| k.name != col));
    }

    #[tokio::test]
    async fn one_table_row_is_edited_and_found() {
        let (d, _) = seeded();
        let c = test_client(d.path()).await;
        call(&c, "write_doc", json!({"board": "Work", "title": "T", "markdown": "| a | b |\n|---|---|\n| 1 | x |\n| 2 | x |"})).await.unwrap();
        call(&c, "edit_doc", json!({"board": "Work", "title": "t", "old_text": "| 2 | x |", "new_text": "| 2 | done |"})).await.unwrap();
        let hits = call(&c, "search_docs", json!({"board": "Work", "text": "DONE"})).await.unwrap();
        assert_eq!((&hits[0]["title"], &hits[0]["line"]), (&json!("T"), &json!(4)));
        assert!(call(&c, "edit_doc", json!({"board": "Work", "title": "T", "old_text": "x", "new_text": "y"})).await.is_ok(), "only one is left");
        assert!(call(&c, "edit_doc", json!({"board": "Work", "title": "Gone", "old_text": "x", "new_text": "y"})).await.is_err());
    }

    #[tokio::test]
    async fn a_page_that_changed_is_not_replaced() {
        let (d, id) = seeded();
        let c = test_client(d.path()).await;
        let user = Store::open(d.path().to_path_buf(), Author::User).unwrap();
        let types = |t: &str| user.execute(&id, kanban_core::ops::Op::WriteDoc { title: "Plan".into(), text: Some(t.into()) }).unwrap();
        let write = |t: &str| json!({"board": "Work", "title": "plan", "markdown": t});
        types("one\ntwo\n");
        assert!(call(&c, "write_doc", write("mine")).await.unwrap_err().contains("read_doc"), "it never read it");
        call(&c, "read_doc", json!({"board": "Work", "title": "Plan"})).await.unwrap();
        types("one\ntwo, by the user\n");
        assert!(call(&c, "write_doc", write("mine")).await.unwrap_err().contains("changed since"));
        // A small edit keeps what the user wrote, and doesn't count as having read it.
        call(&c, "edit_doc", json!({"board": "Work", "title": "Plan", "old_text": "one", "new_text": "1"})).await.unwrap();
        assert!(call(&c, "write_doc", write("mine")).await.is_err());
        let now = call(&c, "read_doc", json!({"board": "Work", "title": "Plan"})).await.unwrap();
        assert_eq!(now["markdown"], "1\ntwo, by the user\n");
        call(&c, "write_doc", write("mine")).await.unwrap();
        call(&c, "write_doc", write("mine again")).await.unwrap();
        let log = user.activity(&id).unwrap();
        assert!(log.last().unwrap().ai.is_some(), "signed with the app's name");
    }

    #[tokio::test]
    async fn rename_doc_moves_into_a_folder_and_the_old_name_still_works() {
        let (d, _) = seeded();
        let c = test_client(d.path()).await;
        call(&c, "write_doc", json!({"board": "Work", "title": "Log", "markdown": "one"})).await.unwrap();
        call(&c, "write_doc", json!({"board": "Work", "title": "Home", "markdown": "[[Log]]"})).await.unwrap();
        let to = call(&c, "rename_doc", json!({"board": "Work", "title": "log", "new_title": "Engine - Log"})).await.unwrap();
        assert_eq!(to["title"], "Engine - Log");
        assert_eq!(call(&c, "read_doc", json!({"board": "Work", "title": "Home"})).await.unwrap()["markdown"], "[[Engine - Log]]");
        // It knows the page, so it may still replace it, and makes no second one.
        call(&c, "write_doc", json!({"board": "Work", "title": "Log", "markdown": "two"})).await.unwrap();
        assert_eq!(call(&c, "list_docs", json!({"board": "Work"})).await.unwrap(), json!(["Engine - Log", "Home"]));
        assert!(call(&c, "rename_doc", json!({"board": "Work", "title": "Gone", "new_title": "x"})).await.is_err());
    }

    #[tokio::test]
    async fn append_to_doc_creates_then_appends() {
        let (d, _) = seeded();
        let c = test_client(d.path()).await;
        call(&c, "append_to_doc", json!({"board": "Work", "title": "Log", "markdown": "one"})).await.unwrap();
        call(&c, "append_to_doc", json!({"board": "Work", "title": "log", "markdown": "two"})).await.unwrap();
        let doc = call(&c, "read_doc", json!({"board": "Work", "title": "Log"})).await.unwrap();
        assert_eq!(doc["markdown"], "one\n\ntwo");
        call(&c, "write_doc", json!({"board": "Work", "title": "Log", "markdown": "fresh"})).await.unwrap();
        assert_eq!(call(&c, "read_doc", json!({"board": "Work", "title": "Log"})).await.unwrap()["markdown"], "fresh");
        full(d.path());
        call(&c, "delete_doc", json!({"board": "Work", "title": "log"})).await.unwrap();
        assert_eq!(call(&c, "list_docs", json!({"board": "Work"})).await.unwrap(), json!([]));
    }

    #[tokio::test]
    async fn add_tag_then_use_by_name() {
        let (d, id) = seeded();
        let col = board(d.path(), &id).columns[0].name.clone();
        let c = test_client(d.path()).await;
        call(&c, "add_tag", json!({"board": "Work", "name": "Backend"})).await.unwrap();
        assert!(call(&c, "add_tag", json!({"board": "Work", "name": "backend"})).await.unwrap_err().contains("already"));
        call(&c, "update_tag", json!({"board": "Work", "entry": "backend", "name": "API", "color": "#112233"})).await.unwrap();
        call(&c, "create_card", json!({"board": "Work", "column": col, "title": "x", "tags": ["api"]})).await.unwrap();
        let b = board(d.path(), &id);
        let tag = b.settings.tags.iter().find(|t| t.name == "API").unwrap();
        assert_eq!(tag.color, "#112233");
        assert_eq!(b.columns[0].cards[0].tags, vec![tag.id.clone()]);
        full(d.path());
        call(&c, "delete_tag", json!({"board": "Work", "entry": "API"})).await.unwrap();
        assert!(board(d.path(), &id).columns[0].cards[0].tags.is_empty());
        call(&c, "add_type", json!({"board": "Work", "name": "Spike", "icon": "builtin:rocket"})).await.unwrap();
        call(&c, "add_priority", json!({"board": "Work", "name": "Someday"})).await.unwrap();
        call(&c, "delete_board", json!({"board": "Work"})).await.unwrap();
        assert_eq!(call(&c, "list_boards", json!({})).await.unwrap(), json!([]));
    }
}
