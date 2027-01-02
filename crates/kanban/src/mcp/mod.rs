//! `kanban mcp`: a stdio MCP server over the same core ops the UI uses (spec §8).
pub mod access;
pub mod connect;
pub mod out;
pub mod resolve;
pub mod status;
mod tools;

use crate::prefs::Prefs;
use kanban_core::model::Author;
use kanban_core::ops::BoardCtx;
use kanban_core::store::Store;
use rmcp::handler::server::router::tool::ToolRouter;
use rmcp::handler::server::tool::ToolCallContext;
use rmcp::model::{CallToolRequestParams, CallToolResponse, Implementation, ListToolsResult, PaginatedRequestParams, ServerCapabilities, ServerConfig};
use rmcp::service::RequestContext;
use rmcp::{ErrorData, RoleServer, ServerHandler, ServiceExt};
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Clone)]
pub struct Server {
    store: Arc<Store>,
    dir: PathBuf,
    prefs_dir: PathBuf,
    /// The data folder choice in the prefs when this server started; a change needs a restart.
    started_with: Option<PathBuf>,
    router: Arc<ToolRouter<Server>>,
    /// The connected client's (name, version) and when the heartbeat was last written.
    seen: Arc<std::sync::Mutex<(String, String, Option<std::time::Instant>)>>,
    /// The pages as this client last read or wrote them, by board and title: what it may replace as a whole.
    pages: Arc<std::sync::Mutex<std::collections::HashMap<(String, String), u64>>>,
}

/// Set by the app's Test connection, so a test run doesn't count as a Claude app connecting.
pub const NO_HEARTBEAT: &str = "KANBAN_MCP_NO_HEARTBEAT";

/// What an AI is told once, when it connects.
const GUIDE: &str = "\
Puffling is the user's own board app: boards with cards, and doc pages beside them. The user watches the changes and can undo each one.
- Start with get_board. Move a card as its work goes on, tick its checklist, and put details in its description or a comment, not in the title.
- When a card's work is on a git branch, add \"branch:<name>\" to the card's links, and \"commit:<hash>\" for what it ended in, so the user can open them from the card.
- To change part of a page, use edit_doc (one table row, one line) or append_to_doc. write_doc replaces the whole page, and is refused when the page changed since you read it.
- Keep a page to one subject and short enough to read. Split a table that grows past about 50 rows, and put pages that belong together in a folder by naming them \"Folder - Name\"; rename_doc moves a page.
- In a page, link to pages with [[Title]], and write branches, commits and file paths as `code`: they become links.
- Archive finished cards instead of deleting them.";

/// How often a busy session rewrites the heartbeat.
const HEARTBEAT: std::time::Duration = std::time::Duration::from_secs(30);

impl Server {
    pub fn new(dir: PathBuf, prefs_dir: PathBuf) -> Result<Server, String> {
        let store = Store::open(dir.clone(), Author::Claude).map_err(|e| e.to_string())?;
        let started_with = Prefs::load(&prefs_dir).data_folder;
        Ok(Server { store: Arc::new(store), dir, prefs_dir, started_with, router: Arc::new(Self::tools_router()), seen: Default::default(), pages: Default::default() })
    }

    /// Prefs are re-read on every request, so Preferences applies without a restart.
    /// Unreadable prefs block Claude entirely rather than fall back to the default access.
    fn prefs(&self) -> Result<Prefs, String> {
        let prefs = Prefs::try_load(&self.prefs_dir).map_err(|e| {
            format!("Puffling couldn't read its settings ({e}), so AI access is blocked. Open the Puffling app to fix it.")
        })?;
        // Otherwise Claude would keep editing boards in the folder the app no longer shows.
        if prefs.data_folder != self.started_with {
            return Err("Puffling's data folder was changed. Restart your AI app so it uses the new folder.".into());
        }
        Ok(prefs)
    }

    fn hidden(&self) -> Result<Vec<String>, String> {
        Ok(self.prefs()?.mcp.hidden_boards)
    }

    /// A visible board by id or name, loaded.
    fn board(&self, key: &str) -> Result<(String, BoardCtx), String> {
        let id = resolve::board(&self.store, &self.hidden()?, key)?;
        let ctx = self.store.load_board(&id).map_err(|e| e.to_string())?;
        Ok((id, ctx))
    }

