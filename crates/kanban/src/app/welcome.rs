//! The welcome on a first start: hello, the look, an AI app, and the first board. Every step can be skipped.
use super::{App, Message, connect, preferences, start};
use crate::mcp::connect::Client;
use crate::prefs::{Level, ThemeName};
use crate::theme::{MEDIUM, PALETTE, SEMIBOLD, SOFT, THEMES, Tokens, alpha, mix, resolve, tok, ts};
use crate::widgets::color_picker::{capital, swatch};
use crate::widgets::controls::{action, round_in, tile_with};
use crate::widgets::live::live;
use crate::widgets::puffling::puffling;
use iced::keyboard::key::Named;
use iced::widget::{Space, column, container, row, scrollable, space, text};
use iced::{Alignment, Element, Fill, Point, Rectangle, Size, Task, Vector};
use kanban_core::presets::Template;
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Step {
    Hello,
    Look,
    Ai,
    Board,
}

impl Step {
    const ALL: [Step; 4] = [Step::Hello, Step::Look, Step::Ai, Step::Board];

    fn by(self, n: isize) -> Option<Step> {
        Step::ALL.get((self as usize).checked_add_signed(n)?).copied()
    }
}

#[derive(Debug)]
pub struct State {
    step: Step,
    /// The last move was to a later step.
    onward: bool,
    /// The Puffling is out.
    out: bool,
    /// The AI apps set up here, and how that went.
    ai: Vec<(Client, Result<String, String>)>,
}

#[derive(Debug, Clone)]
pub enum Msg {
    Open,
    Go(Step),
    /// The Puffling comes out.
    Peek,
    SetUp(Client),
    Finish,
}

fn msg(m: Msg) -> Message {
    Message::Welcome(m)
}

impl App {
    pub(super) fn welcome_msg(&mut self, m: Msg) -> Task<Message> {
        match m {
            Msg::Open => {
                self.close_modal();
                self.welcome = Some(State { step: Step::Hello, onward: true, out: false, ai: Vec::new() });
                return peek(450);
            }
            Msg::Finish => self.end_welcome(),
            Msg::Go(step) => {
                let Some(w) = &mut self.welcome else { return Task::none() };
                (w.onward, w.step, w.out) = (step as usize > w.step as usize, step, false);
                self.start.lit = None;
                return peek(170);
            }
            Msg::Peek => {
                if let Some(w) = &mut self.welcome {
                    w.out = true;
                }
            }
            Msg::SetUp(client) => {
                let r = connect::set_up(client, &self.ai_dirs);
                if let Some(w) = &mut self.welcome {
                    w.ai.retain(|(c, _)| *c != client);
                    w.ai.push((client, r));
                }
            }
        }
        Task::none()
    }

    /// Not shown again by itself.
    pub(super) fn end_welcome(&mut self) {
        if self.welcome.take().is_some() {
            self.start = Default::default();
            self.prefs.welcomed = true;
            self.save_prefs();
        }
    }

    pub(super) fn welcome_key(&mut self, step: Step, key: Named) -> Task<Message> {
        match key {
            Named::Enter if step == Step::Board => self.start_msg(start::Msg::Make(self.start.lit.unwrap_or_default())),
            Named::ArrowLeft | Named::ArrowRight if step == Step::Board => self.start_msg(start::Msg::Step(key == Named::ArrowRight)),
            Named::Enter | Named::ArrowRight => step.by(1).map_or_else(Task::none, |s| self.welcome_msg(Msg::Go(s))),
            Named::ArrowLeft => step.by(-1).map_or_else(Task::none, |s| self.welcome_msg(Msg::Go(s))),
            Named::Escape => self.welcome_msg(Msg::Finish),
            _ => Task::none(),
        }
    }
}

impl State {
    pub fn step(&self) -> Step {
        self.step
    }
}

fn peek(ms: u64) -> Task<Message> {
    Task::perform(async move { tokio::time::sleep(Duration::from_millis(ms)).await }, |_| msg(Msg::Peek))
}

