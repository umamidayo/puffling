//! A board's project folder on this computer, and the Branches tab that shows its git branches.
use super::{App, BoardTab, Message, blocking, docs};
use crate::code::{self, Carry, Lang};
use crate::git::{self, Branch, Look, Repo, What};
use crate::icons;
use crate::theme::{self, MEDIUM, MONO, SEMIBOLD, SOFT, resolve, tok, ts};
use crate::widgets::controls::{action, nothing, round};
use crate::widgets::scroll::scroll;
use crate::widgets::live::live;
use iced::widget::{column, container, rich_text, row, scrollable, span, text};
use kanban_core::model::{Card, Column};
use iced::{Alignment, Element, Fill, Padding, Task};
use std::path::PathBuf;

/// A branch or commit that's looked at.
struct Open {
    folder: PathBuf,
    what: What,
    look: Option<Result<Look, String>>,
    /// The file whose changes show; `true`: those not committed yet.
    file: Option<(bool, String)>,
    patch: Option<Result<String, String>>,
}

/// What a word in a page turned out to name.
#[derive(Debug, Clone)]
pub enum Found {
    Commit(String),
    Files(Vec<PathBuf>),
}

#[derive(Default)]
pub struct State {
    /// What's looked at, after what led there.
    open: Vec<Open>,
    /// What was read last, and of which folder.
    seen: Option<(PathBuf, Result<Repo, String>)>,
    reading: bool,
    /// What is or was read last has what isn\'t committed yet.
    loose: bool,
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
    /// Shows a branch or commit, from wherever its link is.
    Look(What),
    Looked(PathBuf, What, Result<Look, String>),
    /// Back to where this was opened from.
    Back,
    /// Shows or hides the changes of a file.
    File(bool, String),
    Patch(What, (bool, String), Result<String, String>),
    /// Words written as code in a page: a branch, a commit or a file?
    Find(String),
    Found(String, Found),
}

fn msg(m: Msg) -> Message {
    Message::Branches(m)
}