    /// Write the heartbeat now (`force`) or if the last write is over 30 s old. Failures don't matter.
    fn heartbeat(&self, force: bool) {
        if std::env::var_os(NO_HEARTBEAT).is_some() {
            return;
        }
        let Ok(mut seen) = self.seen.lock() else { return };
        if force || seen.2.is_none_or(|t| t.elapsed() >= HEARTBEAT) {
            let name = if seen.0.is_empty() { "unknown".to_string() } else { seen.0.clone() };
            let _ = status::record(&self.dir, &name, &seen.1, jiff::Timestamp::now());
            seen.2 = Some(std::time::Instant::now());
        }
    }

    fn exec(&self, board_id: &str, op: kanban_core::ops::Op) -> Result<kanban_core::activity::ActivityEntry, String> {
        self.store.execute(board_id, op).map_err(|e| e.to_string())
    }

    #[cfg(test)]
    pub fn all_tool_names(&self) -> Vec<String> {
        self.router.list_all().into_iter().map(|t| t.name.to_string()).collect()
    }
}

impl ServerHandler for Server {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new(connect::NAME, env!("CARGO_PKG_VERSION")))
            .with_instructions(GUIDE)
    }

    async fn on_initialized(&self, context: rmcp::service::NotificationContext<RoleServer>) {
        if let Some(info) = context.peer.peer_info()
            && let Ok(mut seen) = self.seen.lock()
        {
            seen.0 = info.client_info.name.clone();
            seen.1 = info.client_info.version.clone();
            self.store.sign_as(&seen.0);
        }
        self.heartbeat(true);
    }

    async fn list_tools(&self, _: Option<PaginatedRequestParams>, _: RequestContext<RoleServer>) -> Result<ListToolsResult, ErrorData> {
        let tools = match self.prefs() {
            Ok(p) => self.router.list_all().into_iter().filter(|t| access::allowed(p.mcp.level, &t.name)).collect(),
            Err(_) => Vec::new(),
        };
        Ok(ListToolsResult { tools, ..Default::default() })
    }

    async fn call_tool(&self, request: CallToolRequestParams, context: RequestContext<RoleServer>) -> Result<CallToolResponse, ErrorData> {
        self.heartbeat(false);
        // A client may call from a tool list cached before the level changed: refuse, don't trust the list.
        let level = match self.prefs() {
            Ok(p) => p.mcp.level,
            Err(msg) => return Ok(rmcp::model::CallToolResult::error(vec![rmcp::model::ContentBlock::text(msg)]).into()),
        };
        if !access::allowed(level, &request.name) {
            let msg = format!(
                "Puffling's access level for AI doesn't allow {}. Change it in the app's Preferences, under AI.",
                request.name
            );
            return Ok(rmcp::model::CallToolResult::error(vec![rmcp::model::ContentBlock::text(msg)]).into());
        }
        self.router.call(ToolCallContext::new(self, request, context)).await
    }
}

/// `kanban mcp`: serve on stdin/stdout until the client goes away.
pub fn run() -> ! {
    let result = tokio::runtime::Runtime::new().map_err(|e| e.to_string()).and_then(|rt| {
        rt.block_on(async {
            let server = Server::new(crate::paths::data_dir(), crate::paths::prefs_dir())?;
            let running = server.serve(rmcp::transport::stdio()).await.map_err(|e| e.to_string())?;
            running.waiting().await.map_err(|e| e.to_string())?;
            Ok::<(), String>(())
        })
    });
    match result {
        Ok(()) => std::process::exit(0),
        Err(e) => {
            eprintln!("kanban mcp: {e}");
            std::process::exit(1)
        }
    }
}

#[cfg(test)]
pub type Client = rmcp::service::RunningService<rmcp::RoleClient, ()>;