pub fn view<'a>(app: &'a App, w: &'a State) -> Element<'a, Message> {
    let room = (app.size.width - 48.0).clamp(200.0, ts(600.0));
    let (title, line) = match w.step {
        Step::Hello => ("Hello! This is Puffling", "Write each thing you want to do on a card. Move the card along as you go."),
        Step::Look => ("Pick a look", "You can change it any time in Preferences."),
        Step::Ai => ("Would you like an AI to help?", "It can then read your boards, add cards and move them. You see every change, and can undo it."),
        Step::Board => ("What would you like to plan?", "Pick one to start with. You can change everything later."),
    };
    let body: Option<Element<'_, Message>> = match w.step {
        Step::Hello => None,
        Step::Look => Some(look(app)),
        Step::Ai => Some(ai(app, w, room)),
        Step::Board => {
            let cell = room / 5.0;
            Some(row(Template::ALL.map(|t| start::template(t, app.start.lit == Some(t), cell))).into())
        }
    };
    let next = w.step.by(1).map(|s| {
        match w.step {
            Step::Hello => action("arrow-right", "Let's go").main(),
            Step::Ai if !w.ai.iter().any(|(_, r)| r.is_ok()) => action("arrow-right", "Not now"),
            _ => action("arrow-right", "Next").main(),
        }
        .on_press(msg(Msg::Go(s)))
    });
    let words = column![text(title).size(ts(26.0)).font(SEMIBOLD).center(), text(line).size(ts(14.0)).color(SOFT).center()].spacing(8).align_x(Alignment::Center);
    let page = column![words].push(body).push(next).spacing(26).align_x(Alignment::Center).width(room);
    // A step comes in from the side it lies on.
    let from = if w.onward { 36.0 } else { -36.0 };
    let page = live(page, |_, _| {}).key(w.step).enter(0, 170).shift(move |l| Vector::new(from * (1.0 - l.enter), 0.0));
    let low = app.size.height < 620.0;
    let all = column![puffling(if low { 84.0 } else { 150.0 }, false, w.out, false), page].spacing(if low { 10 } else { 22 }).align_x(Alignment::Center);
    let all = container(all).center_x(Fill).padding([10, 0]);
    let all = container(crate::widgets::scroll::scroll(scrollable(all).id("welcome"))).center_y(Fill).width(Fill);

    let back = w.step.by(-1).map(|s| round_in("arrow-left", "Back", SOFT, 34.0, Some(msg(Msg::Go(s)))));
    let back = container(back.unwrap_or_else(|| Space::new().into())).width(ts(120.0));
    let skip = container(action("x", "Skip").on_press(msg(Msg::Finish))).width(ts(120.0)).align_right(ts(120.0));
    let foot = row![back, space::horizontal(), dots(w.step), space::horizontal(), skip].align_y(Alignment::Center).height(ts(40.0));
    container(column![all, foot]).padding([16, 20]).into()
}

/// Where you are: the current step's dot is wider.
fn dots<'a>(step: Step) -> Element<'a, Message> {
    row(Step::ALL.map(|s| {
        live(Space::new().width(26).height(10), |p, l| {
            let w = 8.0 + 16.0 * l.on;
            let at = Rectangle::new(Point::new(p.bounds.center_x() - w / 2.0, p.bounds.center_y() - 4.0), Size::new(w, 8.0));
            p.fill(at, 4.0, mix(tok().badge, tok().accent, l.on));
        })
        .on(s == step)
        .into()
    }))
    .into()
}