/// Shows what a `branch:` or `commit:` link leads to.
pub fn look(link: &str) -> Msg {
    Msg::Look(match crate::linked::branch(link) {
        Some(b) => What::Branch(b.into()),
        None => What::Commit(crate::linked::commit(link).unwrap_or_default().into()),
    })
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
            Msg::Refresh => {
                let again = self.git.open.last().map(|o| o.what.clone());
                return Task::batch([self.read_branches(), again.map_or_else(Task::none, |w| self.look_at(w))]);
            }
            Msg::Read(folder, r) => {
                self.git.reading = false;
                if self.project().as_ref() == Some(&folder) {
                    self.git.seen = Some((folder, r));
                    // The tab was opened while they were read for the cards, without what isn't committed.
                    if self.tab == BoardTab::Branches && !self.git.loose {
                        return self.read_branches();
                    }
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
            Msg::Look(what) => {
                let Some(folder) = self.project() else {
                    self.error("Choose the project folder in Board settings first");
                    return Task::none();
                };
                let closed = self.update(Message::CloseModal);
                // Typing that couldn't be saved keeps the card open.
                if !matches!(self.modal, super::Modal::None) {
                    return closed;
                }
                let tab = if self.tab == BoardTab::Branches { Task::none() } else {
                    self.git.open.clear();
                    self.update(Message::Tab(BoardTab::Branches))
                };
                // Those of another board's project.
                self.git.open.retain(|o| o.folder == folder);
                if self.git.open.last().is_none_or(|o| o.what != what) {
                    self.git.open.push(Open { folder, what: what.clone(), look: None, file: None, patch: None });
                }
                return Task::batch([closed, tab, self.look_at(what)]);
            }
            Msg::Looked(folder, what, r) => {
                if self.project().as_ref() == Some(&folder) && let Some(o) = self.git.open.last_mut().filter(|o| o.what == what) {
                    o.look = Some(r);
                }
            }
            Msg::Back => {
                self.git.open.pop();
            }
            Msg::File(loose, path) => {
                let Some(folder) = self.project() else { return Task::none() };
                let Some(o) = self.git.open.last_mut() else { return Task::none() };
                let file = (loose, path);
                o.patch = None;
                o.file = (o.file.as_ref() != Some(&file)).then(|| file.clone());
                if o.file.is_some() {
                    // What isn't committed is in the branch's own folder.
                    let at = match &o.look {
                        Some(Ok(l)) if loose => l.folder.clone(),
                        _ => folder,
                    };
                    let (what, f, to) = (o.what.clone(), file.clone(), o.what.clone());
                    return Task::perform(blocking(move || git::patch(&at, &what, f.0, &f.1)), move |r| msg(Msg::Patch(to.clone(), file.clone(), r.unwrap_or_else(|| Err("Couldn't read the changes".into())))));
                }
            }
            Msg::Patch(what, file, r) => {
                if let Some(o) = self.git.open.last_mut().filter(|o| o.what == what && o.file.as_ref() == Some(&file)) {
                    o.patch = Some(r);
                }
            }
            Msg::Find(words) => {
                let Some(folder) = self.project() else {
                    self.error("Choose the project folder in Board settings first");
                    return Task::none();
                };
                if let Some(b) = self.branch_named(&words) {
                    return self.branches_msg(Msg::Look(What::Branch(b)));
                }
                let of = words.clone();
                let work = move || {
                    if let Some(c) = Some(&words).filter(|w| git::is_hash(w)).and_then(|w| git::commit(&folder, w)) {
                        return Found::Commit(c);
                    }
                    let Ok(path) = crate::linked::path_of(&words, Some(&folder)) else { return Found::Files(Vec::new()) };
                    if path.exists() {
                        return Found::Files(vec![path]);
                    }
                    // Often only the end of the path is written.
                    Found::Files(path.strip_prefix(&folder).map(|p| git::find(&folder, &p.to_string_lossy())).unwrap_or_default())
                };
                return Task::perform(blocking(work), move |f| msg(Msg::Found(of.clone(), f.unwrap_or(Found::Files(Vec::new())))));
            }
            Msg::Found(_, Found::Commit(c)) => return self.branches_msg(Msg::Look(What::Commit(c))),
            Msg::Found(words, Found::Files(f)) => match &f[..] {
                [] => self.error(format!("There's no file, branch or commit “{words}” in the project folder")),
                [one] => return self.branches_msg(Msg::Open(one.clone())),
                all => self.error(format!("There are {} files called “{words}”", all.len())),
            },
        }
        Task::none()
    }

    fn look_at(&self, what: What) -> Task<Message> {
        let Some(folder) = self.project() else { return Task::none() };
        let (at, of) = (folder.clone(), what.clone());
        Task::perform(blocking(move || git::look(&at, &of)), move |r| msg(Msg::Looked(folder.clone(), what.clone(), r.unwrap_or_else(|| Err("Couldn't read that".into())))))
    }

    /// The branches read last, if they're this board's.
    pub(super) fn branches(&self) -> Option<&Repo> {
        let (folder, r) = self.git.seen.as_ref()?;
        r.as_ref().ok().filter(|_| self.project().as_ref() == Some(folder))
    }

    /// The branch that these words name, also as `origin/…`.
    pub(super) fn branch_named(&self, words: &str) -> Option<String> {
        let all = &self.branches()?.branches;
        [Some(words), words.strip_prefix("origin/")].into_iter().flatten().find_map(|w| all.iter().find(|b| b.name == w)).map(|b| b.name.clone())
    }

    /// How far a linked branch is, and the color of that.
    pub(super) fn branch_stands(&self, name: &str) -> Option<(String, iced::Color)> {
        let repo = self.branches()?;
        let Some(b) = repo.branches.iter().find(|b| b.name == name) else { return Some(("gone".into(), tok().muted)) };
        stands(b, &repo.main).map(|(w, c)| (w, resolve(c)))
    }

    /// Escape: back from what's looked at.
    pub(super) fn leave_branch(&mut self) -> bool {
        self.tab == BoardTab::Branches && self.git.open.pop().is_some()
    }

    /// Reads the branches once for each project, also for the cards that link to them.
    pub(super) fn meet_project(&mut self) -> Task<Message> {
        let now = self.project();
        if now.is_none() || self.git.seen.as_ref().map(|s| &s.0) == now.as_ref() {
            return Task::none();
        }
        self.read_branches()
    }

    fn project_changed(&mut self) {
        self.save_prefs();
        self.git.open.clear();
        let project = self.project();
        if project.is_none() && self.tab == BoardTab::Branches {
            self.tab = BoardTab::Board;
        }
        if let Some(open) = &mut self.docs.open {
            open.project = project;
        }
    }

    /// Reads the branches anew.
    pub(super) fn read_branches(&mut self) -> Task<Message> {
        let Some(folder) = self.project().filter(|_| !self.git.reading) else { return Task::none() };
        self.git.reading = true;
        let (at, loose) = (folder.clone(), self.tab == BoardTab::Branches);
        self.git.loose = loose;
        Task::perform(blocking(move || git::read(&at, loose)), move |r| msg(Msg::Read(folder.clone(), r.unwrap_or_else(|| Err("Couldn't read the branches".into())))))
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
        (0, 0) => ("same as main branch".into(), "slate"),
        (0, _) => ("merged".into(), "slate"),
        (n, 0) => (format!("{n} ahead"), "green"),
        (n, m) => (format!("{n} ahead · {m} behind"), "yellow"),
    })
}

