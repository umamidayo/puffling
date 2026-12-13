//! The color half of the picker: ready and recent colors, and your own color (square, hue bar, code) behind a plus.
//! Choices apply at once; dragging shows live and saves when the mouse is let go.
use crate::app::Message;
use crate::color::{hsv_to_rgb, parse_hex, rgb_to_hsv, to_hex};
use crate::theme::{self, tok, resolve, ts};
use super::controls::{action, heading, round_in, well};
use iced::widget::canvas::{self, Fill, Frame, Geometry, Gradient, Path, Stroke, gradient};
use iced::widget::{Space, button, column, container, row, text, text_input};
use iced::{Alignment, Color, Element, Fill as FillLen, Point, Rectangle, Renderer, Size, Theme, mouse};
use kanban_core::model::PALETTE;

#[derive(Debug, Clone)]
pub struct State {
    pub hue: f32,
    pub sat: f32,
    pub val: f32,
    pub hex_input: String,
    /// Set when a palette swatch was picked: the color is stored by name.
    pub palette: Option<&'static str>,
    /// The square, hue bar and code are showing.
    pub own: bool,
    /// What is saved now.
    pub saved: Option<String>,
}

#[derive(Debug, Clone)]
pub enum Msg {
    Palette(&'static str),
    Recent(String),
    /// Saturation and brightness, 0..1 each, from the square.
    SvDrag(f32, f32),
    Hue(f32),
    Hex(String),
    /// The mouse was let go in the square or hue bar, or Enter pressed in the code.
    Commit,
    Own,
    Clear,
}

fn rgb_of(c: Color) -> [u8; 3] {
    [c.r, c.g, c.b].map(|x| (x * 255.0).round() as u8)
}

impl State {
    pub fn new(current: Option<&str>) -> State {
        let palette = current.and_then(|c| PALETTE.iter().find(|p| **p == c).copied());
        let rgb = match (palette, current.and_then(parse_hex)) {
            (Some(p), _) => rgb_of(resolve(p)),
            (None, Some(rgb)) => rgb,
            _ => rgb_of(tok().accent),
        };
        let (hue, sat, val) = rgb_to_hsv(rgb);
        State { hue, sat, val, hex_input: to_hex(rgb), palette, own: palette.is_none() && current.is_some(), saved: current.map(str::to_string) }
    }

    /// The color to store, or `None` while the hex text isn't a color.
    pub fn value(&self) -> Option<String> {
        match self.palette {
            Some(p) => Some(p.to_string()),
            None => parse_hex(&self.hex_input).map(to_hex),
        }
    }

    fn set_hsv(&mut self) {
        self.palette = None;
        self.hex_input = to_hex(hsv_to_rgb(self.hue, self.sat, self.val));
    }

    fn set_rgb(&mut self, rgb: [u8; 3]) {
        (self.hue, self.sat, self.val) = rgb_to_hsv(rgb);
    }

    /// Handles the in-dialog messages; saving belongs to the app.
    pub fn update(&mut self, msg: Msg) {
        match msg {
            Msg::Palette(p) => {
                self.set_rgb(rgb_of(resolve(p)));
                self.hex_input = to_hex(rgb_of(resolve(p)));
                self.palette = Some(p);
            }
            Msg::Recent(hex) | Msg::Hex(hex) => {
                self.palette = None;
                if let Some(rgb) = parse_hex(&hex) {
                    self.set_rgb(rgb);
                }
                self.hex_input = hex;
            }
            Msg::SvDrag(s, v) => {
                (self.sat, self.val) = (s.clamp(0.0, 1.0), v.clamp(0.0, 1.0));
                self.set_hsv();
            }
            Msg::Hue(h) => {
                self.hue = h.clamp(0.0, 360.0);
                self.set_hsv();
            }
            Msg::Own => self.own = !self.own,
            Msg::Commit | Msg::Clear => {}
        }
    }
}

fn msg(m: Msg) -> Message {
    Message::Color(m)
}

fn swatch(c: Color, on: bool, m: Msg) -> Element<'static, Message> {
    button(Space::new().width(26).height(26)).padding(0).style(theme::swatch(c, on)).on_press(msg(m)).into()
}

