//! A board's project folder on this computer, and the Branches tab that shows its git branches.
use super::{App, BoardTab, Message, blocking, docs};
use crate::git::{self, Branch, Repo};
use crate::icons;
use crate::theme::{self, MEDIUM, MONO, SEMIBOLD, SOFT, resolve, tok, ts};
use crate::widgets::controls::{action, nothing, round};
use crate::widgets::scroll::scroll;
use iced::widget::{column, container, row, scrollable, text};
use iced::{Alignment, Element, Fill, Padding, Task};
use std::path::PathBuf;

#[derive(Default)]
pub struct State {
    /// What was read last, and of which folder.
    seen: Option<(PathBuf, Result<Repo, String>)>,
    reading: bool,
}

#[derive(Debug, Clone)]
pub enum Msg {
    /// Asks for the project folder of this board.
    Choose(String),
    Chosen(String, Option<PathBuf>),
    Forget(String),
    Refresh,
    Read(PathBuf, Result<Repo, String>),
    /// Opens a folder in Explorer.
    Open(PathBuf),
    Copy(String),
}

fn msg(m: Msg) -> Message {
    Message::Branches(m)
}

impl App {
    /// The open board's project folder.
    pub(super) fn project(&self) -> Option<PathBuf> {
        self.prefs.projects.get(self.current.as_ref()?).cloned()
    }

    pub(super) fn branches_msg(&mut self, m: Msg) -> Task<Message> {
        match m {
            Msg::Choose(board) => {
                let from = self.prefs.projects.get(&board).cloned();
                return docs::pick_path(true, from, move |p| msg(Msg::Chosen(board.clone(), p)));
            }
            Msg::Chosen(_, None) => {}
            Msg::Chosen(board, Some(folder)) => {
                self.prefs.projects.insert(board, folder);
                self.project_changed();
                return self.read_branches();
            }
            Msg::Forget(board) => {
                self.prefs.projects.remove(&board);
                self.project_changed();
            }
            Msg::Refresh => return self.read_branches(),
            Msg::Read(folder, r) => {
                self.git.reading = false;
                if self.project().as_ref() == Some(&folder) {
                    self.git.seen = Some((folder, r));
                } else {
                    // The board was changed meanwhile.
                    return self.read_branches();
                }
            }
            Msg::Open(folder) => {
                if let Err(e) = crate::linked::open(&folder) {
                    self.error(e);
                }
            }
            Msg::Copy(name) => return iced::clipboard::write(name),
        }
        Task::none()
    }

    fn project_changed(&mut self) {
        self.save_prefs();
        let project = self.project();
        if project.is_none() && self.tab == BoardTab::Branches {
            self.tab = BoardTab::Board;
        }
        if let Some(open) = &mut self.docs.open {
            open.project = project;
        }
    }

    /// Reads the branches anew, if they're on screen.
    pub(super) fn read_branches(&mut self) -> Task<Message> {
        let Some(folder) = self.project().filter(|_| self.tab == BoardTab::Branches && !self.git.reading) else { return Task::none() };
        self.git.reading = true;
        let at = folder.clone();
        Task::perform(blocking(move || git::read(&at)), move |r| msg(Msg::Read(folder.clone(), r.unwrap_or_else(|| Err("Couldn't read the branches".into())))))
    }
}

fn pill<'a>(words: String, color: iced::Color) -> Element<'a, Message> {
    container(text(words).size(ts(11.0)).color(color).wrapping(text::Wrapping::None)).padding([2, 9]).style(theme::fill(theme::alpha(color, 0.13), 10.0)).into()
}

/// How a branch stands to the main one.
fn stands(b: &Branch, main: &str) -> Option<(String, &'static str)> {
    if b.name == main {
        return Some(("main branch".into(), "violet"));
    }
    Some(match b.apart? {
        (0, _) => ("merged".into(), "slate"),
        (n, 0) => (format!("{n} ahead"), "green"),
        (n, m) => (format!("{n} ahead · {m} behind"), "yellow"),
    })
}

fn line<'a>(b: &'a Branch, main: &str) -> Element<'a, Message> {
    let when = jiff::Timestamp::from_second(b.when).map(super::card_editor::ago).unwrap_or_default();
    let mut top = row![text(&b.name).size(ts(14.0)).font(MEDIUM).wrapping(text::Wrapping::WordOrGlyph)].spacing(8).align_y(Alignment::Center);
    if b.current {
        top = top.push(pill("open now".into(), tok().accent));
    }
    if let Some((words, color)) = stands(b, main) {
        top = top.push(pill(words, resolve(color)));
    }
    let under = row![text(&b.commit).font(MONO).size(ts(12.0)).color(tok().muted), text(&b.subject).size(ts(12.0)).color(SOFT).width(Fill), text(when).size(ts(12.0)).color(tok().muted).wrapping(text::Wrapping::None)].spacing(10);
    let mut tools = row![].spacing(2).align_y(Alignment::Center);
    if let Some(f) = &b.folder {
        tools = tools.push(round("folder-open", "Open its folder", Some(msg(Msg::Open(f.clone())))));
    }
    tools = tools.push(round("copy", "Copy the name", Some(msg(Msg::Copy(b.name.clone())))));
    let icon = icons::ui(if b.current { "circle-dot" } else { "git-branch" }, 16.0, if b.current { tok().accent } else { SOFT });
    let body = row![icon, column![top.wrap(), under].spacing(4).width(Fill), tools].spacing(12).align_y(Alignment::Center);
    container(body).padding([10, 14]).style(|_| theme::card_style(None, false, 0.0, 0.0)).into()
}

