//! How the window's size shapes the layout (tests included: every control stays reachable).
use super::{App, Editing, activity_panel, sidebar};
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

    /// The sidebar doesn't fit: it hides behind a menu button and slides over the board.
    pub fn narrow(&self) -> bool {
        Self::under(self.size.width, 860.0)
    }

    /// The sidebar covers the board. Naming a new board needs it too.
    pub fn drawer(&self) -> bool {
        self.narrow() && (self.sidebar_open || matches!(self.editing, Editing::BoardName { .. }))
    }

    /// The activity panel covers the board instead of taking space from it.
    pub fn activity_over(&self) -> bool {
        Self::under(self.size.width, 1100.0)
    }

    /// Width left for the board, its top bar and the docs.
    pub fn main_width(&self) -> f32 {
        let side = if self.narrow() { 0.0 } else { sidebar::WIDTH };
        let panel = if self.activity_open && !self.activity_over() { activity_panel::WIDTH } else { 0.0 };
        self.size.width - side - panel
    }

    /// Docs show the page list above the page instead of beside it.
    pub fn docs_stacked(&self) -> bool {
        Self::under(self.main_width(), 700.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::tests::{add_card, board, test_app};
    use crate::app::{BoardTab, Message, Modal, activity_panel, docs, menus, preferences, titlebar};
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

    #[test]
    fn narrow_window_hides_the_sidebar_behind_a_button() {
        let (_d, mut app) = test_app();
        assert!(ui(&app).find("BOARDS").is_ok() && whole(&app, "menu").is_none());
        resize(&mut app, 620.0, 520.0);
        assert!(ui(&app).find("BOARDS").is_err());
        let mut sim = ui(&app);
        sim.click(Id::new("menu")).unwrap();
        let sent: Vec<_> = sim.into_messages().collect();
        for m in sent {
            let _ = app.update(m);
        }
        assert!(ui(&app).find("BOARDS").is_ok());
        // Picking a board closes it; so does making the window wide again.
        let id = app.current.clone().unwrap();
        app.select_board(id);
        assert!(!app.drawer());
        let _ = app.update(Message::Sidebar(true));
        resize(&mut app, 1280.0, 800.0);
        resize(&mut app, 620.0, 520.0);
        assert!(!app.drawer());
        let _ = app.update(Message::Sidebar(true));
        let _ = app.update(Message::Key(crate::app::keys::Action::Escape));
        assert!(!app.drawer());
        // A new board is named in the sidebar.
        let _ = app.update(Message::AddBoard);
        assert!(app.drawer());
        let _ = app.update(Message::CommitEdit);
        assert!(!app.drawer());
    }

    #[test]
    fn activity_covers_the_board_when_space_is_short() {
        let (_d, mut app) = test_app();
        app.activity_open = true;
        assert_eq!(app.main_width(), DEFAULT.width - sidebar::WIDTH - activity_panel::WIDTH);
        resize(&mut app, 620.0, 520.0);
        assert_eq!(app.main_width(), 620.0);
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

    /// Pictures of the main screens at several sizes: `FIT_DIR=… cargo test -p kanban gallery -- --ignored`.
    #[test]
    #[ignore = "writes pictures for a person to look at"]
    fn gallery() {
        let dir = std::path::PathBuf::from(std::env::var_os("FIT_DIR").expect("set FIT_DIR"));
        let (_d, mut app) = test_app();
        app.prefs.animations = false;
        app.anims.enabled = false;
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
            for (w, h) in [(1280.0, 800.0), (900.0, 640.0), (620.0, 520.0), (480.0, 400.0)] {
                resize(app, w, h);
                app.toasts.items.clear();
                let pic = ui(app).snapshot(&crate::theme::app_theme()).unwrap();
                assert!(pic.matches_image(dir.join(format!("{name}-{w}.png"))).unwrap());
            }
        };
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
        let items = [("Compare three airlines", true), ("Ask Sam about the dates", true), ("Book the seats", false)].map(|(t, done)| ChecklistItem { text: t.into(), done });
        let patch = kanban_core::ops::CardPatch {
            description: Some("Leave on a weekday if it saves more than 50 euros.\nNo stops longer than three hours.".into()),
            due: Some(Some(jiff::civil::date(2027, 3, 4))),
            checklist: Some(items.to_vec()),
            ..Default::default()
        };
        app.run_op(kanban_core::ops::Op::UpdateCard { card_id: first.clone(), patch }).unwrap();
        for (author, text) in [(Author::Claude, "The morning flight is the cheapest:\n```\nLX 1234  08:15\n```"), (Author::User, "Take it.")] {
            let comment = Comment { id: kanban_core::ids::new_id(), author, text: text.into(), at: jiff::Timestamp::now() };
            app.run_op(kanban_core::ops::Op::AddComment { card_id: first.clone(), comment }).unwrap();
        }
        app.open_card(first);
        shot(&mut app, "card");
        for d in crate::app::details::Detail::ALL {
            let _ = app.update(Message::Menu(menus::Msg::Toggle(menus::MenuId::Detail(d))));
            shot(&mut app, &format!("detail-{d:?}"));
            app.menu = None;
        }
        let _ = app.update(Message::Card(crate::app::card_editor::Msg::Start(crate::app::card_editor::Piece::Comment)));
        shot(&mut app, "card-typing");
        app.modal = Modal::None;
        let col = board(&app).columns[1].id.clone();
        let _ = app.update(Message::StartEdit(crate::app::Editing::NewCard { column_id: col, value: "A new card".into(), lane: None }));
        shot(&mut app, "new-card");
        let _ = app.update(Message::StartEdit(crate::app::Editing::NewColumn { value: String::new() }));
        shot(&mut app, "new-column");
        app.editing = Default::default();
        for m in [Message::OpenSettings, Message::OpenConnect, Message::OpenPrefs] {
            let name = format!("{m:?}");
            let _ = app.update(m);
            shot(&mut app, &name);
            app.modal = Modal::None;
        }
        let _ = app.update(Message::OpenPrefs);
        let _ = app.update(Message::Prefs(preferences::Msg::Tab(preferences::Tab::Sounds)));
        shot(&mut app, "sounds");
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
        let _ = app.update(Message::Tab(BoardTab::Board));
        app.prefs.text_size = 15;
        app.apply_look();
        shot(&mut app, "large-board");
        let _ = app.update(Message::OpenPrefs);
        shot(&mut app, "large-prefs");
        app.modal = Modal::None;
        app.prefs.text_size = 13;
        app.apply_look();
        resize(&mut app, 620.0, 520.0);
        let _ = app.update(Message::Sidebar(true));
        let pic = ui(&app).snapshot(&crate::theme::app_theme()).unwrap();
        assert!(pic.matches_image(dir.join("drawer-620.png")).unwrap());
    }
}
