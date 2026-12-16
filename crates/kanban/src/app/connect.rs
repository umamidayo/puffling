//! Preferences → AI: connection status, setup for each app, and what the AI may do.
use super::{App, Message};
use crate::mcp::{connect::{self as setup, Client}, status};
use crate::prefs::Level;
use crate::theme::{self, tok, SEMIBOLD, SOFT, resolve, ts};
use crate::widgets::controls::{Place, action, grid, switcher, tile};
use iced::widget::{Space, button, column, container, row, text};
use iced::{Alignment, Element, Fill, Task};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    /// Set up with one click.
    App(Client),
    ClaudeCode,
    Other,
}

impl Default for Tab {
    fn default() -> Self {
        Tab::App(Client::default())
    }
}

#[derive(Debug, Clone, Default)]
pub struct State {
    pub tab: Tab,
    /// The last "Set it up for me" outcome.
    pub setup: Option<Result<String, String>>,
    /// The last "Test connection" outcome.
    pub test: Option<Result<String, String>>,
    pub testing: bool,
}

#[derive(Debug, Clone)]
pub enum Msg {
    Tab(Tab),
    SetUp,
    Copy(String),
    Test,
    Tested(Result<usize, String>),
    Level(Level),
    ToggleBoard(String),
}

fn msg(m: Msg) -> Message {
    Message::Connect(m)
}

/// The running exe, as an AI app must launch it.
pub fn exe() -> PathBuf {
    std::env::current_exe().unwrap_or_else(|_| PathBuf::from("kanban.exe"))
}

pub fn claude_code_command(exe: &Path) -> String {
    format!("claude mcp add {} --scope user -- \"{}\" mcp", setup::NAME, exe.display())
}

/// Spawn `kanban mcp` and list its tools, as an AI app would.
async fn test_connection(exe: PathBuf, dir: PathBuf) -> Result<usize, String> {
    use rmcp::ServiceExt;
    let mut cmd = tokio::process::Command::new(exe);
    // The test isn't an AI app: it mustn't count as connected.
    cmd.arg("mcp").env("KANBAN_DATA_DIR", dir).env(crate::mcp::NO_HEARTBEAT, "1");
    let child = rmcp::transport::TokioChildProcess::new(cmd).map_err(|e| e.to_string())?;
    let client = ().serve(child).await.map_err(|e| e.to_string())?;
    let n = client.list_all_tools().await.map_err(|e| e.to_string())?.len();
    let _ = client.cancel().await;
    Ok(n)
}

/// Adds Puffling to every install of `client`. What to say about it.
pub(super) fn set_up(client: Client, dirs: &setup::Dirs) -> Result<String, String> {
    let (name, configs) = (client.name(), client.configs(dirs));
    let r = if configs.is_empty() {
        Err(format!("{name} isn't installed for this user. Use the text below if it lives elsewhere."))
    } else {
        let failed: Vec<String> = configs.iter().filter_map(|c| setup::install(c, client, &exe()).err().map(|e| format!("{}: {e}", c.display()))).collect();
        if failed.is_empty() { Ok(format!("{name} is set up. Restart {name} to connect.")) } else { Err(failed.join("\n")) }
    };
    if r.is_err() {
        crate::widgets::fx::failed();
    }
    r
}

impl App {
    pub(super) fn connect_msg(&mut self, m: Msg) -> Task<Message> {
        let super::Modal::Preferences(super::preferences::State { ai: s, .. }) = &mut self.modal else { return Task::none() };
        match m {
            Msg::Tab(t) => {
                s.tab = t;
                s.setup = None;
            }
            Msg::SetUp => {
                let Tab::App(client) = s.tab else { return Task::none() };
                s.setup = Some(set_up(client, &self.ai_dirs));
            }
            Msg::Copy(t) => return iced::clipboard::write(t),
            Msg::Test => {
                s.testing = true;
                s.test = None;
                let dir = self.local_folder();
                return Task::perform(test_connection(exe(), dir), |r| msg(Msg::Tested(r)));
            }
            Msg::Tested(r) => {
                s.testing = false;
                s.test = Some(r.map(|n| format!("Works: {n} tools available")));
            }
            Msg::Level(l) => {
                self.prefs.mcp.level = l;
                self.save_prefs();
            }
            Msg::ToggleBoard(id) => {
                let hidden = &mut self.prefs.mcp.hidden_boards;
                match hidden.iter().position(|h| *h == id) {
                    Some(i) => {
                        hidden.remove(i);
                    }
                    None => hidden.push(id),
                }
                self.save_prefs();
            }
        }
        Task::none()
    }
}