/// The cards that link to this branch or commit, by where they are.
fn cards<'a>(app: &'a App, what: &What) -> Vec<(&'a Column, &'a Card)> {
    let is = |l: &String| match what {
        What::Branch(b) => crate::linked::branch(l) == Some(b),
        What::Commit(h) => crate::linked::commit(l).is_some_and(|c| c.len() >= 4 && (h.starts_with(c) || c.starts_with(h.as_str()))),
    };
    app.ctx.iter().flat_map(|c| &c.board.columns).flat_map(|col| col.cards.iter().map(move |c| (col, c))).filter(|(_, c)| c.links.iter().any(is)).collect()
}

/// A card's name with the color of its column, to open it.
fn card<'a>(col: &'a Column, c: &'a Card) -> Element<'a, Message> {
    let color = resolve(&col.color);
    let words = row![text(c.title.as_str()).size(ts(12.0)), text(col.name.as_str()).size(ts(11.0)).color(theme::mix(color, iced::Color::WHITE, 0.25))].spacing(8).align_y(Alignment::Center);
    live(container(words).padding(Padding::from([3, 10]).left(22)), move |p, l| {
        p.fill(p.bounds, ts(10.0), theme::alpha(tok().text, 0.05 + 0.07 * l.hover));
        p.circle(iced::Point::new(p.bounds.x + 12.0, p.bounds.center_y()), 7.0, color);
    })
    .on_press(Message::OpenCard(c.id.clone()))
    .into()
}

fn card_row<'a>(app: &'a App, what: &What) -> Option<Element<'a, Message>> {
    let all = cards(app, what);
    (!all.is_empty()).then(|| row(all.into_iter().map(|(col, c)| card(col, c))).spacing(6).wrap().vertical_spacing(4).into())
}

fn title<'a>(words: String) -> Element<'a, Message> {
    container(text(words).size(ts(13.0)).font(SEMIBOLD)).padding(Padding::ZERO.top(8)).into()
}

fn many(n: usize, one: &str) -> String {
    format!("{n} {one}{}", if n == 1 { "" } else { "s" })
}

/// Lines of a file's changes that are drawn. shortcut: the rest isn't shown, until long ones are drawn in parts.
const LINES: usize = 800;

