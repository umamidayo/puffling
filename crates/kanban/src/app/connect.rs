//! The Connect Claude window: connection status, setup for each Claude app, and Claude's access.
use super::{App, Message};
use crate::icons;
use crate::mcp::{connect as setup, status};
use crate::prefs::Level;
use crate::theme::{self, tok, SEMIBOLD, SOFT, resolve, ts};
use crate::widgets::controls::{Place, action, grid, switcher, tile};
use crate::widgets::scroll::scroll;
use iced::widget::{Space, button, column, container, row, scrollable, text};
use iced::{Alignment, Element, Fill, Task};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Tab {
    #[default]
    Desktop,
    Code,
    Other,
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
    Close,
}

fn msg(m: Msg) -> Message {
    Message::Connect(m)
}

/// The running exe, as Claude must launch it.
pub fn exe() -> PathBuf {
    std::env::current_exe().unwrap_or_else(|_| PathBuf::from("kanban.exe"))
}

pub fn claude_code_command(exe: &Path) -> String {
    format!("claude mcp add kanban --scope user -- \"{}\" mcp", exe.display())
}

/// `%APPDATA%` and `%LOCALAPPDATA%`, where Claude Desktop keeps its config.
pub fn claude_dirs() -> (PathBuf, PathBuf) {
    let var = |k| std::env::var_os(k).map(PathBuf::from).unwrap_or_default();
    (var("APPDATA"), var("LOCALAPPDATA"))
}

/// Spawn `kanban mcp` and list its tools, as a Claude app would.
async fn test_connection(exe: PathBuf, dir: PathBuf) -> Result<usize, String> {
    use rmcp::ServiceExt;
    let mut cmd = tokio::process::Command::new(exe);
    // The test isn't a Claude app: it mustn't make the pill say "Claude connected".
    cmd.arg("mcp").env("KANBAN_DATA_DIR", dir).env(crate::mcp::NO_HEARTBEAT, "1");
    let child = rmcp::transport::TokioChildProcess::new(cmd).map_err(|e| e.to_string())?;
    let client = ().serve(child).await.map_err(|e| e.to_string())?;
    let n = client.list_all_tools().await.map_err(|e| e.to_string())?.len();
    let _ = client.cancel().await;
    Ok(n)
}

