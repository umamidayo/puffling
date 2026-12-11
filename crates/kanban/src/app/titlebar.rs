//! The app's own title bar and window resize edges (the window has no Windows decorations).
use super::Message;
use crate::icons;
use crate::theme::{self, MIDNIGHT, SEMIBOLD, SOFT};
use iced::widget::{Space, button, column, container, mouse_area, row, text};
use iced::{Alignment, Element, Fill, Task, mouse, window};

pub use iced::window::Direction;

pub const HEIGHT: f32 = 34.0;
/// Width of the invisible resize zones along the window border.
const EDGE: f32 = 5.0;

#[derive(Debug, Clone, Copy)]
pub enum Msg {
    Drag,
    ToggleMaximize,
    Minimize,
    Close,
    Resize(Direction),
    /// The window was resized: ask whether it is maximized now.
    Resized,
    Maximized(bool),
}

/// The window command for a message; `Maximized` is state and handled by the app.
pub fn task(msg: Msg) -> Task<Message> {
    match msg {
        Msg::Drag => window::latest().and_then(window::drag),
        Msg::ToggleMaximize => window::latest().and_then(window::toggle_maximize),
        Msg::Minimize => window::latest().and_then(|id| window::minimize(id, true)),
        Msg::Close => iced::exit(),
        Msg::Resize(d) => window::latest().and_then(move |id| window::drag_resize(id, d)),
        Msg::Resized => window::latest().and_then(window::is_maximized).map(|m| Message::Window(Msg::Maximized(m))),
        Msg::Maximized(_) => Task::none(),
    }
}

fn win(m: Msg) -> Message {
    Message::Window(m)
}

fn control<'a>(icon: &'a str, msg: Msg, close: bool) -> Element<'a, Message> {
    button(container(icons::ui(icon, 14.0, SOFT)).center_x(46).center_y(HEIGHT))
        .padding(0)
        .style(theme::window_button(close))
        .on_press(win(msg))
        .into()
}

pub fn view<'a>(maximized: bool) -> Element<'a, Message> {
    let title = row![icons::ui("kanban", 15.0, MIDNIGHT.accent), text("Kanban").size(12).font(SEMIBOLD).color(SOFT)]
        .spacing(8)
        .align_y(Alignment::Center);
    let grip = mouse_area(container(title).padding([0, 12]).width(Fill).height(HEIGHT).align_y(Alignment::Center))
        .on_press(win(Msg::Drag))
        .on_double_click(win(Msg::ToggleMaximize));
    let bar = row![
        grip,
        control("minus", Msg::Minimize, false),
        control(if maximized { "copy" } else { "square" }, Msg::ToggleMaximize, false),
        control("x", Msg::Close, true),
    ];
    container(bar).width(Fill).height(HEIGHT).style(theme::sidebar).into()
}

fn zone<'a>(d: Direction, cursor: mouse::Interaction, w: impl Into<iced::Length>, h: impl Into<iced::Length>) -> Element<'a, Message> {
    mouse_area(Space::new().width(w).height(h)).on_press(win(Msg::Resize(d))).interaction(cursor).into()
}

/// Invisible resize zones on the window border, laid over everything else.
pub fn edges<'a>() -> Element<'a, Message> {
    use mouse::Interaction::{ResizingDiagonallyDown as Down, ResizingDiagonallyUp as Up, ResizingHorizontally as H, ResizingVertically as V};
    column![
        row![zone(Direction::NorthWest, Down, EDGE, EDGE), zone(Direction::North, V, Fill, EDGE), zone(Direction::NorthEast, Up, EDGE, EDGE)],
        row![zone(Direction::West, H, EDGE, Fill), Space::new().width(Fill).height(Fill), zone(Direction::East, H, EDGE, Fill)].height(Fill),
        row![zone(Direction::SouthWest, Up, EDGE, EDGE), zone(Direction::South, V, Fill, EDGE), zone(Direction::SouthEast, Down, EDGE, EDGE)],
    ]
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::Message;
    use crate::app::tests::test_app;

    #[test]
    fn window_controls_issue_tasks() {
        let (_d, mut app) = test_app();
        for m in [Msg::Drag, Msg::Minimize, Msg::ToggleMaximize, Msg::Close, Msg::Resize(Direction::East), Msg::Resized] {
            assert!(app.update(Message::Window(m)).units() > 0, "{m:?}");
        }
    }

    #[test]
    fn maximized_state_tracks_window() {
        let (_d, mut app) = test_app();
        assert!(!app.maximized);
        let _ = app.update(Message::Window(Msg::Maximized(true)));
        assert!(app.maximized);
        let _ = app.view();
        let _ = app.update(Message::Window(Msg::Maximized(false)));
        assert!(!app.maximized);
        let _ = app.view();
    }
}