fn patch<'a>(r: &Option<Result<String, String>>, path: &str) -> Element<'a, Message> {
    let say = |s: &str| container(text(s.to_string()).size(ts(12.0)).color(SOFT)).padding([8, 12]).into();
    let s = match r {
        None => return say("Reading…"),
        Some(Err(e)) => return say(e),
        Some(Ok(s)) if s.is_empty() => return say("No lines to compare: it's new, or only its mode changed"),
        Some(Ok(s)) => s,
    };
    let t = tok();
    let lang = std::path::Path::new(path).extension().and_then(|e| Lang::from_tag(&e.to_string_lossy())).unwrap_or(Lang::Plain);
    // What the lines before leave open, in the old file and in the new one.
    let (mut old, mut new) = (Carry::None, Carry::None);
    // Neighbouring lines of one kind are drawn together, on one wash of color.
    let mut runs: Vec<(char, Vec<text::Span<'a, ()>>)> = Vec::new();
    for l in s.lines().take(LINES) {
        // A line as long as a book (packed files) is cut.
        let l: String = l.chars().take(400).collect();
        let sign = l.chars().next().filter(|c| "+-@\\".contains(*c)).unwrap_or(' ');
        let mut spans = match sign {
            '@' | '\\' => {
                (old, new) = if sign == '@' { Default::default() } else { (old, new) };
                vec![span(l).color(if sign == '@' { t.accent } else { t.muted })]
            }
            _ => {
                let code = l.get(1..).unwrap_or_default();
                let (mut spans, next) = code::colored(lang, if sign == '-' { old } else { new }, code);
                match sign {
                    '-' => old = next,
                    '+' => new = next,
                    _ => (old, new) = (code::tokenize(lang, old, code).1, next),
                }
                spans.insert(0, span(sign.to_string()).color(match sign { '+' => resolve("green"), '-' => resolve("red"), _ => t.muted }));
                spans
            }
        };
        match runs.last_mut().filter(|r| r.0 == sign) {
            Some((_, all)) => {
                all.push(span("\n"));
                all.append(&mut spans);
            }
            None => runs.push((sign, spans)),
        }
    }
    let more = s.lines().nth(LINES).map(|_| container(text(format!("… and {} more", many(s.lines().count() - LINES, "line"))).size(ts(12.0)).color(t.muted)).padding([0, 14]));
    let runs = runs.into_iter().map(|(sign, spans)| {
        let wash = match sign { '+' => Some(resolve("green")), '-' => Some(resolve("red")), _ => None };
        container(rich_text(spans).font(MONO).size(ts(12.0)).color(t.text).wrapping(text::Wrapping::WordOrGlyph))
            .width(Fill)
            .padding([0, 14])
            .style(move |_| container::Style { background: wash.map(|c| theme::alpha(c, 0.13).into()), ..Default::default() })
            .into()
    });
    container(column(runs).push(more)).width(Fill).padding([10, 0]).style(theme::code_box).into()
}

fn file<'a>(o: &'a Open, f: &'a git::File, loose: bool, folder: &std::path::Path) -> Element<'a, Message> {
    let on = o.file.as_ref().is_some_and(|(l, p)| *l == loose && *p == f.path);
    let count = f.lines.map(|(a, c)| row![text(format!("+{a}")).size(ts(12.0)).color(resolve("green")), text(format!("−{c}")).size(ts(12.0)).color(resolve("red"))].spacing(6));
    let words = row![icons::ui(if on { "chevron-down" } else { "chevron-right" }, 14.0, SOFT), text(&f.path).font(MONO).size(ts(12.0)).width(Fill).wrapping(text::Wrapping::WordOrGlyph)].push(count).spacing(8).align_y(Alignment::Center);
    let press = live(container(words).padding([6, 10]).width(Fill), |p, l| p.fill(p.bounds, 10.0, theme::alpha(tok().text, 0.03 + 0.05 * l.hover))).on_press(msg(Msg::File(loose, f.path.clone())));
    let open = round("external-link", "Open the file", Some(msg(Msg::Open(folder.join(f.path.replace('/', "\\"))))));
    column![row![container(press).width(Fill), open].spacing(4).align_y(Alignment::Center)].push(on.then(|| patch(&o.patch, &f.path))).spacing(4).into()
}

fn commit<'a>(c: &'a git::Commit) -> Element<'a, Message> {
    let when = jiff::Timestamp::from_second(c.when).map(super::card_editor::ago).unwrap_or_default();
    let words = row![
        text(&c.hash).font(MONO).size(ts(12.0)).color(tok().muted),
        text(&c.subject).size(ts(13.0)).width(Fill),
        text(format!("{} · {when}", c.who)).size(ts(12.0)).color(tok().muted).wrapping(text::Wrapping::None),
    ]
    .spacing(10)
    .align_y(Alignment::Center);
    live(container(words).padding([6, 10]).width(Fill), |p, l| p.fill(p.bounds, 10.0, theme::alpha(tok().text, 0.03 + 0.05 * l.hover)))
        .on_press(msg(Msg::Look(What::Commit(c.hash.clone()))))
        .into()
}