fn look(app: &App) -> Element<'_, Message> {
    let themes = row(THEMES.map(|(name, t)| theme_card(name, t, app.prefs.theme == name))).spacing(10);
    let own = THEMES.iter().find(|(n, _)| *n == app.prefs.theme).map_or(tok().accent, |(_, t)| t.accent);
    let set = |a: Option<&str>| Message::Prefs(preferences::Msg::Accent(a.map(Into::into)));
    let mut accents = row![swatch(own, app.prefs.accent.is_none(), "The theme's own", set(None))].spacing(8);
    for (name, c) in PALETTE {
        accents = accents.push(swatch(c, app.prefs.accent.as_deref() == Some(name), capital(name), set(Some(name))));
    }
    column![themes.wrap().vertical_spacing(10), accents.wrap()].spacing(20).align_x(Alignment::Center).into()
}

/// A theme as a small board in its own colors.
fn theme_card<'a>(name: ThemeName, t: Tokens, on: bool) -> Element<'a, Message> {
    let size = Size::new(ts(128.0), ts(86.0));
    let body = column![Space::new().width(size.width).height(size.height + 8.0), text(format!("{name:?}")).size(ts(13.0)).font(MEDIUM)].spacing(4).align_x(Alignment::Center);
    live(body, move |p, l| {
        let b = Rectangle::new(p.bounds.position() + Vector::new(0.0, 4.0 - 3.0 * l.hover), size);
        p.fill(b.expand(3.0 * l.on), 18.0, t.accent);
        p.fill(b.expand(1.0), 16.0, alpha(tok().text, 0.1 * (1.0 - l.on)));
        p.raised(b, 15.0, t.bg, 0.3);
        let k = size.width / 128.0;
        let mut part = |x: f32, y: f32, w: f32, h: f32, r: f32, c| p.fill(Rectangle::new(b.position() + Vector::new(x * k, y * k), Size::new(w * k, h * k)), r * k, c);
        part(6.0, 6.0, 24.0, 74.0, 7.0, t.panel);
        part(10.0, 11.0, 16.0, 7.0, 3.5, t.accent);
        part(10.0, 22.0, 16.0, 7.0, 3.5, t.card);
        for (x, cards) in [(36.0, &["violet", "cyan", "pink"][..]), (80.0, &["yellow", "green"][..])] {
            part(x, 6.0, 40.0, 10.0 + 18.0 * cards.len() as f32, 8.0, t.panel);
            for (i, c) in cards.iter().enumerate() {
                part(x + 4.0, 11.0 + 18.0 * i as f32, 32.0, 14.0, 4.5, mix(t.card, resolve(c), 0.4));
            }
        }
    })
    .on(on)
    .ink(|l| mix(SOFT, tok().text, l.on.max(l.hover)))
    .on_press(Message::Prefs(preferences::Msg::Theme(name)))
    .into()
}