fn copy_row<'a>(label: impl text::IntoFragment<'a>, value: String) -> Element<'a, Message> {
    column![
        text(label).size(ts(12.0)).color(SOFT),
        row![
            container(text(value.clone()).size(ts(12.0)).font(theme::MONO)).padding([6, 10]).width(Fill).style(theme::code_box),
            button(text("Copy").size(ts(12.0))).padding([5, 12]).style(theme::button_ghost).on_press(msg(Msg::Copy(value))),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    ]
    .spacing(4)
    .into()
}

fn outcome<'a>(r: &'a Option<Result<String, String>>) -> Element<'a, Message> {
    match r {
        None => Space::new().height(0).into(),
        Some(Ok(t)) => text(t).size(ts(12.0)).color(resolve("green")).into(),
        Some(Err(t)) => text(t).size(ts(12.0)).color(resolve("red")).into(),
    }
}

pub fn view<'a>(app: &'a App, s: &'a State) -> Element<'a, Message> {
    let exe = exe();
    let line = match status::connected_recently(&app.mcp_status, jiff::Timestamp::now()) {
        Some(c) => format!("Connected: {}, last request {}", c.name, super::card_editor::ago(c.last_seen)),
        None => "Not connected yet. Any AI app that supports MCP works.".into(),
    };
    let test_btn = action("plug-zap", if s.testing { "Testing…" } else { "Test connection" })
        .on_press_maybe((!s.testing).then(|| msg(Msg::Test)));
    let status_row = column![row![text(line).size(ts(13.0)).width(Fill), test_btn].align_y(Alignment::Center), outcome(&s.test)].spacing(4);

    let place = |t: Tab, icon, name: &str| Place { icon, name: name.into(), on: s.tab == t, press: msg(Msg::Tab(t)) };
    let tabs = switcher(vec![place(Tab::App(Client::Claude), "message-circle", "Claude"), place(Tab::ClaudeCode, "square-terminal", "Claude Code"), place(Tab::App(Client::Cursor), "mouse-pointer-2", "Cursor"), place(Tab::App(Client::VsCode), "code-xml", "VS Code"), place(Tab::Other, "plug", "Other apps")]);
    let body: Element<'_, Message> = match s.tab {
        Tab::App(client) => column![
            row![
                action("wand-sparkles", "Set it up for me").main().on_press(msg(Msg::SetUp)),
                text(format!("Adds Puffling to {}. Your other servers are kept, and a .bak copy is saved first.", if client == Client::VsCode { "GitHub Copilot in VS Code (a recent version)" } else { client.name() })).size(ts(12.0)).color(SOFT),
            ]
            .spacing(12)
            .align_y(Alignment::Center),
            outcome(&s.setup),
            copy_row(format!("Or add this to {} yourself", client.file()), client.snippet(&exe)),
        ]
        .spacing(10)
        .into(),
        Tab::ClaudeCode => column![
            copy_row("Run this in a terminal", claude_code_command(&exe)),
            copy_row("Then check it's listed", "claude mcp list".into()),
        ]
        .spacing(10)
        .into(),
        Tab::Other => column![
            copy_row("Command", exe.display().to_string()),
            copy_row("Argument", "mcp".into()),
            copy_row("Or as JSON", Client::Claude.snippet(&exe)),
        ]
        .spacing(10)
        .into(),
    };

    let level = app.prefs.mcp.level;
    let mut levels = row![].spacing(8);
    for (l, label) in [(Level::ReadOnly, "Read only"), (Level::Edit, "Edit, but never delete"), (Level::Full, "Full access")] {
        levels = levels.push(button(text(label).size(ts(13.0))).padding([8, 14]).style(theme::choice(tok().accent, level == l)).on_press(msg(Msg::Level(l))));
    }
    let tiles = app
        .boards
        .iter()
        .filter(|_| !app.in_cloud())
        .map(|(id, name)| tile("kanban", name, "", !app.prefs.mcp.hidden_boards.contains(id), resolve("violet"), msg(Msg::ToggleBoard(id.clone()))))
        .collect();
    let seen = if app.in_cloud() { "It only sees the boards on this computer for now" } else { "Boards it can see" };
    let boards = grid(tiles, if app.size.width < 560.0 * ts(1.0) { 1 } else { 2 }, 10.0);
    let access = column![
        text("What the AI may do").size(ts(14.0)).font(SEMIBOLD),
        levels,
        text(seen).size(ts(12.0)).color(SOFT),
        boards,
    ]
    .spacing(8);

    column![status_row, tabs, body, access].spacing(16).into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::tests::test_app;
    use crate::app::{App, Message, preferences};
    use crate::prefs::{Level, Prefs};

    fn open(app: &mut App) {
        let _ = app.update(Message::OpenPrefs);
        let _ = app.update(Message::Prefs(preferences::Msg::Tab(preferences::Tab::Ai)));
    }
    fn send(app: &mut App, m: Msg) {
        let _ = app.update(Message::Connect(m));
    }
    fn result(app: &App) -> Result<String, String> {
        let crate::app::Modal::Preferences(s) = &app.modal else { panic!("closed") };
        s.ai.setup.clone().expect("a result")
    }

    #[test]
    fn level_change_saves_prefs() {
        let (d, mut app) = test_app();
        open(&mut app);
        send(&mut app, Msg::Level(Level::Full));
        assert_eq!(Prefs::load(d.path()).mcp.level, Level::Full);
        assert_eq!(app.prefs.mcp.level, Level::Full);
    }

    #[test]
    fn toggle_board_hides_and_unhides() {
        let (d, mut app) = test_app();
        let id = app.current.clone().unwrap();
        open(&mut app);
        send(&mut app, Msg::ToggleBoard(id.clone()));
        assert_eq!(Prefs::load(d.path()).mcp.hidden_boards, vec![id.clone()]);
        send(&mut app, Msg::ToggleBoard(id));
        assert!(Prefs::load(d.path()).mcp.hidden_boards.is_empty());
    }

    #[test]
    fn set_up_writes_each_found_config() {
        let (_d, mut app) = test_app();
        let (roam, local) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        std::fs::create_dir(roam.path().join("Claude")).unwrap();
        let store = local.path().join("Packages/Claude_x1/LocalCache/Roaming/Claude");
        std::fs::create_dir_all(&store).unwrap();
        app.ai_dirs = crate::mcp::connect::Dirs { roaming: roam.path().into(), local: local.path().into(), home: roam.path().into() };
        open(&mut app);
        send(&mut app, Msg::SetUp);
        let text = result(&app).unwrap();
        assert!(text.contains("Restart Claude Desktop"), "{text}");
        for f in [roam.path().join("Claude/claude_desktop_config.json"), store.join("claude_desktop_config.json")] {
            let v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(f).unwrap()).unwrap();
            assert_eq!(v["mcpServers"]["puffling"]["args"], serde_json::json!(["mcp"]));
        }
    }

    #[test]
    fn set_up_without_the_app_says_so() {
        let (_d, mut app) = test_app();
        let (roam, local) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        app.ai_dirs = crate::mcp::connect::Dirs { roaming: roam.path().into(), local: local.path().into(), home: roam.path().into() };
        open(&mut app);
        send(&mut app, Msg::SetUp);
        assert!(result(&app).unwrap_err().contains("Claude Desktop isn't installed"));
        send(&mut app, Msg::Tab(Tab::App(Client::Cursor)));
        send(&mut app, Msg::SetUp);
        assert!(result(&app).unwrap_err().contains("Cursor isn't installed"));
    }
}