/// A branch or commit: its cards, commits and changed files.
fn opened<'a>(app: &'a App, o: &'a Open) -> Element<'a, Message> {
    let (icon, name, link) = match &o.what {
        What::Branch(b) => ("git-branch", b.as_str(), b.clone()),
        What::Commit(h) => ("git-commit-horizontal", h.get(..10).unwrap_or(h), h.clone()),
    };
    let stand = match &o.what {
        What::Branch(b) => app.branch_stands(b).map(|(w, c)| pill(w, c)),
        What::Commit(_) => None,
    };
    let head = row![
        round("arrow-left", "Back", Some(msg(Msg::Back))),
        icons::ui(icon, 18.0, tok().accent),
        container(row![text(name).size(ts(17.0)).font(SEMIBOLD).wrapping(text::Wrapping::WordOrGlyph)].push(stand).spacing(10).align_y(Alignment::Center).wrap()).width(Fill),
        round("copy", "Copy the name", Some(msg(Msg::Copy(link)))),
        round("refresh-cw", "Look again", Some(msg(Msg::Refresh))),
    ]
    .spacing(6)
    .align_y(Alignment::Center);
    let mut all = column![head].spacing(6);
    match &o.look {
        None => all = all.push(text("Reading…").size(ts(13.0)).color(SOFT)),
        Some(Err(e)) => all = all.push(text(e).size(ts(13.0)).color(SOFT)),
        Some(Ok(l)) => {
            if let (What::Commit(_), Some(c)) = (&o.what, l.commits.first()) {
                let when = jiff::Timestamp::from_second(c.when).map(super::card_editor::ago).unwrap_or_default();
                all = all.push(text(&l.says).size(ts(14.0))).push(text(format!("{} · {when}", c.who)).size(ts(12.0)).color(tok().muted));
            }
            if let Some(c) = card_row(app, &o.what) {
                all = all.push(title("Cards".into())).push(c);
            }
            if !l.loose.is_empty() {
                all = all.push(title(format!("Not committed yet: {}", many(l.loose.len(), "file")))).extend(l.loose.iter().take(300).map(|f| file(o, f, true, &l.folder)));
            }
            if matches!(o.what, What::Branch(_)) {
                all = all.push(title("Commits".into())).extend(l.commits.iter().map(commit));
            }
            if !l.files.is_empty() {
                let (a, c) = l.files.iter().filter_map(|f| f.lines).fold((0u64, 0u64), |s, f| (s.0 + u64::from(f.0), s.1 + u64::from(f.1)));
                all = all.push(title(format!("{} changed, +{a} −{c}", many(l.files.len(), "file")))).extend(l.files.iter().take(300).map(|f| file(o, f, false, &l.folder)));
            }
            if l.files.len().max(l.loose.len()) > 300 {
                all = all.push(text("Only the first 300 files are shown").size(ts(12.0)).color(tok().muted));
            }
        }
    }
    scroll(scrollable(all.padding(Padding::ZERO.right(18).bottom(18))).auto_scroll(true).height(Fill))
}

fn line<'a>(app: &'a App, b: &'a Branch, main: &str) -> Element<'a, Message> {
    let when = jiff::Timestamp::from_second(b.when).map(super::card_editor::ago).unwrap_or_default();
    let mut top = row![text(&b.name).size(ts(14.0)).font(MEDIUM).wrapping(text::Wrapping::WordOrGlyph)].spacing(8).align_y(Alignment::Center);
    if b.current {
        top = top.push(pill("open now".into(), tok().accent));
    }
    if let Some((words, color)) = stands(b, main) {
        top = top.push(pill(words, resolve(color)));
    }
    if let Some(n) = b.loose.filter(|n| *n > 0) {
        top = top.push(pill(format!("{} not committed", many(n, "file")), resolve("orange")));
    }
    let under = row![text(&b.commit).font(MONO).size(ts(12.0)).color(tok().muted), text(&b.subject).size(ts(12.0)).color(SOFT).width(Fill), text(when).size(ts(12.0)).color(tok().muted).wrapping(text::Wrapping::None)].spacing(10);
    let mut tools = row![].spacing(2).align_y(Alignment::Center);
    if let Some(f) = &b.folder {
        tools = tools.push(round("folder-open", "Open its folder", Some(msg(Msg::Open(f.clone())))));
    }
    tools = tools.push(round("copy", "Copy the name", Some(msg(Msg::Copy(b.name.clone())))));
    let icon = icons::ui(if b.current { "circle-dot" } else { "git-branch" }, 16.0, if b.current { tok().accent } else { SOFT });
    let what = What::Branch(b.name.clone());
    let body = row![icon, column![top.wrap(), under].spacing(4).width(Fill), tools].spacing(12).align_y(Alignment::Center);
    let body = column![body].push(card_row(app, &what).map(|c| container(c).padding(Padding::ZERO.left(28)))).spacing(6);
    live(container(body).padding([10, 14]).width(Fill), |p, l| p.fill(p.bounds, 14.0, theme::mix(tok().card, tok().text, 0.05 * l.hover))).on_press(msg(Msg::Look(what))).into()
}

