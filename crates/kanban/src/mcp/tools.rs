//! Every MCP tool. Each is one core op (or a read), made as Claude.
use super::{Server, out, resolve};
use kanban_core::model::EntryKind;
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

fn ids(settings: &kanban_core::model::Settings, kind: EntryKind, keys: &[String]) -> Result<Vec<Option<String>>, String> {
    keys.iter()
        .map(|k| if k.trim().eq_ignore_ascii_case("none") { Ok(None) } else { resolve::entry(settings, kind, k).map(Some) })
        .collect()
}

#[tool_router(router = tools_router, vis = "pub(super)")]
impl Server {
    #[tool(description = "List the boards Claude can see, as [{id, name}].")]
    async fn list_boards(&self) -> ToolResult {
        let hidden = self.hidden();
        let boards = self.store.list_boards().map_err(|e| e.to_string())?;
        let v: Vec<_> = boards
            .into_iter()
            .filter(|(id, _)| !hidden.contains(id))
            .map(|(id, name)| serde_json::json!({"id": id, "name": name}))
            .collect();
        json(&v)
    }

    #[tool(description = "A board's columns with their cards, plus its types, priorities and tags.")]
    async fn get_board(&self, Parameters(a): Parameters<BoardArg>) -> ToolResult {
        let (_, ctx) = self.board(&a.board)?;
        json(&out::board(&ctx.board))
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
            touched_by_claude: a.touched_by_claude,
        };
        let today = jiff::ZonedDateTime::now().date();
        let hits: Vec<_> = ctx
            .board
            .columns
            .iter()
            .flat_map(|col| col.cards.iter().filter(|c| matches(c, &f, today)).map(|c| out::card(&ctx.board, c, &col.name)))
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

    #[tool(description = "The board's doc page titles.")]
    async fn list_docs(&self, Parameters(a): Parameters<BoardArg>) -> ToolResult {
        let (_, ctx) = self.board(&a.board)?;
        json(&docs::list_docs(&ctx.docs_dir).map_err(|e| e.to_string())?)
    }

    #[tool(description = "A doc page as Markdown.")]
    async fn read_doc(&self, Parameters(a): Parameters<DocArg>) -> ToolResult {
        let (_, ctx) = self.board(&a.board)?;
        let titles = docs::list_docs(&ctx.docs_dir).map_err(|e| e.to_string())?;
        let title = resolve::doc(&titles, &a.title)?;
        let markdown = docs::read_doc(&ctx.docs_dir, &title).map_err(|e| e.to_string())?;
        json(&serde_json::json!({"title": title, "markdown": markdown}))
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