/// An in-process server and client over a pipe.
#[cfg(test)]
pub async fn test_client(dir: &std::path::Path) -> Client {
    let (a, b) = tokio::io::duplex(1 << 20);
    let server = Server::new(dir.to_path_buf(), dir.to_path_buf()).unwrap();
    tokio::spawn(async move {
        if let Ok(r) = server.serve(a).await {
            let _ = r.waiting().await;
        }
    });
    ().serve(b).await.unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prefs::{Level, Prefs};
    use kanban_core::model::Author;
    use kanban_core::presets::Preset;
    use kanban_core::store::Store;
    use rmcp::model::CallToolRequestParams;

    pub(crate) fn seeded() -> (tempfile::TempDir, String) {
        let d = tempfile::tempdir().unwrap();
        let id = Store::open(d.path().to_path_buf(), Author::User).unwrap().create_board("Work", Preset::Software).unwrap();
        (d, id)
    }

    pub(crate) async fn call(c: &Client, tool: &str, args: serde_json::Value) -> Result<serde_json::Value, String> {
        let r = c.call_tool(CallToolRequestParams::new(tool.to_string()).with_arguments(args.as_object().unwrap().clone())).await.map_err(|e| e.to_string())?;
        let text = r.content.first().and_then(|c| c.as_text()).map(|t| t.text.clone()).unwrap_or_default();
        if r.is_error == Some(true) { Err(text) } else { Ok(serde_json::from_str(&text).unwrap_or(serde_json::Value::String(text))) }
    }

    #[tokio::test]
    async fn lists_tools_by_level() {
        let (d, _) = seeded();
        let c = test_client(d.path()).await;
        let names: Vec<String> = c.list_all_tools().await.unwrap().into_iter().map(|t| t.name.to_string()).collect();
        assert!(names.contains(&"get_board".into()));
        assert!(names.iter().all(|n| access::allowed(Level::Edit, n)));
        let mut p = Prefs::load(d.path());
        p.mcp.level = Level::ReadOnly;
        p.save(d.path()).unwrap();
        let names: Vec<String> = c.list_all_tools().await.unwrap().into_iter().map(|t| t.name.to_string()).collect();
        assert!(names.contains(&"list_boards".into()));
        assert!(names.iter().all(|n| access::READ_TOOLS.contains(&n.as_str())));
    }

    #[tokio::test]
    async fn unreadable_prefs_block_claude() {
        let (d, _) = seeded();
        let c = test_client(d.path()).await;
        let mut p = Prefs::load(d.path());
        p.mcp.level = Level::ReadOnly;
        p.save(d.path()).unwrap();
        std::fs::write(d.path().join("prefs.json"), "{ damaged").unwrap();
        std::fs::remove_file(d.path().join("prefs.json.bak")).ok();
        assert!(c.list_all_tools().await.unwrap().is_empty());
        let e = call(&c, "list_boards", serde_json::json!({})).await.unwrap_err();
        assert!(e.contains("settings"), "{e}");
    }

    #[test]
    fn mcp_reads_access_from_prefs_dir() {
        let (d, _) = seeded();
        let p = tempfile::tempdir().unwrap();
        let mut prefs = Prefs::default();
        prefs.mcp.level = Level::ReadOnly;
        prefs.save(p.path()).unwrap();
        let server = Server::new(d.path().to_path_buf(), p.path().to_path_buf()).unwrap();
        assert_eq!(server.prefs().unwrap().mcp.level, Level::ReadOnly);
        assert!(!d.path().join("prefs.json").exists());
    }

    #[test]
    fn mcp_refuses_after_data_folder_changes() {
        let (d, _) = seeded();
        let other = tempfile::tempdir().unwrap();
        let server = Server::new(d.path().to_path_buf(), d.path().to_path_buf()).unwrap();
        assert!(server.prefs().is_ok());
        Prefs { data_folder: Some(other.path().to_path_buf()), ..Default::default() }.save(d.path()).unwrap();
        let e = server.prefs().unwrap_err();
        assert!(e.contains("Restart"), "{e}");
    }

    #[tokio::test]
    async fn tool_lists_cover_every_tool() {
        let (d, _) = seeded();
        let all = Server::new(d.path().to_path_buf(), d.path().to_path_buf()).unwrap().all_tool_names();
        assert!(all.iter().all(|n| access::allowed(Level::Full, n)));
        assert_eq!(all.len(), 37);
    }

    #[tokio::test]
    async fn get_board_returns_columns_and_names() {
        let (d, id) = seeded();
        let c = test_client(d.path()).await;
        let boards = call(&c, "list_boards", serde_json::json!({})).await.unwrap();
        assert_eq!(boards[0]["name"], "Work");
        let card = Store::open(d.path().to_path_buf(), Author::User).unwrap();
        let b = card.load_board(&id).unwrap().board;
        let mut k = kanban_core::model::Card::new("Fix login", jiff::Timestamp::now());
        k.card_type = Some(b.settings.types[0].id.clone());
        card.execute(&id, kanban_core::ops::Op::AddCard { column_id: b.columns[0].id.clone(), index: 0, card: k }).unwrap();
        let got = call(&c, "get_board", serde_json::json!({"board": "work"})).await.unwrap();
        assert_eq!(got["columns"].as_array().unwrap().len(), b.columns.len());
        assert_eq!(got["columns"][0]["cards"][0]["type"], b.settings.types[0].name.as_str());
        let full = call(&c, "get_card", serde_json::json!({"board": id, "card": "fix login"})).await.unwrap();
        assert_eq!(full["title"], "Fix login");
        assert!(call(&c, "get_board", serde_json::json!({"board": "Nope"})).await.unwrap_err().starts_with("No board"));
    }
}