pub fn view(app: &App) -> Element<'_, Message> {
    let (Some(folder), Some(board)) = (app.project(), &app.current) else { return nothing("No project folder", None) };
    if let Some(o) = app.git.open.last().filter(|o| o.folder == folder) {
        return opened(app, o);
    }
    let change = || action("folder-open", "Change folder").on_press(msg(Msg::Choose(board.clone())));
    let (main, list): (&str, Element<'_, Message>) = match app.git.seen.as_ref().filter(|s| s.0 == folder) {
        None => ("", nothing("Reading the branches…", None)),
        Some((_, Err(e))) => ("", nothing(e, Some(change().into()))),
        Some((_, Ok(r))) if r.branches.is_empty() => ("", nothing("No branches yet", None)),
        Some((_, Ok(r))) => (&r.main, column(r.branches.iter().map(|b| line(app, b, &r.main))).spacing(6).into()),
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
        assert!(app.git.reading, "for the cards");
        let _ = app.update(Message::Tab(BoardTab::Branches));
        let _ = app.view();
        let b = |name: &str, apart| Branch { name: name.into(), current: false, commit: "abc".into(), subject: "s".into(), when: 1, folder: None, apart, loose: Some(2) };
        let repo = Repo { main: "main".into(), branches: vec![b("main", Some((0, 0))), b("x", Some((2, 3)))], ..Default::default() };
        let _ = app.update(msg(Msg::Read(d.path().into(), Ok(repo.clone()))));
        assert!(app.git.reading && app.git.loose, "again, with what isn't committed");
        let _ = app.update(msg(Msg::Read(d.path().into(), Ok(repo))));
        assert!(!app.git.reading);
        let size = app.size;
        let mut ui = iced_test::Simulator::with_size(iced::Settings::default(), size, app.view());
        ui.find("2 ahead · 3 behind").unwrap();
        drop(ui);
        assert_eq!(stands(&b("x", Some((0, 5))), "main").unwrap().0, "merged");

        // A card on a branch tells how far it is, leads to it, and is listed there.
        let card_id = crate::app::tests::add_card(&mut app, 0, "Shadows");
        let links = Some(vec!["branch:x".to_string(), "branch:old".into()]);
        app.run_op(kanban_core::ops::Op::UpdateCard { card_id: card_id.clone(), patch: kanban_core::ops::CardPatch { links, ..Default::default() } }).unwrap();
        let _ = app.update(Message::Tab(BoardTab::Board));
        drop(app.view());
        assert_eq!((app.branch_stands("x").unwrap().0.as_str(), app.branch_stands("old").unwrap().0.as_str()), ("2 ahead · 3 behind", "gone"));
        let _ = app.update(Message::OpenCard(card_id));
        let x = What::Branch("x".into());
        let _ = app.update(Message::Detail(crate::app::details::Pick::Open("branch:x".into())));
        assert!(app.tab == BoardTab::Branches && matches!(app.modal, crate::app::Modal::None) && app.git.open.last().unwrap().what == x);
        let f = git::File { path: "a/b.rs".into(), lines: Some((1, 2)) };
        let c = git::Commit { hash: "1a2b3c4".into(), when: 1, who: "A".into(), subject: "Two".into() };
        let look = Look { commits: vec![c], files: vec![f], folder: d.path().into(), ..Look::default() };
        let _ = app.update(msg(Msg::Looked(d.path().into(), x.clone(), Ok(look))));
        assert!(app.update(msg(Msg::File(false, "a/b.rs".into()))).units() > 0);
        let _ = app.update(msg(Msg::Patch(x, (false, "a/b.rs".into()), Ok("@@ -1 +1 @@\n-a\n+b".into()))));
        let mut ui = iced_test::Simulator::with_size(iced::Settings::default(), size, app.view());
        ui.find("Shadows").unwrap();
        ui.find("Two").unwrap();
        ui.find("1 file changed, +1 −2").unwrap();
        drop(ui);
        // A commit leads back to its branch, and that to the list.
        let _ = app.update(msg(Msg::Look(What::Commit("1a2b3c4".into()))));
        let _ = app.update(msg(Msg::Back));
        assert_eq!(app.git.open.len(), 1);
        let _ = app.update(Message::Key(crate::app::keys::Action::Escape));
        assert!(app.git.open.is_empty());
        let _ = app.update(msg(Msg::Find("origin/x".into())));
        assert_eq!(app.git.open.len(), 1);
        let _ = app.update(msg(Msg::Found("q.rs".into(), Found::Files(Vec::new()))));
        assert!(app.toasts.items.last().unwrap().text.contains("q.rs"));
        // Another board has its own folder, or none.
        new_board(&mut app);
        assert!(app.project().is_none() && app.tab == BoardTab::Board);
        app.select_board(id.clone());
        let _ = app.update(Message::Tab(BoardTab::Branches));
        let _ = app.update(msg(Msg::Forget(id)));
        assert!(app.tab == BoardTab::Board && crate::prefs::Prefs::load(d.path()).projects.is_empty());
    }
}
