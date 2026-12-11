//! Every MCP tool. Each is one core op (or a read), made as Claude.
use super::{Server, out, resolve};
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
}
