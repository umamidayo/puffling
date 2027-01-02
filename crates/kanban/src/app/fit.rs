//! How the window's size shapes the layout (tests included: every control stays reachable).
use super::App;
use crate::theme::ts;
use iced::Size;

/// The window when the app first opens, and the smallest it can get.
pub const DEFAULT: Size = Size::new(1280.0, 800.0);
pub const MIN: Size = Size::new(480.0, 400.0);

impl App {
    /// Is there less than `w` (designed at normal text size) of `have`?
    fn under(have: f32, w: f32) -> bool {
        have < w * ts(1.0)
    }

    /// There's no room for the boards list: it folds into a strip and opens over the board.
    pub fn narrow(&self) -> bool {
        Self::under(self.size.width, 860.0)
    }

    /// There's no room for Activity either.
    pub fn tight(&self) -> bool {
        Self::under(self.size.width, 1100.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::welcome;
    use crate::app::tests::{add_card, board, test_app};
    use crate::app::panels::{Msg, Which};
    use crate::app::{BoardTab, Editing, Message, Modal, activity_panel, docs, menus, preferences, titlebar};
    use iced::{Font, Rectangle, widget::Id};
    use iced_test::Simulator;
    use kanban_core::model::{Layout, LayoutMode};

    fn resize(app: &mut App, w: f32, h: f32) {
        let _ = app.update(Message::Window(titlebar::Msg::Resized(Size::new(w, h))));
    }

    fn ui(app: &App) -> Simulator<'_, Message> {
        Simulator::with_size(iced::Settings { default_font: Font::with_name("Segoe UI"), ..Default::default() }, app.size, app.view())
    }

    fn whole(app: &App, id: &'static str) -> Option<Rectangle> {
        visible(&mut ui(app), id)
    }

    /// The visible part of a widget, if it's all there.
    fn visible(ui: &mut Simulator<'_, Message>, id: &'static str) -> Option<Rectangle> {
        let found = ui.find(Id::new(id)).ok()?;
        let seen = found.visible_bounds()?;
        (seen.width > 10.0 && seen.width >= found.bounds().width - 0.5 && seen.height >= found.bounds().height - 0.5).then_some(seen)
    }

    const TOOLS: [&str; 6] = ["tool-view", "tool-filter", "tool-search", "tool-activity", "tool-settings", "menu-dots"];

    #[test]
    fn every_tool_can_be_reached_at_every_size() {
        let (_d, mut app) = test_app();
        crate::app::anim::set_on(false);
        for name in ["Trip", "A board with quite a long name for a narrow window"] {
            let id = app.current.clone().unwrap();
            let _ = app.update(Message::StartEdit(Editing::BoardName { board_id: id, value: name.into() }));
            let _ = app.update(Message::CommitEdit);
            for w in [480.0, 859.0, 1000.0, 1280.0] {
                resize(&mut app, w, 600.0);
                for size in [13, 15] {
                    app.prefs.text_size = size;
                    for (searching, pinned) in [("", false), ("", true), ("x", false)] {
                        app.bar.pinned = pinned;
                        let _ = app.update(Message::SearchChanged(searching.into()));
                        let mut ui = ui(&app);
                        let mut seen: Vec<Rectangle> = Vec::new();
                        let out = app.bar_open();
                        // Open tools may cover the switcher, which comes back when they fold.
                        let wanted: &[&str] = if out { &TOOLS } else { &["tabs", "menu-dots"] };
                        for id in wanted {
                            let b = visible(&mut ui, id).unwrap_or_else(|| panic!("{id} is cut off at {w} ({name}, {size}, {searching:?})"));
                            assert!(b.height < 50.0, "{id} is squashed at {w}: {b:?}");
                            assert!(seen.iter().all(|s| s.intersection(&b).is_none()), "{id} overlaps at {w}");
                            seen.push(b);
                        }
                    }
                }
            }
        }
        crate::app::anim::set_on(true);
    }

    #[test]
    fn top_bar_is_one_line_at_the_default_size() {
        let (_d, app) = test_app();
        let (tabs, dots) = (whole(&app, "tabs").unwrap(), whole(&app, "menu-dots").unwrap());
        assert!((tabs.center_y() - dots.center_y()).abs() < 4.0, "{tabs:?} {dots:?}");
        assert!(dots.x + dots.width > DEFAULT.width - 40.0, "the button stays on the right: {dots:?}");
    }

    #[test]
    fn menus_stay_inside_the_window() {
        let (_d, mut app) = test_app();
        crate::app::anim::set_on(false);
        let card = add_card(&mut app, 0, "a");
        let col = board(&app).columns[0].id.clone();
        for (w, h) in [(480.0, 400.0), (1280.0, 800.0)] {
            resize(&mut app, w, h);
            for id in [menus::MenuId::View, menus::MenuId::Filter, menus::MenuId::Settings, menus::MenuId::Column(col.clone()), menus::MenuId::Context(menus::Target::Card(card.clone()))] {
                app.cursor = iced::Point::new(w - 5.0, h - 5.0);
                let _ = app.update(Message::Menu(menus::Msg::Toggle(id.clone())));
                let mut ui = ui(&app);
                let b = ui.find(Id::new("menu-list")).unwrap_or_else(|e| panic!("{id:?}: {e}")).bounds();
                assert!(b.x >= 0.0 && b.y >= 0.0 && b.x + b.width <= w + 0.5 && b.y + b.height <= h + 0.5, "{id:?} at {w}: {b:?}");
                drop(ui);
                app.menu = None;
            }
        }
        crate::app::anim::set_on(true);
    }

    /// Picking a code block's language: the list lies beside its button, not over it or elsewhere.
    #[test]
    fn every_language_list_opens_at_its_own_button() {
        let (_d, mut app) = test_app();
        crate::app::anim::set_on(false);
        let page = "```rust\na\n```\n\n".repeat(5);
        app.run_op(kanban_core::ops::Op::WriteDoc { title: "Code".into(), text: Some(page) }).unwrap();
        let _ = app.update(Message::Docs(docs::Msg::Open("Code".into())));
        for h in [800.0, 600.0] {
            resize(&mut app, 1280.0, h);
            for i in (0..5).filter(|i| h > 600.0 || *i < 4) {
                let block = ui(&app).find(Id::from(docs::editor::block_id(i))).unwrap().bounds();
                app.menu = None;
                let _ = app.update(Message::Menu(menus::Msg::Toggle(menus::MenuId::Lang(i))));
                let mut ui = ui(&app);
                let list = ui.find(Id::new("menu-list")).unwrap().bounds();
                let button = Rectangle { y: block.y - ts(48.0), height: ts(44.0), ..block };
                assert!(list.intersection(&button).is_none_or(|r| r.height < 8.0), "{h} {i}: {list:?} lies over {button:?}");
                assert!(list.height > 100.0 && list.y >= 0.0 && list.y + list.height <= h, "{h} {i}: {list:?}");
                assert!(h - block.y < 240.0 || list.y > block.y, "{h} {i}: with room below it opens there");
                let back = ui.find(Id::new("menu-back")).unwrap().bounds();
                let find = ui.find(Id::new("menu-search")).unwrap().bounds();
                for b in [list, find] {
                    assert!(b.is_within(&back), "{h} {i}: the code shows through behind {b:?}, outside {back:?}");
                }
            }
        }
        crate::app::anim::set_on(true);
    }

    #[test]
    fn a_due_date_stays_whole_on_a_full_card() {
        use kanban_core::model::{Author, CardWidth, ChecklistItem, Comment, Entry, EntryKind};
        let (_d, mut app) = test_app();
        crate::app::anim::set_on(false);
        let id = add_card(&mut app, 0, "a");
        for (n, name) in ["Mobile", "Server", "Design", "Reminders", "Launch"].into_iter().enumerate() {
            let entry = Entry { id: format!("t{n}"), name: name.into(), color: "green".into(), icon: None };
            app.run_op(kanban_core::ops::Op::AddEntry { kind: EntryKind::Tag, entry, index: n, restore_on: Vec::new() }).unwrap();
        }
        let comment = Comment { id: "c".into(), author: Author::User, text: "x".into(), at: jiff::Timestamp::now(), who: None };
        app.run_op(kanban_core::ops::Op::AddComment { card_id: id.clone(), comment }).unwrap();
        for (width, size) in [(CardWidth::S, 13), (CardWidth::M, 13), (CardWidth::Xl, 13), (CardWidth::S, 15)] {
            let layout = Layout { card_width: width, ..board(&app).layout };
            let _ = app.update(Message::SetLayout(layout));
            app.prefs.text_size = size;
            app.apply_look();
            for n in 0..=5 {
                let patch = kanban_core::ops::CardPatch {
                    tags: Some((0..n).map(|i| format!("t{i}")).collect()),
                    priority: Some(Some(board(&app).settings.priorities[0].id.clone())),
                    due: Some(Some(jiff::civil::date(2027, 12, 28))),
                    links: Some(vec!["Guide".into(); 2]),
                    checklist: Some(vec![ChecklistItem::new("x".into(), true)]),
                    ..Default::default()
                };
                app.run_op(kanban_core::ops::Op::UpdateCard { card_id: id.clone(), patch }).unwrap();
                let due = ui(&app).find(Id::new("card-due")).unwrap().bounds();
                assert!(due.width > ts(40.0) && due.height < ts(24.0), "{width:?} {size} {n} tags: {due:?}");
            }
        }
        app.prefs.text_size = 13;
        app.apply_look();
        crate::app::anim::set_on(true);
    }

    #[test]
    fn a_narrow_window_folds_the_boards_list_into_a_strip() {
        let (_d, mut app) = test_app();
        crate::app::anim::set_on(false);
        let _ = app.update(Message::Tab(BoardTab::Board));
        assert!(ui(&app).find("This computer").is_ok());
        resize(&mut app, 620.0, 520.0);
        assert!(ui(&app).find("This computer").is_err());
        let _ = app.update(Message::Panel(Msg::Open(Which::Boards)));
        assert!(ui(&app).find("This computer").is_ok());
        // Picking a board leaves it open, for a look at the next one.
        let id = app.current.clone().unwrap();
        app.select_board(id);
        assert!(app.peeking(Which::Boards));
        let _ = app.update(Message::Key(crate::app::keys::Action::Escape));
        assert!(!app.peeking(Which::Boards));
        // A new board is named in the list.
        let _ = app.update(Message::AddBoard);
        let mut sim = ui(&app);
        assert!(sim.find(Id::new(crate::app::board_view::EDIT_ID)).is_ok());
        drop(sim);
        let _ = app.update(Message::CommitEdit);
        assert!(!app.peeking(Which::Boards) && app.boards.len() == 2);
        crate::app::anim::set_on(true);
    }

    /// Both panels, on either side, in every window: the board's own controls stay whole.
    #[test]
    fn panels_never_push_the_top_bar_out() {
        let (_d, mut app) = test_app();
        crate::app::anim::set_on(false);
        let _ = app.update(Message::Activity(activity_panel::Msg::Toggle));
        for right in [false, true] {
            (app.prefs.boards_panel.right, app.prefs.activity_panel.right) = (right, right);
            for (w, h) in [(480.0, 400.0), (900.0, 640.0), (1280.0, 800.0)] {
                resize(&mut app, w, h);
                let dots = whole(&app, "menu-dots").unwrap_or_else(|| panic!("cut off at {w}, {right}"));
                assert!(dots.x + dots.width <= w, "{dots:?}");
            }
        }
        crate::app::anim::set_on(true);
    }

    #[test]
    fn the_first_boards_button_is_whole_in_the_smallest_window() {
        let (_d, mut app) = test_app();
        crate::app::anim::set_on(false);
        let id = app.current.clone().unwrap();
        let _ = app.update(Message::DeleteBoard(id));
        for size in [(480.0, 400.0), (1280.0, 800.0)] {
            resize(&mut app, size.0, size.1);
            for m in [crate::app::start::Msg::Open, crate::app::start::Msg::Close] {
                let _ = app.update(Message::Start(m));
                assert!(whole(&app, "start").is_some() && whole(&app, "menu-dots").is_some(), "{size:?}");
            }
        }
        crate::app::anim::set_on(true);
    }

    #[test]
    fn rows_fit_the_window() {
        let (_d, mut app) = test_app();
        let l = Layout { mode: LayoutMode::Wrap, per_row: 4, ..board(&app).layout };
        assert_eq!(crate::app::board_view::rows_shown(&app, &l), 3);
        resize(&mut app, 1920.0, 800.0);
        assert_eq!(crate::app::board_view::rows_shown(&app, &l), 4);
        resize(&mut app, 480.0, 800.0);
        assert_eq!(crate::app::board_view::rows_shown(&app, &l), 1);
    }

    #[test]
    fn preferences_scroll_in_a_low_window() {
        let (_d, mut app) = test_app();
        let _ = app.update(Message::OpenPrefs);
        resize(&mut app, 480.0, 400.0);
        assert!(whole(&app, "dialog").is_some() && whole(&app, "dialog-scroll").is_some());
    }

    /// Pictures of things on their way, in `FIT_DIR`.
    #[test]
    #[ignore = "writes pictures for a person to look at"]
    fn motion() {
        use crate::app::{BoardTab, drag};
        use iced::{Event, window};
        use std::time::{Duration, Instant};
        let dir = std::path::PathBuf::from(std::env::var_os("FIT_DIR").expect("set FIT_DIR"));
        let (_d, mut app) = test_app();
        let mut ids = Vec::new();
        for (c, t) in [(0, "Book the flights"), (0, "Renew passport before March"), (0, "Plain card"), (1, "Compare hotels near the station"), (2, "Pick dates")] {
            ids.push(add_card(&mut app, c, t));
        }
        app.toasts.items.clear();
        app.size = iced::Size::new(1280.0, 800.0);
        // Runs the events, then frames until `ms` after the first, and takes a picture.
        let shot = |app: &App, name: &str, at: iced::Point, events: Vec<Event>, ms: u64| {
            let mut ui = ui(app);
            ui.point_at(at);
            let (_, t) = (ui.simulate(events), Instant::now());
            // In real time, which is what the picture is taken at.
            while t.elapsed() < Duration::from_millis(ms) {
                let _ = ui.simulate([Event::Window(window::Event::RedrawRequested(Instant::now()))]);
                std::thread::sleep(Duration::from_millis(5));
            }
            assert!(ui.snapshot(&crate::theme::app_theme()).unwrap().matches_image(dir.join(format!("move-{name}.png"))).unwrap());
        };
        let mid = iced::Point::new(700.0, 500.0);
        std::thread::sleep(Duration::from_millis(300));
        // The middle-click mark, pulled down to the right.
        use iced::mouse::{Button, Event as Mouse};
        let pull = |to: iced::Point| vec![Event::Mouse(Mouse::ButtonPressed(Button::Middle)), Event::Mouse(Mouse::ButtonReleased(Button::Middle)), Event::Mouse(Mouse::CursorMoved { position: to })];
        let app_size = std::mem::replace(&mut app.size, iced::Size::new(640.0, 300.0));
        for (n, to) in [("ring-rest", (302.0, 202.0)), ("ring-far", (430.0, 260.0)), ("ring-left", (180.0, 190.0))] {
            shot(&app, n, iced::Point::new(300.0, 200.0), pull(to.into()), 400);
        }
        app.size = app_size;
        // Dragging, with a picture of the card in the hand.
        let spot = ui(&app).find("Plain card").unwrap().bounds();
        let press = iced::Point::new(spot.x + 40.0, spot.y + 6.0);
        let mut before = ui(&app);
        before.point_at(press);
        let _ = before.simulate([Event::Mouse(Mouse::ButtonPressed(Button::Left))]);
        for m in before.into_messages().collect::<Vec<_>>() {
            let _ = app.update(m);
        }
        for p in [press, iced::Point::new(press.x + 330.0, press.y + 30.0)] {
            let _ = app.update(Message::CursorMoved(p));
        }
        let _ = app.update(Message::Drag(drag::Event::HoverCard { col: 1, idx: 0, y: 50.0, height: 60.0, lane: None }));
        std::thread::sleep(Duration::from_millis(300));
        shot(&app, "drag", app.cursor, vec![], 0);
        let _ = app.update(Message::Drag(drag::Event::Release));
        shot(&app, "drop-60", app.cursor, vec![], 60);
        let last = board(&app).columns[2].id.clone();
        std::thread::sleep(Duration::from_millis(700));
        let _ = app.update(Message::MoveCardTo(ids[4].clone(), board(&app).columns[0].id.clone()));
        let _ = app.update(Message::MoveCardTo(ids[4].clone(), last));
        app.toasts.items.clear();
        shot(&app, "land-120", app.cursor, vec![], 120);
        // With a picture of the card taken before, and the pointer on its way.
        let photo = {
            let still = ui(&app).find("Renew passport before March").unwrap().bounds();
            let from = Rectangle::new(iced::Point::new(still.x - 14.0, still.y - 11.0), app.lift.grab.unwrap().from.size());
            app.lift.grab = Some(crate::widgets::carry::Grab { at: iced::Vector::new(40.0, 20.0), from, whole: true });
            crate::app::lift::tests::photo(&mut ui(&app), from)
        };
        let _ = app.update(Message::Drag(drag::Event::Press(drag::Item::Card { id: ids[1].clone(), from_col: 0, from_idx: 1 })));
        for p in [press, iced::Point::new(press.x + 330.0, press.y + 30.0)] {
            let _ = app.update(Message::CursorMoved(p));
        }
        (app.lift.tilt, app.lift.picture) = (5.0, Some(photo));
        shot(&app, "tilt", app.cursor, vec![], 100);
        let _ = app.update(Message::Drag(drag::Event::Cancel));
        // Windows, pages and the panel over the board.
        app.open_card(ids[0].clone());
        for ms in [0, 40, 90, 250] {
            shot(&app, &format!("open-{ms}"), mid, vec![], ms);
        }
        let _ = app.update(Message::CloseModal);
        shot(&app, "close-50", mid, vec![], 50);
        app.parting = None;
        let _ = app.update(Message::Tab(BoardTab::Archive));
        shot(&app, "page", mid, vec![], 0);
        let _ = app.update(Message::Tab(BoardTab::Board));
        app.prefs.boards_panel.folded = true;
        let _ = app.update(Message::Panel(Msg::Open(Which::Boards)));
        std::thread::sleep(Duration::from_millis(300));
        shot(&app, "peek", iced::Point::new(100.0, 300.0), vec![], 0);
    }

    /// The list of languages over a page full of code, in `FIT_DIR`.
    #[test]
    #[ignore = "writes pictures for a person to look at"]
    fn languages() {
        use crate::app::docs;
        use iced::{Event, window};
        let dir = std::path::PathBuf::from(std::env::var_os("FIT_DIR").expect("set FIT_DIR"));
        let (_d, mut app) = test_app();
        let code = "fn main() { let answer: Vec<&str> = vec![\"a long line of code under the list\"]; }\n".repeat(14);
        app.run_op(kanban_core::ops::Op::WriteDoc { title: "Code".into(), text: Some(format!("```rust\n{code}```\n")) }).unwrap();
        let _ = app.update(Message::Docs(docs::Msg::Open("Code".into())));
        resize(&mut app, 1000.0, 640.0);
        app.toasts.items.clear();
        let _ = app.update(Message::Menu(menus::Msg::Toggle(menus::MenuId::Lang(0))));
        let mut ui = ui(&app);
        let t = std::time::Instant::now();
        while t.elapsed().as_millis() < 600 {
            let _ = ui.simulate([Event::Window(window::Event::RedrawRequested(std::time::Instant::now()))]);
        }
        assert!(ui.snapshot(&crate::theme::app_theme()).unwrap().matches_image(dir.join("languages.png")).unwrap());
    }

    /// Pictures of right-click menus and hints, in `FIT_DIR`.
    #[test]
    #[ignore = "writes pictures for a person to look at"]
    fn pointed() {
        use crate::app::{BoardTab, docs};
        use iced::{Event, window};
        use menus::{MenuId, Target};
        let dir = std::path::PathBuf::from(std::env::var_os("FIT_DIR").expect("set FIT_DIR"));
        let (_d, mut app) = test_app();
        app.prefs.animations = false;
        app.anims.enabled = false;
        app.apply_look();
        let long = "A page with a name that is much too long for the list";
        add_card(&mut app, 0, "Book the flights");
        app.run_op(kanban_core::ops::Op::WriteDoc { title: long.into(), text: Some("Some words here.\n\n> [!tip] Seats\n> On the left.\n\n```powershell\nGet-Date\n```\n".into()) }).unwrap();
        app.size = Size::new(1000.0, 640.0);
        app.toasts.items.clear();
        // Rests the pointer there until hints show.
        let shot = |app: &App, name: &str, at: iced::Point| {
            let mut ui = ui(app);
            ui.point_at(at);
            for _ in 0..5 {
                let _ = ui.simulate([Event::Window(window::Event::RedrawRequested(std::time::Instant::now()))]);
                std::thread::sleep(std::time::Duration::from_millis(150));
            }
            assert!(ui.snapshot(&crate::theme::app_theme()).unwrap().matches_image(dir.join(format!("{name}.png"))).unwrap());
        };
        let col = board(&app).columns[0].id.clone();
        let menu = |app: &mut App, name: &str, t: Target, at: iced::Point| {
            app.cursor = at;
            let _ = app.update(Message::Context(t));
            shot(app, name, iced::Point::ORIGIN);
            app.menu = None;
        };
        menu(&mut app, "menu-space", Target::Space { column: col, lane: None }, iced::Point::new(420.0, 300.0));
        menu(&mut app, "menu-empty", Target::Empty, iced::Point::new(700.0, 400.0));
        shot(&app, "hint-search-off", iced::Point::ORIGIN);
        app.bar.pinned = true;
        for (name, id) in [("hint-search", "tool-search"), ("hint-tabs", "tabs")] {
            let b = ui(&app).find(Id::new(id)).unwrap().bounds();
            shot(&app, name, iced::Point::new(b.x + b.width - 15.0, b.center_y()));
        }
        app.bar.pinned = false;
        shot(&app, "hint-close-window", iced::Point::new(980.0, 15.0));
        app.open_card(board(&app).columns[0].cards[0].id.clone());
        let b = ui(&app).find(Id::new("dialog")).unwrap().bounds();
        shot(&app, "hint-close", iced::Point::new(b.x + b.width - 32.0, b.y + 34.0));
        app.modal = Modal::None;
        let _ = app.update(Message::Tab(BoardTab::Docs));
        let _ = app.update(Message::Docs(docs::Msg::Open(long.into())));
        menu(&mut app, "menu-text", Target::Text { block: Some(0), selected: true }, iced::Point::new(500.0, 200.0));
        let _ = app.update(Message::Menu(menus::Msg::Toggle(MenuId::Doc(docs::toolbar::Menu::Kind(0)))));
        shot(&app, "menu-turn", iced::Point::ORIGIN);
        app.menu = None;
        let b = ui(&app).find(Id::new(crate::widgets::aside::HANDLE)).unwrap().bounds();
        shot(&app, "hint-handle", b.center());
        let _ = app.update(Message::Docs(docs::Msg::List(true)));
        let b = ui(&app).find(Id::new(crate::widgets::aside::HANDLE)).unwrap().bounds();
        shot(&app, "hint-cut", iced::Point::new(b.x - 130.0, b.y + 15.0));
    }

    /// Pictures of the main screens at several sizes: `FIT_DIR=… cargo test -p kanban gallery -- --ignored`;
    /// `FIT_ONLY=card` takes only those with "card" in their name, `FIT_THEME=nord` another theme.
    #[test]
    #[ignore = "writes pictures for a person to look at"]
    fn gallery() {
        let dir = std::path::PathBuf::from(std::env::var_os("FIT_DIR").expect("set FIT_DIR"));
        let only = std::env::var("FIT_ONLY").unwrap_or_default();
        let (_d, mut app) = test_app();
        app.prefs.animations = false;
        app.anims.enabled = false;
        if let Ok(t) = std::env::var("FIT_THEME") {
            app.prefs.theme = crate::theme::THEMES.iter().find(|x| format!("{:?}", x.0).eq_ignore_ascii_case(&t)).expect("a theme").0;
        }
        app.apply_look();
        let mut card = String::new();
        for (n, (c, t)) in [(0, "Book the flights"), (0, "Renew passport before March"), (1, "Compare hotels near the station"), (2, "Pick dates"), (0, "Plain card")].into_iter().enumerate() {
            card = add_card(&mut app, c, t);
            let s = board(&app).settings.clone();
            let patch = kanban_core::ops::CardPatch {
                card_type: Some(s.types.get(n).map(|e| e.id.clone())),
                priority: Some(s.priorities.get(n).map(|e| e.id.clone())),
                tags: Some(s.tags.iter().take(n).map(|e| e.id.clone()).collect()),
                ..Default::default()
            };
            app.run_op(kanban_core::ops::Op::UpdateCard { card_id: card.clone(), patch }).unwrap();
        }
        let first = board(&app).columns[0].id.clone();
        let _ = app.update(Message::SetWip(first, Some(2)));
        let shot = |app: &mut App, name: &str| {
            if !name.contains(only.as_str()) {
                return;
            }
            for (w, h) in [(1280.0, 800.0), (900.0, 640.0), (620.0, 520.0), (480.0, 400.0)] {
                resize(app, w, h);
                app.toasts.items.clear();
                let pic = ui(app).snapshot(&crate::theme::app_theme()).unwrap();
                assert!(pic.matches_image(dir.join(format!("{name}-{w}.png"))).unwrap());
            }
        };
        for (name, step) in [("hello", welcome::Step::Hello), ("look", welcome::Step::Look), ("ai", welcome::Step::Ai), ("board", welcome::Step::Board)] {
            let _ = app.update(Message::Welcome(welcome::Msg::Open));
            let _ = app.update(Message::Welcome(welcome::Msg::Go(step)));
            let _ = app.update(Message::Welcome(welcome::Msg::Peek));
            shot(&mut app, &format!("welcome-{name}"));
        }
        let _ = app.update(Message::Welcome(welcome::Msg::Finish));
        shot(&mut app, "board");
        for id in [menus::MenuId::View, menus::MenuId::Filter, menus::MenuId::Settings, menus::MenuId::Column(board(&app).columns[0].id.clone())] {
            let name = format!("menu-{}", format!("{id:?}").split('(').next().unwrap());
            let _ = app.update(Message::Menu(menus::Msg::Toggle(id)));
            shot(&mut app, &name);
            app.menu = None;
        }
        let _ = app.update(Message::Activity(activity_panel::Msg::Toggle));
        std::thread::sleep(std::time::Duration::from_millis(600));
        shot(&mut app, "activity");
        let _ = app.update(Message::Activity(activity_panel::Msg::Toggle));
        std::thread::sleep(std::time::Duration::from_millis(600));
        app.open_card(card.clone());
        shot(&mut app, "card-plain");
        let first = board(&app).columns[0].cards[0].id.clone();
        use kanban_core::model::{Author, ChecklistItem, Comment};
        let items = [("Compare three airlines", true), ("Ask Sam about the dates", true), ("Book the seats", false)].map(|(t, done)| ChecklistItem::new(t.into(), done));
        let patch = kanban_core::ops::CardPatch {
            description: Some("Leave on a weekday if it saves more than 50 euros.\nNo stops longer than three hours.".into()),
            due: Some(Some(jiff::civil::date(2027, 3, 4))),
            checklist: Some(items.to_vec()),
            ..Default::default()
        };
        app.run_op(kanban_core::ops::Op::UpdateCard { card_id: first.clone(), patch }).unwrap();
        for (author, text) in [(Author::Claude, "The morning flight is the cheapest:\n```\nLX 1234  08:15\n```"), (Author::User, "Take it.")] {
            let comment = Comment { id: kanban_core::ids::new_id(), author, text: text.into(), at: jiff::Timestamp::now(), who: None };
            app.run_op(kanban_core::ops::Op::AddComment { card_id: first.clone(), comment }).unwrap();
        }
        for (n, (name, color)) in [("Mobile", "green"), ("Server", "blue"), ("Design", "pink"), ("Reminders", "orange"), ("Launch", "violet")].into_iter().enumerate() {
            let entry = kanban_core::model::Entry { id: format!("t{n}"), name: name.into(), color: color.into(), icon: None };
            app.run_op(kanban_core::ops::Op::AddEntry { kind: kanban_core::model::EntryKind::Tag, entry, index: n, restore_on: Vec::new() }).unwrap();
        }
        let patch = kanban_core::ops::CardPatch { tags: Some(board(&app).settings.tags.iter().map(|e| e.id.clone()).collect()), links: Some(vec!["Trip guide".into(), "https://www.seat61.com/trains-and-routes".into()]), ..Default::default() };
        app.run_op(kanban_core::ops::Op::UpdateCard { card_id: first.clone(), patch }).unwrap();
        app.run_op(kanban_core::ops::Op::WriteDoc { title: "Trip guide".into(), text: Some("x".into()) }).unwrap();
        app.modal = Modal::None;
        shot(&mut app, "full-board");
        app.open_card(first);
        shot(&mut app, "card");
        for &d in crate::app::details::all(false) {
            let _ = app.update(Message::Menu(menus::Msg::Toggle(menus::MenuId::Detail(d))));
            shot(&mut app, &format!("detail-{d:?}"));
            app.menu = None;
        }
        for _ in 0..3 {
            let _ = app.update(Message::Card(crate::app::card_editor::Msg::Step(false)));
        }
        shot(&mut app, "card-tab");
        let _ = app.update(Message::Card(crate::app::card_editor::Msg::Start(crate::app::card_editor::Piece::Comment)));
        shot(&mut app, "card-typing");
        app.modal = Modal::None;
        let col = board(&app).columns[1].id.clone();
        let _ = app.update(Message::StartEdit(crate::app::Editing::NewCard { column_id: col, value: "A new card".into(), lane: None }));
        shot(&mut app, "new-card");
        let _ = app.update(Message::StartEdit(crate::app::Editing::NewColumn { value: String::new() }));
        shot(&mut app, "new-column");
        app.editing = Default::default();
        let _ = app.update(Message::SearchChanged("zzz".into()));
        shot(&mut app, "no-matches");
        let _ = app.update(Message::Key(crate::app::keys::Action::Escape));
        for m in [Message::OpenSettings, Message::OpenPrefs] {
            let name = format!("{m:?}");
            let _ = app.update(m);
            shot(&mut app, &name);
            app.modal = Modal::None;
        }
        let _ = app.update(Message::OpenPrefs);
        let _ = app.update(Message::Prefs(preferences::Msg::Tab(preferences::Tab::Sounds)));
        shot(&mut app, "sounds");
        let _ = app.update(Message::Prefs(preferences::Msg::Tab(preferences::Tab::Ai)));
        shot(&mut app, "connect");
        app.modal = Modal::None;
        let _ = app.update(Message::OpenPicker(crate::app::PickTarget::Column(board(&app).columns[0].id.clone())));
        shot(&mut app, "icon");
        app.modal = Modal::None;
        app.run_op(kanban_core::ops::Op::ArchiveCard { card_id: card }).unwrap();
        let _ = app.update(Message::Tab(BoardTab::Archive));
        shot(&mut app, "archive");
        let _ = app.update(Message::Tab(BoardTab::Docs));
        let _ = app.update(Message::Docs(docs::Msg::New));
        shot(&mut app, "docs");
        // A fuller page: boxes, code, a sound, and what pops up over it.
        let files = kanban_core::ops::files::files_dir(&app.ctx.as_ref().unwrap().docs_dir);
        std::fs::create_dir_all(&files).unwrap();
        for f in ["walkthrough.mp3", "harbour.mp4"] {
            std::fs::write(files.join(f), b"x").unwrap();
        }
        let page = "Read this before the trip. The **morning** train is the cheapest.\n\n## Before you leave\n\n- Passports\n- Tickets\n\n> [!tip] Seats\n> Book on the left side for the view.\n\n> [!warning] Luggage\n> Only one large bag each.\n\n```powershell\nGet-Date\n```\n\n![[walkthrough.mp3]]\n\n![[harbour.mp4]]\n\n---\n\nhttps://youtu.be/dQw4w9WgXcQ\n";
        app.run_op(kanban_core::ops::Op::WriteDoc { title: "Trip guide".into(), text: Some(page.into()) }).unwrap();
        let _ = app.update(Message::Docs(docs::Msg::Open("Trip guide".into())));
        let sound = files.join("walkthrough.mp3");
        let _ = app.update(Message::Docs(docs::Msg::Loaded(sound.clone(), crate::media::Loaded::Clip(None))));
        let bars = (0..crate::media::BARS).map(|i| 0.3 + 0.7 * (i as f32 * 0.7).sin().abs()).collect();
        let _ = app.update(Message::Docs(docs::Msg::Shaped(sound.clone(), Some(crate::media::Shape { bars, length: std::time::Duration::from_secs(200) }))));
        let _ = app.update(Message::Docs(docs::Msg::Scrub(sound, 70.0)));
        shot(&mut app, "page");
        let edit = |i, a| Message::Docs(docs::Msg::Editor(docs::editor::Msg::Edit(i, a)));
        use iced::widget::text_editor::{Action, Edit as E, Motion};
        let _ = app.update(edit(0, Action::Select(Motion::DocumentEnd)));
        shot(&mut app, "page-bar");
        let _ = app.update(Message::Docs(docs::Msg::List(true)));
        shot(&mut app, "page-list");
        let _ = app.update(Message::Docs(docs::Msg::Open("Untitled".into())));
        let _ = app.update(edit(0, Action::Edit(E::Insert('/'))));
        shot(&mut app, "page-slash");
        app.menu = None;
        // What's kept as written, drawn; then the branches of a project.
        let _ = app.update(Message::Docs(docs::Msg::List(true)));
        let md = "### Status\n\n| ID | Work | Where | Done |\n|---|---|---|--:|\n| 1 | Shadow pass reads the **new** buffer, and the old path is gone from every renderer that used it | `src/render/shadow.rs` | 80% |\n| 2 | [Guide](docs/guide.md) | [[Trip guide]] | 5% |\n| 3 | Plain | list[0] | – |\n\n1. First\n2. Second\n   - inner `code`\n   - [ ] inner task\n\n- [ ] Write the page\n- [x] Read it\n\n> A quote with **bold** words\n> - and a list\n\n> [!important] Read this\n> Body\n\n<div>html</div>\n\n```lua\nlocal first = material.get(self, \"palette\")[1] -- shelter\nmaterial.set(self, \"wetness\", 0)\n```\n\n- In a list\n  ```glsl\n  uniform vec3 tint : color = vec3(0.35);\n  void fragment() { ALBEDO = mix(a, b, 1.0); }\n  ```\n";
        app.run_op(kanban_core::ops::Op::WriteDoc { title: "Written".into(), text: Some(md.into()) }).unwrap();
        let _ = app.update(Message::Docs(docs::Msg::Open("Written".into())));
        shot(&mut app, "written");
        let _ = app.update(Message::Docs(docs::Msg::Editor(docs::editor::Msg::Raw(1))));
        shot(&mut app, "written-raw");
        // What links lead to, with the pointer on them: in a table, and in text.
        if "written-link".contains(only.as_str()) {
            let hover = |app: &App, name: &str, at: iced::Point| {
                let mut ui = ui(app);
                ui.point_at(at);
                let _ = ui.simulate([iced::Event::Mouse(iced::mouse::Event::CursorMoved { position: at })]);
                assert!(ui.snapshot(&crate::theme::app_theme()).unwrap().matches_image(dir.join(format!("{name}.png"))).unwrap());
            };
            let _ = app.update(Message::Docs(docs::Msg::Editor(docs::editor::Msg::Raw(1))));
            resize(&mut app, 900.0, 640.0);
            app.docs.list_open = true;
            hover(&app, "written-link-table", iced::Point::new(715.0, 256.0));
            app.run_op(kanban_core::ops::Op::WriteDoc { title: "Links".into(), text: Some("See [[Trip guide]] and [the notes](file:///C:/Work/game/docs/notes.md) here\n".into()) }).unwrap();
            let _ = app.update(Message::Docs(docs::Msg::Open("Links".into())));
            app.docs.list_open = true;
            let b = ui(&app).find(iced::widget::Id::new("doc-block-0")).unwrap().bounds();
            hover(&app, "written-link-page", iced::Point::new(b.x + 50.0, b.y + 12.0));
            hover(&app, "written-link-file", iced::Point::new(b.x + 145.0, b.y + 12.0));
            let _ = app.update(Message::Docs(docs::Msg::Open("Written".into())));
        }
        let _ = app.update(Message::Docs(docs::Msg::Editor(docs::editor::Msg::Cell(1, Some(kanban_core::parts::Cell { line: 3, col: 1, cols: 4 })))));
        shot(&mut app, "written-cell");
        for name in ["Engine - Render", "Engine - Sound"] {
            app.run_op(kanban_core::ops::Op::WriteDoc { title: name.into(), text: Some("# Top\n\nA shadow here\n\n## Part\n\n### Small\n".into()) }).unwrap();
        }
        let _ = app.update(Message::Docs(docs::Msg::Open("Engine - Render".into())));
        app.docs.list_open = true;
        shot(&mut app, "written-groups");
        for name in ["Art - Trees", "Art - Water"] {
            app.run_op(kanban_core::ops::Op::WriteDoc { title: name.into(), text: Some("x".into()) }).unwrap();
        }
        let _ = app.update(Message::Docs(docs::Msg::Shut("Art".into())));
        for (name, icon, color) in [("Art - ", "palette", "pink"), ("Engine - ", "cog", "cyan"), ("Engine - Render", "sun", "yellow"), ("Trip guide", "plane", "green")] {
            let look = kanban_core::model::DocLook { icon: Some(format!("builtin:{icon}")), color: Some(color.into()) };
            app.run_op(kanban_core::ops::Op::SetDocLook { name: name.into(), look }).unwrap();
        }
        shot(&mut app, "written-folders");
        let _ = app.update(Message::Docs(docs::Msg::NameFolder("Art".into())));
        shot(&mut app, "written-folders-name");
        app.docs.naming = None;
        let _ = app.update(Message::Menu(menus::Msg::Toggle(menus::MenuId::Context(menus::Target::Move("Engine - Render".into())))));
        shot(&mut app, "written-folders-menu");
        app.menu = None;
        let _ = app.update(Message::Drag(crate::app::drag::Event::Press(crate::app::drag::Item::Page { id: "Engine - Sound".into() })));
        for x in [90.0, 130.0] {
            let _ = app.update(Message::Pointer(iced::Point::new(x, 300.0)));
            let _ = app.update(Message::Drag(crate::app::drag::Event::Move(iced::Point::new(x, 300.0))));
        }
        let _ = app.update(Message::Drag(crate::app::drag::Event::HoverFolder(Some("Art".into()))));
        shot(&mut app, "written-folders-drag");
        let _ = app.update(Message::Drag(crate::app::drag::Event::Cancel));
        let _ = app.update(Message::OpenPicker(crate::app::PickTarget::Doc("Engine - Render".into())));
        shot(&mut app, "written-folders-pick");
        let _ = app.update(Message::CloseModal);
        let _ = app.update(Message::Docs(docs::Msg::Find("shadow".into())));
        app.docs.hits = kanban_core::ops::docs::search(&app.ctx.as_ref().unwrap().docs_dir, "shadow").unwrap();
        shot(&mut app, "written-search");
        app.docs.look_for(String::new());
        let _ = app.update(Message::Docs(docs::Msg::List(false)));
        // A long table, and what an AI changed in it.
        let rows: String = (1..=14).map(|i| format!("| {i} | {} | {} ms | {} |\n", if i % 3 == 0 { "Shadow pass" } else { "Sky and fog" }, i * 37 % 50, if i > 9 { "Open" } else { "Done" })).collect();
        let long = format!("| ID | Work | Time | State |\n|---|---|--:|---|\n{rows}");
        app.run_op(kanban_core::ops::Op::WriteDoc { title: "Work log".into(), text: Some(long.clone()) }).unwrap();
        let _ = app.update(Message::Docs(docs::Msg::Open("Work log".into())));
        shot(&mut app, "gaps-table");
        let key = ("Work log\nID|Work|Time|State".to_string(), 0, 0);
        let _ = app.update(Message::Docs(docs::Msg::TableSort(key.clone(), 2)));
        let _ = app.update(Message::Docs(docs::Msg::TableFind(key, "shadow".into())));
        shot(&mut app, "gaps-table-found");
        let ai = kanban_core::store::Store::open(app.store.data_dir().to_path_buf(), Author::Claude).unwrap();
        ai.sign_as("codex-mcp-client");
        let id = app.current.clone().unwrap();
        ai.execute(&id, kanban_core::ops::Op::WriteDoc { title: "Work log".into(), text: Some(long.replace("| 12 | Shadow pass | 44 ms | Open |", "| 12 | Shadow pass | 31 ms | Done |") + "| 15 | Water | 3 ms | Open |\n") }).unwrap();
        let _ = app.update(Message::Disk(vec![crate::app::watch::DiskEvent::Board(id.clone())]));
        let _ = app.update(Message::Activity(activity_panel::Msg::Toggle));
        let entry = app.log.last().unwrap().id.clone();
        let _ = app.update(Message::Activity(activity_panel::Msg::Look(entry)));
        std::thread::sleep(std::time::Duration::from_millis(600));
        shot(&mut app, "gaps-activity");
        let _ = app.update(Message::Activity(activity_panel::Msg::Toggle));
        std::thread::sleep(std::time::Duration::from_millis(600));
        let _ = app.update(Message::Tab(BoardTab::Board));
        let last = board(&app).columns.len() - 1;
        let many: Vec<String> = (0..23).map(|i| add_card(&mut app, last, &format!("Finished {i}"))).collect();
        let _ = app.update(Message::Menu(menus::Msg::Toggle(menus::MenuId::Column(board(&app).columns[last].id.clone()))));
        shot(&mut app, "gaps-done");
        app.menu = None;
        let patch = kanban_core::ops::CardPatch { description: Some("Fixed in 1a2b3c4, told in [[Work log]] and https://example.com/a. Run `cargo test` on `src/main.rs`.".into()), ..Default::default() };
        let text = "- [[Trip guide]] first".to_string();
        app.prefs.projects.insert(id, std::path::PathBuf::from("C:\\Work\\game"));
        app.run_op(kanban_core::ops::Op::UpdateCard { card_id: many[22].clone(), patch }).unwrap();
        app.run_op(kanban_core::ops::Op::AddComment { card_id: many[22].clone(), comment: Comment { id: "c1".into(), author: Author::User, text, at: jiff::Timestamp::now(), who: None } }).unwrap();
        let _ = app.update(Message::OpenCard(many[22].clone()));
        shot(&mut app, "gaps-card");
        let _ = app.update(Message::CloseModal);
        app.run_op(kanban_core::ops::Op::Batch { ops: many.into_iter().map(|card_id| kanban_core::ops::Op::RemoveCard { card_id }).collect() }).unwrap();
        let board_id = app.current.clone().unwrap();
        let folder = std::path::PathBuf::from("C:\\Work\\game");
        let _ = app.update(Message::Branches(crate::app::branches::Msg::Chosen(board_id, Some(folder.clone()))));
        let _ = app.update(Message::Tab(BoardTab::Branches));
        let b = |name: &str, current, folder: bool, apart| crate::git::Branch { name: name.into(), current, commit: "1a2b3c4".into(), subject: "Draw the shadows once for both eyes".into(), when: 1_798_000_000, folder: folder.then(|| "C:\\Work\\game".into()), apart, loose: folder.then_some(2) };
        let repo = crate::git::Repo { main: "main".into(), branches: vec![b("feature/shadows", true, true, Some((3, 1))), b("main", false, false, Some((0, 0))), b("old", false, false, Some((0, 9)))], ..Default::default() };
        let _ = app.update(Message::Branches(crate::app::branches::Msg::Read(folder, Ok(repo))));
        let card = app.ctx.as_ref().unwrap().board.columns[0].cards[0].id.clone();
        let patch = kanban_core::ops::CardPatch { links: Some(vec!["branch:feature/shadows".into(), "commit:1a2b3c4".into()]), ..Default::default() };
        app.run_op(kanban_core::ops::Op::UpdateCard { card_id: card.clone(), patch }).unwrap();
        shot(&mut app, "branches");
        {
            use crate::{app::branches::Msg, git::{Commit, File, Look, What}};
            let what = What::Branch("feature/shadows".into());
            let f = |path: &str, lines| File { path: path.into(), lines };
            let commits = ["Draw the shadows once for both eyes", "Move the pass"].map(|s| Commit { hash: "1a2b3c4".into(), when: 1_798_000_000, who: "Kim".into(), subject: s.into() }).into();
            let look = Look { commits, files: vec![f("src/render/shadow.rs", Some((12, 3))), f("art/sun.png", None)], loose: vec![f("notes.txt", Some((1, 0)))], ..Look::default() };
            let _ = app.update(Message::Branches(Msg::Look(what.clone())));
            let _ = app.update(Message::Branches(Msg::Looked("C:\\Work\\game".into(), what.clone(), Ok(look))));
            let _ = app.update(Message::Branches(Msg::File(false, "src/render/shadow.rs".into())));
            let _ = app.update(Message::Branches(Msg::Patch(what, (false, "src/render/shadow.rs".into()), Ok("@@ -1,4 +1,4 @@ fn draw()\n     // Both eyes\n-    let n = twice(\"old\");\n-    draw(Pass::Two, 2);\n+    let n = once(\"new\");\n+    draw(Pass::One, 1);\n     end();".into()))));
            shot(&mut app, "branches-open");
            let _ = app.update(Message::Tab(BoardTab::Board));
            shot(&mut app, "branches-board");
            let _ = app.update(Message::OpenCard(card));
            shot(&mut app, "branches-card");
            let _ = app.update(Message::CloseModal);
        }
        let _ = app.update(Message::Tab(BoardTab::Docs));
        // Links, the cards behind them, a photo and a video, and both shown large.
        let id = board(&app).columns.iter().find_map(|c| c.cards.first()).unwrap().id.clone();
        let patch = kanban_core::ops::CardPatch { links: Some(vec!["Trip guide".into()]), ..Default::default() };
        app.run_op(kanban_core::ops::Op::UpdateCard { card_id: id.clone(), patch }).unwrap();
        let text = format!("See [[Trip guide]] and [x](card:{id}), or https://www.seat61.com/trains first.\n\n![[coast.jpg]]\n\n![[harbour.mp4]]\n");
        app.run_op(kanban_core::ops::Op::WriteDoc { title: "Links".into(), text: Some(text) }).unwrap();
        let photo = image::RgbImage::from_fn(800, 300, |x, y| image::Rgb([(x / 4) as u8, (y / 2) as u8, 170]));
        photo.save(files.join("coast.jpg")).unwrap();
        app.refresh_docs();
        let _ = app.update(Message::Docs(docs::Msg::Open("Links".into())));
        let _ = app.update(Message::Docs(docs::Msg::Loaded(files.join("coast.jpg"), crate::media::load(&files.join("coast.jpg")))));
        let first = iced::widget::image::Handle::from_rgba(960, 540, (0..960 * 540).flat_map(|i| [40, (i / 960 / 3) as u8, (i % 960 / 5) as u8, 255]).collect::<Vec<u8>>());
        let _ = app.update(Message::Docs(docs::Msg::Loaded(files.join("harbour.mp4"), crate::media::Loaded::Film(first, Some(std::time::Duration::from_secs(95))))));
        shot(&mut app, "page-links");
        for (file, name) in [("coast.jpg", "large-photo"), ("harbour.mp4", "large-video")] {
            let _ = app.update(Message::Docs(docs::Msg::OpenFile(file.into())));
            shot(&mut app, name);
        }
        let _ = app.update(Message::Docs(docs::Msg::CloseLarge));
        let _ = app.update(Message::Docs(docs::Msg::Open("Trip guide".into())));
        shot(&mut app, "page-linked");
        let _ = app.update(edit(0, Action::Edit(E::Insert('['))));
        let _ = app.update(edit(0, Action::Edit(E::Insert('['))));
        shot(&mut app, "page-mention");
        app.menu = None;
        let _ = app.update(Message::Tab(BoardTab::Board));
        app.prefs.text_size = 15;
        app.apply_look();
        shot(&mut app, "large-board");
        let _ = app.update(Message::OpenPrefs);
        shot(&mut app, "large-prefs");
        app.modal = Modal::None;
        app.prefs.text_size = 13;
        app.apply_look();
        // Panels: folded, open over the board, moved, and a new board being named.
        crate::app::tests::new_board(&mut app);
        let _ = app.update(Message::Activity(activity_panel::Msg::Toggle));
        for right in [false, true] {
            (app.prefs.boards_panel.right, app.prefs.activity_panel.right) = (right, right);
            shot(&mut app, if right { "panels-right" } else { "panels-left" });
        }
        (app.prefs.boards_panel.folded, app.prefs.activity_panel.folded) = (true, true);
        shot(&mut app, "strips");
        let _ = app.update(Message::Panel(Msg::Open(Which::Activity)));
        shot(&mut app, "peek-activity");
        let _ = app.update(Message::Panel(Msg::Open(Which::Boards)));
        shot(&mut app, "peek-boards");
        let first = crate::prefs::Prefs::default();
        (app.prefs.boards_panel, app.prefs.activity_panel) = (first.boards_panel, first.activity_panel);
        let _ = app.update(Message::Activity(activity_panel::Msg::Toggle));
        let _ = app.update(Message::AddBoard);
        shot(&mut app, "new-board");
        let _ = app.update(Message::EditChanged("Empty".into()));
        let _ = app.update(Message::Start(crate::app::start::Msg::Choose(kanban_core::presets::Template::Empty)));
        let _ = app.update(Message::CommitEdit);
        shot(&mut app, "no-columns");
        let _ = app.update(Message::Tab(BoardTab::Archive));
        shot(&mut app, "no-archive");
        let _ = app.update(Message::Tab(BoardTab::Docs));
        shot(&mut app, "no-page");
        for (id, _) in app.boards.clone() {
            let _ = app.update(Message::DeleteBoard(id));
        }
        shot(&mut app, "no-board");
        let _ = app.update(Message::Start(crate::app::start::Msg::Open));
        shot(&mut app, "no-board-open");
        let _ = app.update(Message::Start(crate::app::start::Msg::Point(kanban_core::presets::Template::Week)));
        shot(&mut app, "no-board-week");
    }
}