/// `clearable`: offer "No color" (cards), or the theme's own color (the accent).
pub fn view<'a>(s: &'a State, recent: &'a [String], clearable: Option<&'a str>) -> Element<'a, Message> {
    let saved = s.saved.as_deref();
    let mut ready = row![].spacing(9);
    for p in PALETTE {
        ready = ready.push(swatch(resolve(p), saved == Some(p), Msg::Palette(p)));
    }
    let mut body = column![heading("Color"), ready.wrap().vertical_spacing(9)].spacing(10);
    let mut own = row![round_in(if s.own { "minus" } else { "plus" }, tok().text, 28.0, Some(msg(Msg::Own)))].spacing(9).align_y(Alignment::Center);
    for hex in recent {
        own = own.push(swatch(resolve(hex), saved == Some(hex), Msg::Recent(hex.clone())));
    }
    body = body.push(heading("Your own")).push(own.wrap().vertical_spacing(9));
    if s.own {
        body = body.push(canvas(SvSquare { hue: s.hue, sat: s.sat, val: s.val }).width(FillLen).height(140));
        body = body.push(canvas(HueStrip { hue: s.hue }).width(FillLen).height(14));
        let preview = s.value().map_or(tok().muted, |v| resolve(&v));
        let code = well(text_input("#rrggbb", &s.hex_input).on_input(|v| msg(Msg::Hex(v))).on_submit(msg(Msg::Commit)).size(ts(13.0)).padding([8, 12]).style(theme::text_input_style), s.value().is_none());
        let mut hex_row = row![container(Space::new().width(30).height(30)).style(theme::fill(preview, 10.0)), code].spacing(10).align_y(Alignment::Center);
        if s.value().is_none() {
            hex_row = hex_row.push(text("Not a color").size(ts(12.0)).color(resolve("red")));
        }
        body = body.push(hex_row);
    }
    if let Some(none) = clearable {
        body = body.push(action("ban", none).on_press_maybe(saved.is_some().then(|| msg(Msg::Clear))));
    }
    body.width(262).into()
}

fn canvas<P: canvas::Program<Message>>(p: P) -> canvas::Canvas<P, Message> {
    iced::widget::canvas(p)
}

/// Drag inside a canvas: reports positions (0..1 of the bounds) while the button is held.
fn drag_update(dragging: &mut bool, event: &iced::Event, bounds: Rectangle, cursor: mouse::Cursor, to_msg: impl Fn(f32, f32) -> Msg) -> Option<canvas::Action<Message>> {
    let at = |p: Point| msg(to_msg(((p.x - bounds.x) / bounds.width).clamp(0.0, 1.0), ((p.y - bounds.y) / bounds.height).clamp(0.0, 1.0)));
    match event {
        iced::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
            let p = cursor.position_over(bounds)?;
            *dragging = true;
            Some(canvas::Action::publish(at(p)).and_capture())
        }
        iced::Event::Mouse(mouse::Event::CursorMoved { position }) if *dragging => Some(canvas::Action::publish(at(*position)).and_capture()),
        iced::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) if *dragging => {
            *dragging = false;
            Some(canvas::Action::publish(msg(Msg::Commit)).and_capture())
        }
        _ => None,
    }
}

fn hue_color(h: f32) -> Color {
    let [r, g, b] = hsv_to_rgb(h, 1.0, 1.0);
    Color::from_rgb8(r, g, b)
}

fn ring(frame: &mut Frame, at: Point) {
    frame.stroke(&Path::circle(at, 7.0), Stroke::default().with_color(Color::from_rgba(0.0, 0.0, 0.0, 0.5)).with_width(3.0));
    frame.stroke(&Path::circle(at, 6.0), Stroke::default().with_color(Color::WHITE).with_width(2.0));
}

