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

    /// The top bar's buttons show only their icons.
    pub fn compact_tools(&self) -> bool {
        Self::under(self.main_width(), 1250.0)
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
    use crate::app::{BoardTab, Message, Modal, activity_panel, context_menu, docs, preferences, titlebar};
    use iced::{Font, Point, Rectangle, widget::Id};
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

    const TOOLS: [&str; 6] = ["tool-lanes", "tool-layout", "tool-filter", "tool-search", "tool-activity", "tool-settings"];

    #[test]
    fn top_bar_stays_whole_at_every_size() {
        let (_d, mut app) = test_app();
        for name in ["Trip", "A board with quite a long name for a narrow window"] {
            let id = app.current.clone().unwrap();
            let _ = app.update(Message::StartEdit(Editing::BoardName { board_id: id, value: name.into() }));
            let _ = app.update(Message::CommitEdit);
            for w in [480.0, 859.0, 1000.0, 1280.0] {
                resize(&mut app, w, 600.0);
                for searching in ["", "x"] {
                    let _ = app.update(Message::SearchChanged(searching.into()));
                    let mut ui = ui(&app);
                    let mut seen: Vec<Rectangle> = Vec::new();
                    for id in TOOLS.into_iter().chain(["tabs"]) {
                        let b = visible(&mut ui, id).unwrap_or_else(|| panic!("{id} is cut off at {w} ({name})"));
                        assert!(b.height < 45.0, "{id} is squashed at {w}: {b:?}");
                        assert!(seen.iter().all(|s| s.intersection(&b).is_none()), "{id} overlaps at {w}");
                        seen.push(b);
                    }
                }
            }
        }
    }

    #[test]
    fn top_bar_is_one_line_at_the_default_size() {
        let (_d, app) = test_app();
        let (tabs, settings) = (whole(&app, "tabs").unwrap(), whole(&app, "tool-settings").unwrap());
        assert!((tabs.center_y() - settings.center_y()).abs() < 4.0, "{tabs:?} {settings:?}");
        assert!(settings.x + settings.width > DEFAULT.width - 40.0, "tools stay on the right: {settings:?}");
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
    fn context_menu_stays_inside_the_window() {
        let size = Size::new(620.0, 520.0);
        assert_eq!(context_menu::place(Point::new(10.0, 20.0), 5, size), Point::new(10.0, 20.0));
        let p = context_menu::place(Point::new(610.0, 515.0), 5, size);
        assert!(p.x + context_menu::WIDTH <= 620.0 && p.y + context_menu::height(5) <= 520.0, "{p:?}");
        assert_eq!(context_menu::place(Point::new(50.0, 50.0), 99, size).y, 0.0);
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
        let mut card = String::new();
        for (c, t) in [(0, "Book the flights"), (0, "Renew passport before March"), (1, "Compare hotels near the station"), (2, "Pick dates")] {
            card = add_card(&mut app, c, t);
        }
        let shot = |app: &mut App, name: &str| {
            for (w, h) in [(1280.0, 800.0), (900.0, 640.0), (620.0, 520.0), (480.0, 400.0)] {
                resize(app, w, h);
                app.toasts.items.clear();
                let pic = ui(app).snapshot(&crate::theme::app_theme()).unwrap();
                assert!(pic.matches_image(dir.join(format!("{name}-{w}.png"))).unwrap());
            }
        };
        shot(&mut app, "board");
        app.filter_open = true;
        shot(&mut app, "filter");
        app.filter_open = false;
        app.layout_open = true;
        shot(&mut app, "layout");
        app.layout_open = false;
        let _ = app.update(Message::Activity(activity_panel::Msg::Toggle));
        std::thread::sleep(std::time::Duration::from_millis(600));
        shot(&mut app, "activity");
        let _ = app.update(Message::Activity(activity_panel::Msg::Toggle));
        std::thread::sleep(std::time::Duration::from_millis(600));
        app.open_card(card.clone());
        shot(&mut app, "card");
        app.modal = Modal::None;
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
        let _ = app.update(Message::OpenIconPicker(crate::app::IconTarget::Board(app.current.clone().unwrap())));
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