impl App {
    pub(super) fn connect_msg(&mut self, m: Msg) -> Task<Message> {
        let super::Modal::Connect(s) = &mut self.modal else { return Task::none() };
        match m {
            Msg::Tab(t) => s.tab = t,
            Msg::SetUp => {
                let (roam, _) = &self.claude_dirs;
                let configs = setup::desktop_configs(&self.claude_dirs.0, &self.claude_dirs.1);
                s.setup = Some(if configs.is_empty() {
                    Err("Claude Desktop isn't installed for this user. Use the JSON below if it lives elsewhere.".into())
                } else {
                    let (mut done, mut failed) = (Vec::new(), Vec::new());
                    for c in &configs {
                        let which = if c.starts_with(roam) { "standard" } else { "Microsoft Store" };
                        match setup::install(c, &exe()) {
                            Ok(()) => done.push(which),
                            Err(e) => failed.push(format!("{which}: {e}")),
                        }
                    }
                    if failed.is_empty() {
                        Ok(format!("Set up {} Claude Desktop. Restart Claude Desktop to connect.", done.join(" and ")))
                    } else {
                        Err(failed.join("\n"))
                    }
                });
                if matches!(s.setup, Some(Err(_))) {
                    crate::widgets::fx::failed();
                }
            }
            Msg::Copy(t) => return iced::clipboard::write(t),
            Msg::Test => {
                s.testing = true;
                s.test = None;
                let dir = self.store.data_dir().to_path_buf();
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
            Msg::Close => self.close_modal(),
        }
        Task::none()
    }
}

fn copy_row<'a>(label: &'a str, value: String) -> Element<'a, Message> {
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
    let head = row![
        text("Connect Claude").size(ts(16.0)).font(SEMIBOLD).width(Fill),
        button(icons::ui("x", 16.0, SOFT)).style(theme::button_ghost).padding(6).on_press(msg(Msg::Close)),
    ]
    .align_y(Alignment::Center);

    let line = match status::connected_recently(&app.mcp_status, jiff::Timestamp::now()) {
        Some(c) => format!("Connected: {}, last request {}", c.name, super::card_editor::ago(c.last_seen)),
        None => "Not connected yet".into(),
    };
    let test_btn = action("plug-zap", if s.testing { "Testing…" } else { "Test connection" })
        .on_press_maybe((!s.testing).then(|| msg(Msg::Test)));
    let status_row = column![row![text(line).size(ts(13.0)).width(Fill), test_btn].align_y(Alignment::Center), outcome(&s.test)].spacing(4);

    let place = |t: Tab, icon, name: &str| Place { icon, name: name.into(), on: s.tab == t, press: msg(Msg::Tab(t)) };
    let tabs = switcher(vec![place(Tab::Desktop, "monitor", "Claude Desktop"), place(Tab::Code, "square-terminal", "Claude Code"), place(Tab::Other, "plug", "Other apps")]);
    let body: Element<'_, Message> = match s.tab {
        Tab::Desktop => column![
            row![
                action("wand-sparkles", "Set it up for me").main().on_press(msg(Msg::SetUp)),
                text("Adds Kanban to Claude Desktop's config. Your other servers are kept, and a .bak copy is saved first.").size(ts(12.0)).color(SOFT),
            ]
            .spacing(12)
            .align_y(Alignment::Center),
            outcome(&s.setup),
            copy_row("Or add this to claude_desktop_config.json yourself", setup::snippet(&exe)),
        ]
        .spacing(10)
        .into(),
        Tab::Code => column![
            copy_row("Run this in a terminal", claude_code_command(&exe)),
            copy_row("Then check it's listed", "claude mcp list".into()),
        ]
        .spacing(10)
        .into(),
        Tab::Other => column![
            copy_row("Command", exe.display().to_string()),
            copy_row("Argument", "mcp".into()),
            copy_row("Or as JSON", setup::snippet(&exe)),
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
        .map(|(id, name)| tile("kanban", name, "", !app.prefs.mcp.hidden_boards.contains(id), resolve("violet"), msg(Msg::ToggleBoard(id.clone()))))
        .collect();
    let boards = grid(tiles, if app.size.width < 560.0 * ts(1.0) { 1 } else { 2 }, 10.0);
    let access = column![
        text("Claude's access").size(ts(14.0)).font(SEMIBOLD),
        levels,
        text("Boards Claude can see").size(ts(12.0)).color(SOFT),
        boards,
    ]
    .spacing(8);

    let content = column![head, status_row, tabs, body, access].spacing(16).padding([18, 22]);
    container(scroll(scrollable(content).auto_scroll(true))).width(680).into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::tests::test_app;
    use crate::app::{App, Message};
    use crate::mcp::status::{McpStatus, record, load};
    use crate::prefs::{Level, Prefs};
    use jiff::{SignedDuration, Timestamp};

    fn open(app: &mut App) {
        let _ = app.update(Message::OpenConnect);
        assert!(matches!(app.modal, crate::app::Modal::Connect(_)));
    }
    fn send(app: &mut App, m: Msg) {
        let _ = app.update(Message::Connect(m));
    }
    fn result(app: &App) -> Result<String, String> {
        let crate::app::Modal::Connect(s) = &app.modal else { panic!("closed") };
        s.setup.clone().expect("a result")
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
        app.claude_dirs = (roam.path().to_path_buf(), local.path().to_path_buf());
        open(&mut app);
        send(&mut app, Msg::SetUp);
        let text = result(&app).unwrap();
        assert!(text.contains("standard") && text.contains("Microsoft Store") && text.contains("Restart"), "{text}");
        for f in [roam.path().join("Claude/claude_desktop_config.json"), store.join("claude_desktop_config.json")] {
            let v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(f).unwrap()).unwrap();
            assert_eq!(v["mcpServers"]["kanban"]["args"], serde_json::json!(["mcp"]));
        }
    }

    #[test]
    fn set_up_without_claude_says_so() {
        let (_d, mut app) = test_app();
        let (roam, local) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        app.claude_dirs = (roam.path().to_path_buf(), local.path().to_path_buf());
        open(&mut app);
        send(&mut app, Msg::SetUp);
        assert!(result(&app).unwrap_err().contains("isn't installed"));
    }

    #[test]
    fn pill_reflects_status() {
        let d = tempfile::tempdir().unwrap();
        let now = Timestamp::now();
        assert_eq!(crate::app::sidebar::claude_pill_label(&McpStatus::default(), now), "Connect Claude");
        record(d.path(), "claude-code", "2", now - SignedDuration::from_mins(1)).unwrap();
        assert_eq!(crate::app::sidebar::claude_pill_label(&load(d.path()), now), "Claude connected");
        assert_eq!(crate::app::sidebar::claude_pill_label(&load(d.path()), now + SignedDuration::from_mins(20)), "Connect Claude");
    }

    #[test]
    fn close_and_escape() {
        let (_d, mut app) = test_app();
        open(&mut app);
        send(&mut app, Msg::Close);
        assert!(matches!(app.modal, crate::app::Modal::None));
    }
}