struct SvSquare {
    hue: f32,
    sat: f32,
    val: f32,
}

impl canvas::Program<Message> for SvSquare {
    type State = bool;

    fn update(&self, dragging: &mut bool, event: &iced::Event, bounds: Rectangle, cursor: mouse::Cursor) -> Option<canvas::Action<Message>> {
        drag_update(dragging, event, bounds, cursor, |x, y| Msg::SvDrag(x, 1.0 - y))
    }

    fn draw(&self, _: &bool, renderer: &Renderer, _: &Theme, bounds: Rectangle, _: mouse::Cursor) -> Vec<Geometry> {
        let mut frame = Frame::new(renderer, bounds.size());
        let Size { width: w, height: h } = bounds.size();
        let across = gradient::Linear::new(Point::ORIGIN, Point::new(w, 0.0)).add_stop(0.0, Color::WHITE).add_stop(1.0, hue_color(self.hue));
        frame.fill_rectangle(Point::ORIGIN, bounds.size(), Fill::from(Gradient::Linear(across)));
        let down = gradient::Linear::new(Point::ORIGIN, Point::new(0.0, h)).add_stop(0.0, Color::TRANSPARENT).add_stop(1.0, Color::BLACK);
        frame.fill_rectangle(Point::ORIGIN, bounds.size(), Fill::from(Gradient::Linear(down)));
        ring(&mut frame, Point::new(self.sat * w, (1.0 - self.val) * h));
        vec![frame.into_geometry()]
    }

    fn mouse_interaction(&self, _: &bool, bounds: Rectangle, cursor: mouse::Cursor) -> mouse::Interaction {
        if cursor.is_over(bounds) { mouse::Interaction::Crosshair } else { mouse::Interaction::default() }
    }
}

struct HueStrip {
    hue: f32,
}

impl canvas::Program<Message> for HueStrip {
    type State = bool;

    fn update(&self, dragging: &mut bool, event: &iced::Event, bounds: Rectangle, cursor: mouse::Cursor) -> Option<canvas::Action<Message>> {
        drag_update(dragging, event, bounds, cursor, |x, _| Msg::Hue(x * 360.0))
    }

    fn draw(&self, _: &bool, renderer: &Renderer, _: &Theme, bounds: Rectangle, _: mouse::Cursor) -> Vec<Geometry> {
        let mut frame = Frame::new(renderer, bounds.size());
        let w = bounds.width;
        let mut g = gradient::Linear::new(Point::ORIGIN, Point::new(w, 0.0));
        for i in 0..=6 {
            g = g.add_stop(i as f32 / 6.0, hue_color(i as f32 * 60.0));
        }
        frame.fill(&Path::rounded_rectangle(Point::ORIGIN, bounds.size(), 7.0.into()), Fill::from(Gradient::Linear(g)));
        ring(&mut frame, Point::new(self.hue / 360.0 * w, bounds.height / 2.0));
        vec![frame.into_geometry()]
    }