pub fn view(app: &App) -> Element<'_, Message> {
    let (Some(folder), Some(board)) = (app.project(), &app.current) else { return nothing("No project folder", None) };
    let change = || action("folder-open", "Change folder").on_press(msg(Msg::Choose(board.clone())));
    let (main, list): (&str, Element<'_, Message>) = match app.git.seen.as_ref().filter(|s| s.0 == folder) {
        None => ("", nothing("Reading the branches…", None)),
        Some((_, Err(e))) => ("", nothing(e, Some(change().into()))),
        Some((_, Ok(r))) if r.branches.is_empty() => ("", nothing("No branches yet", None)),
        Some((_, Ok(r))) => (&r.main, column(r.branches.iter().map(|b| line(b, &r.main))).spacing(6).into()),
    };
    let head = row![
        text(folder.display().to_string()).font(MONO).size(ts(12.0)).color(SOFT).width(Fill).wrapping(text::Wrapping::WordOrGlyph),
        round("folder-open", "Open the project folder", Some(msg(Msg::Open(folder.clone())))),
        round("refresh-cw", "Look again", Some(msg(Msg::Refresh))),
    ]
    .spacing(4)
    .align_y(Alignment::Center);
    let count = (!main.is_empty()).then(|| text(format!("Branches, compared with {main}")).size(ts(13.0)).font(SEMIBOLD));
    scroll(scrollable(column![head, count, list].spacing(10).padding(Padding::ZERO.right(18).bottom(18))).auto_scroll(true).height(Fill))
}

/// The line about the project folder in the board's settings.
pub fn setting<'a>(app: &App, board: &str) -> Element<'a, Message> {
    let now = app.prefs.projects.get(board);
    let words = now.map_or_else(|| "For links to its files, and its git branches".into(), |p| p.display().to_string());
    let mut r = row![
        column![text("Project folder on this computer").size(ts(13.0)), text(words).size(ts(12.0)).color(tok().muted).wrapping(text::Wrapping::WordOrGlyph)].spacing(2).width(Fill),
        action("folder-open", if now.is_some() { "Change" } else { "Choose" }).on_press(msg(Msg::Choose(board.into()))),
    ]
    .spacing(6)
    .align_y(Alignment::Center);
    if now.is_some() {
        r = r.push(round("x", "Forget this folder", Some(msg(Msg::Forget(board.into())))));
    }
    r.into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::tests::{new_board, test_app};

    #[test]
    fn branches_show_only_with_a_project_folder() {
        let (d, mut app) = test_app();
        let id = app.current.clone().unwrap();
        assert!(app.project().is_none());
        let _ = app.update(msg(Msg::Chosen(id.clone(), Some(d.path().into()))));
        assert_eq!(crate::prefs::Prefs::load(d.path()).projects[&id], d.path());
        assert!(app.update(Message::Tab(BoardTab::Branches)).units() > 0 && app.git.reading);
        let _ = app.view();
        let b = |name: &str, apart| Branch { name: name.into(), current: false, commit: "abc".into(), subject: "s".into(), when: 1, folder: None, apart };
        let repo = Repo { main: "main".into(), branches: vec![b("main", Some((0, 0))), b("x", Some((2, 3)))] };
        let _ = app.update(msg(Msg::Read(d.path().into(), Ok(repo))));
        assert!(!app.git.reading);
        let size = app.size;
        let mut ui = iced_test::Simulator::with_size(iced::Settings::default(), size, app.view());
        ui.find("2 ahead · 3 behind").unwrap();
        drop(ui);
        assert_eq!(stands(&b("x", Some((0, 5))), "main").unwrap().0, "merged");
        // Another board has its own folder, or none.
        new_board(&mut app);
        assert!(app.project().is_none() && app.tab == BoardTab::Board);
        app.select_board(id.clone());
        let _ = app.update(Message::Tab(BoardTab::Branches));
        let _ = app.update(msg(Msg::Forget(id)));
        assert!(app.tab == BoardTab::Board && crate::prefs::Prefs::load(d.path()).projects.is_empty());
    }
}