fn ai<'a>(app: &'a App, w: &'a State, room: f32) -> Element<'a, Message> {
    let tiles = [(Client::Claude, "message-circle", "violet"), (Client::ClaudeCode, "square-terminal", "orange"), (Client::Cursor, "mouse-pointer-2", "blue"), (Client::VsCode, "code-xml", "cyan")].map(|(c, icon, color)| {
        let did = w.ai.iter().find(|(x, _)| *x == c).map(|(_, r)| r);
        let there = !c.configs(&app.ai_dirs).is_empty();
        let (under, ink) = match did {
            Some(Ok(t)) => (t.as_str(), mix(tok().text, SOFT, 0.3)),
            Some(Err(t)) => (t.as_str(), resolve("red")),
            None if there => ("Click to connect it", SOFT),
            None => ("Not on this computer", alpha(SOFT, 0.6)),
        };
        tile_with(icon, c.name(), text(under).size(ts(11.0)).color(ink), matches!(did, Some(Ok(_))), resolve(color), there.then(|| msg(Msg::SetUp(c))))
    });
    let note = match app.prefs.mcp.level {
        Level::ReadOnly => "It may only look.",
        Level::Edit => "It can never delete anything.",
        Level::Full => "It may also delete.",
    };
    let more = text(format!("{note} Change that, or connect another app, in Preferences under AI.")).size(ts(12.0)).color(SOFT).center();
    column![column(tiles).spacing(10).width(room.min(ts(380.0))), more].spacing(14).align_x(Alignment::Center).into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::tests::{board, test_app};
    use crate::app::Editing;
    use crate::prefs::Prefs;
    use iced::keyboard::{Key, Modifiers};

    fn new() -> (tempfile::TempDir, App) {
        let d = tempfile::tempdir().unwrap();
        let mut app = App::open(d.path().to_path_buf(), d.path().to_path_buf()).0;
        app.ai_dirs = crate::mcp::connect::Dirs { roaming: d.path().into(), local: d.path().into(), home: d.path().into() };
        let _ = app.greet();
        (d, app)
    }
    fn key(app: &mut App, k: Named) {
        let _ = app.update(Message::RawKey(Key::Named(k), Modifiers::empty()));
        let _ = app.view();
    }
    fn step(app: &App) -> Option<Step> {
        app.welcome.as_ref().map(|w| w.step)
    }

    #[test]
    fn greets_new_people_once() {
        let (d, mut app) = new();
        assert_eq!(step(&app), Some(Step::Hello));
        key(&mut app, Named::Escape);
        assert!(app.welcome.is_none() && Prefs::load(d.path()).welcomed);
        let _ = app.greet();
        assert!(app.welcome.is_none(), "not a second time");

        let (_d, mut app) = test_app();
        let _ = app.greet();
        assert!(app.welcome.is_none(), "not someone with boards");
        let _ = app.update(Message::OpenPrefs);
        let _ = app.update(msg(Msg::Open));
        assert!(step(&app) == Some(Step::Hello) && app.modal_layer().is_some() == app.parting.is_some(), "but they can ask for it");
    }

    #[test]
    fn enter_goes_through_it_and_makes_a_board() {
        let (d, mut app) = new();
        for s in [Step::Look, Step::Ai, Step::Board] {
            key(&mut app, Named::Enter);
            assert_eq!(step(&app), Some(s));
        }
        key(&mut app, Named::ArrowRight);
        key(&mut app, Named::ArrowRight);
        assert_eq!(app.start.lit, Some(Template::Bugs));
        key(&mut app, Named::Enter);
        assert_eq!(board(&app).columns[0].name, "New");
        assert!(app.welcome.is_none() && matches!(app.editing, Editing::BoardName { .. }));
        assert!(Prefs::load(d.path()).welcomed);
    }

    #[test]
    fn back_is_possible_and_shortcuts_wait() {
        let (_d, mut app) = new();
        key(&mut app, Named::ArrowRight);
        key(&mut app, Named::ArrowLeft);
        key(&mut app, Named::ArrowLeft);
        assert_eq!(step(&app), Some(Step::Hello));
        let _ = app.update(Message::RawKey(Key::Character("n".into()), Modifiers::empty()));
        assert!(app.editing == Editing::None && app.welcome.is_some());
    }

    #[test]
    fn connects_only_the_apps_that_are_there_and_only_when_asked() {
        let (d, mut app) = new();
        std::fs::create_dir(d.path().join(".cursor")).unwrap();
        let file = d.path().join(".cursor/mcp.json");
        let _ = app.update(msg(Msg::Go(Step::Ai)));
        let _ = app.view();
        assert!(!file.exists());
        let _ = app.update(msg(Msg::SetUp(Client::Cursor)));
        assert!(std::fs::read_to_string(&file).unwrap().contains("puffling"));
        let _ = app.update(msg(Msg::SetUp(Client::Claude)));
        let w = app.welcome.as_ref().unwrap();
        assert!(w.ai[0].1.is_ok() && w.ai[1].1.is_err());
    }

    #[test]
    fn its_icons_exist() {
        for name in ["arrow-right", "arrow-left", "x", "message-circle", "mouse-pointer-2", "code-xml", "folder", "bird"] {
            assert!(crate::icons::builtin(name).is_some(), "{name}");
        }
    }
}