    fn mouse_interaction(&self, _: &bool, bounds: Rectangle, cursor: mouse::Cursor) -> mouse::Interaction {
        if cursor.is_over(bounds) { mouse::Interaction::Pointer } else { mouse::Interaction::default() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::tests::{add_card, board, test_app};
    use crate::app::{Message, Modal, PickTarget};

    fn col(app: &crate::app::App) -> String {
        board(app).columns[0].id.clone()
    }

    #[test]
    fn value_follows_inputs() {
        let mut s = State::new(Some("violet"));
        assert_eq!(s.value().as_deref(), Some("violet"));
        s.update(Msg::Hex("#102030".into()));
        assert_eq!(s.value().as_deref(), Some("#102030"));
        s.update(Msg::Hex("#12".into()));
        assert_eq!(s.value(), None);
        s.update(Msg::Hue(0.0));
        s.update(Msg::SvDrag(1.0, 1.0));
        assert_eq!(s.value().as_deref(), Some("#ff0000"));
        assert_eq!(s.hex_input, "#ff0000");
    }

    fn open(app: &mut crate::app::App) {
        let id = col(app);
        let _ = app.update(Message::OpenPicker(PickTarget::Column(id)));
    }
    fn send(app: &mut crate::app::App, m: Msg) {
        let _ = app.update(Message::Color(m));
    }

    #[test]
    fn invalid_hex_saves_nothing() {
        let (_d, mut app) = test_app();
        let before = board(&app).columns[0].color.clone();
        let toasts = app.toasts.items.len();
        open(&mut app);
        send(&mut app, Msg::Hex("#12".into()));
        send(&mut app, Msg::Commit);
        assert_eq!(board(&app).columns[0].color, before);
        assert_eq!(app.toasts.items.len(), toasts);
        assert!(matches!(app.modal, Modal::Picker { .. }));
    }

    #[test]
    fn a_ready_color_applies_at_once_by_name() {
        let (_d, mut app) = test_app();
        open(&mut app);
        send(&mut app, Msg::Palette("pink"));
        assert_eq!(board(&app).columns[0].color, "pink");
        assert!(matches!(app.modal, Modal::Picker { .. }), "stays open for the icon");
        let n = app.toasts.items.len();
        send(&mut app, Msg::Palette("pink"));
        assert_eq!(app.toasts.items.len(), n, "the same color again changes nothing");
    }

    #[test]
    fn dragging_shows_live_and_saves_once() {
        let (_d, mut app) = test_app();
        open(&mut app);
        let (id, entries) = (app.current.clone().unwrap(), app.log.len());
        let saved = |app: &crate::app::App| app.store.load_board(&id).unwrap().board.columns[0].color.clone();
        let before = saved(&app);
        send(&mut app, Msg::Hue(0.0));
        for x in [0.2, 0.6, 1.0] {
            send(&mut app, Msg::SvDrag(x, 1.0));
        }
        assert_eq!(board(&app).columns[0].color, "#ff0000", "shown live");
        assert_eq!(saved(&app), before);
        send(&mut app, Msg::Commit);
        assert_eq!(saved(&app), "#ff0000");
        assert_eq!(app.log.len(), entries + 1);
        assert_eq!(app.prefs.recent_colors, ["#ff0000"]);
    }

    #[test]
    fn closing_mid_drag_puts_the_color_back() {
        let (_d, mut app) = test_app();
        let before = board(&app).columns[0].color.clone();
        open(&mut app);
        send(&mut app, Msg::SvDrag(1.0, 1.0));
        let _ = app.update(Message::Key(crate::app::keys::Action::Escape));
        assert_eq!(board(&app).columns[0].color, before);
    }

    #[test]
    fn custom_hex_is_remembered() {
        let (d, mut app) = test_app();
        open(&mut app);
        send(&mut app, Msg::Hex("ABCDEF".into()));
        send(&mut app, Msg::Commit);
        assert_eq!(board(&app).columns[0].color, "#abcdef");
        assert_eq!(app.prefs.recent_colors[0], "#abcdef");
        assert_eq!(crate::prefs::Prefs::load(d.path()).recent_colors[0], "#abcdef");
    }

    #[test]
    fn more_from_card_editor_returns_to_draft() {
        let (_d, mut app) = test_app();
        let id = add_card(&mut app, 0, "a");
        app.open_card(id.clone());
        let _ = app.update(Message::Card(crate::app::card_editor::Msg::Title("T2".into())));
        let _ = app.update(Message::OpenPicker(PickTarget::Card(id)));
        let _ = app.view();
        send(&mut app, Msg::Hex("#112233".into()));
        send(&mut app, Msg::Commit);
        let _ = app.update(Message::Key(crate::app::keys::Action::Escape));
        let Modal::CardEditor(s) = &app.modal else { panic!("back in the editor") };
        assert_eq!(s.draft.color.as_deref(), Some("#112233"));
        assert_eq!(s.draft.title, "T2");
        assert_eq!(board(&app).columns[0].cards[0].color, None, "not saved until Save");
    }
}
