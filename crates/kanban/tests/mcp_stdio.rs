//! The real `kanban.exe mcp` over stdio, as Claude Desktop or Claude Code would run it.
use rmcp::ServiceExt;
use rmcp::model::CallToolRequestParams;
use rmcp::transport::TokioChildProcess;
use serde_json::{Value, json};

async fn call(c: &rmcp::service::RunningService<rmcp::RoleClient, ()>, tool: &str, args: Value) -> Value {
    let r = c.call_tool(CallToolRequestParams::new(tool.to_string()).with_arguments(args.as_object().unwrap().clone())).await.unwrap();
    let text = r.content[0].as_text().unwrap().text.clone();
    assert_ne!(r.is_error, Some(true), "{tool}: {text}");
    serde_json::from_str(&text).unwrap()
}

#[tokio::test]
async fn real_process_round_trip() {
    let d = tempfile::tempdir().unwrap();
    let mut cmd = tokio::process::Command::new(env!("CARGO_BIN_EXE_kanban"));
    cmd.arg("mcp").env("KANBAN_DATA_DIR", d.path());
    let c = ().serve(TokioChildProcess::new(cmd).unwrap()).await.unwrap();
    assert_eq!(c.list_all_tools().await.unwrap().len(), 27);
    let board = call(&c, "create_board", json!({"name": "Work"})).await["id"].as_str().unwrap().to_string();
    let got = call(&c, "get_board", json!({"board": "Work"})).await;
    let col = got["columns"][0]["name"].as_str().unwrap().to_string();
    call(&c, "create_card", json!({"board": "Work", "column": col, "title": "From Claude"})).await;
    c.cancel().await.unwrap();
    let status = std::fs::read_to_string(d.path().join("mcp-status.json")).unwrap();
    assert!(status.contains("\"name\""), "{status}");
    let board_json = std::fs::read_to_string(d.path().join("boards").join(&board).join("board.json")).unwrap();
    assert!(board_json.contains("From Claude"));
}
