//! Films the app for the README: the real app, off screen, with a pretend mouse.
//! `bash docs/readme/film.sh` runs it and makes the GIFs.
use super::tests::{add_card, board};
use super::{App, Message, drag, watch};
use kanban_core::presets::Template;
use iced::advanced::renderer::{Headless, Style};
use iced::advanced::clipboard;
use iced::{Event, Font, Pixels, Point, Renderer, Size, mouse, window};
use iced_test::Simulator;
use iced_test::runtime::{UserInterface, user_interface::Cache};
use kanban_core::model::{Author, Card, ChecklistItem};
use kanban_core::ops::{CardPatch, Op};
use std::io::Write;
use std::time::{Duration, Instant};

const SIZE: Size = Size::new(1160.0, 600.0);
const SCALE: f32 = 1.2;
const FRAME: Duration = Duration::from_millis(33);

struct Film {
    app: App,
    renderer: Renderer,
    cache: Cache,
    cursor: Point,
    down: bool,
    start: Instant,
    ticked: Instant,
    frames: std::io::BufWriter<std::fs::File>,
    /// When each frame was taken, and the mouse.
    log: std::fs::File,
}

impl Film {
    fn new(app: App, name: &str) -> Film {
        let dir = std::path::PathBuf::from(std::env::var_os("FILM_DIR").expect("set FILM_DIR"));
        let renderer = iced::futures::executor::block_on(<Renderer as Headless>::new(Font::with_name("Segoe UI"), Pixels(16.0), None)).unwrap();
        let now = Instant::now();
        let file = |ext: &str| std::fs::File::create(dir.join(format!("{name}.{ext}"))).unwrap();
        let mut f = Film { app, renderer, cache: Cache::default(), cursor: Point::new(600.0, 500.0), down: false, start: now, ticked: now, frames: std::io::BufWriter::new(file("raw")), log: file("log") };
        // The first frames load fonts and pictures.
        for _ in 0..5 {
            f.step(vec![]);
        }
        f.start = Instant::now();
        f
    }

    /// Handles `events`, and draws.
    fn step(&mut self, mut events: Vec<Event>) -> Vec<u8> {
        let theme = crate::theme::app_theme();
        events.push(Event::Window(window::Event::RedrawRequested(Instant::now())));
        let (cursor, mut messages) = (mouse::Cursor::Available(self.cursor), Vec::new());
        let mut ui = UserInterface::build(self.app.view(), SIZE, std::mem::take(&mut self.cache), &mut self.renderer);
        let _ = ui.update(&events, cursor, &mut self.renderer, &mut clipboard::Null, &mut messages);
        ui.draw(&mut self.renderer, &theme, &Style { text_color: crate::theme::tok().text }, cursor);
        self.cache = ui.into_cache();
        // What the app's subscriptions would send.
        for e in &events {
            match e {
                Event::Mouse(mouse::Event::CursorMoved { position }) if !self.app.drag.is_idle() => messages.push(Message::CursorMoved(*position)),
                Event::Mouse(mouse::Event::ButtonReleased(_)) if !self.app.drag.is_idle() => messages.push(Message::Drag(drag::Event::Release)),
                _ => {}
            }
        }
        if self.ticked.elapsed() > Duration::from_millis(500) {
            self.ticked = Instant::now();
            messages.push(Message::Tick(self.ticked));
        }
        messages.push(Message::Frame);
        for m in messages {
            let _ = self.app.update(m);
        }
        let size = Size::new((SIZE.width * SCALE) as u32, (SIZE.height * SCALE) as u32);
        self.renderer.screenshot(size, SCALE, crate::theme::tok().bg)
    }

    fn shoot(&mut self, events: Vec<Event>) {
        let at = Instant::now();
        let picture = self.step(events);
        self.frames.write_all(&picture).unwrap();
        writeln!(self.log, "{} {} {} {}", (at - self.start).as_millis(), self.cursor.x * SCALE, self.cursor.y * SCALE, u8::from(self.down)).unwrap();
        std::thread::sleep(FRAME.saturating_sub(at.elapsed()));
    }

    fn wait(&mut self, ms: u64) {
        let from = Instant::now();
        while from.elapsed() < Duration::from_millis(ms) {
            self.shoot(vec![]);
        }
    }

    fn go(&mut self, to: Point, ms: u64) {
        let (from, began) = (self.cursor, Instant::now());
        loop {
            let t = (began.elapsed().as_secs_f32() * 1000.0 / ms as f32).min(1.0);
            let s = t * t * (3.0 - 2.0 * t);
            self.cursor = from + (to - from) * s;
            self.shoot(vec![Event::Mouse(mouse::Event::CursorMoved { position: self.cursor })]);
            if t >= 1.0 {
                return;
            }
        }
    }

    fn press(&mut self) {
        self.down = true;
        self.shoot(vec![Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))]);
    }

    fn release(&mut self) {
        self.down = false;
        self.shoot(vec![Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))]);
    }

    fn click(&mut self) {
        self.press();
        self.wait(70);
        self.release();
    }

    /// Where `text` is now.
    fn find(&self, text: &'static str) -> Point {
        let mut ui = Simulator::with_size(iced::Settings { default_font: Font::with_name("Segoe UI"), ..Default::default() }, SIZE, self.app.view());
        ui.find(text).unwrap_or_else(|e| panic!("{text}: {e}")).bounds().center()
    }
}

/// A made-up board.
fn party() -> (tempfile::TempDir, App) {
    let d = tempfile::tempdir().unwrap();
    let mut app = App::open(d.path().to_path_buf(), d.path().to_path_buf()).0;
    app.make_board("Reading list", Template::Simple).unwrap();
    app.make_board("Garden party", Template::Simple).unwrap();
    app.apply_look();
    app.size = SIZE;
    for (n, (col, title, kind)) in [(0, "Pick a date", 0), (0, "Send the invitations", 1), (0, "Hang up the lights", 4), (1, "Plan the menu", 3), (2, "Borrow extra chairs", 1)].into_iter().enumerate() {
        let id = add_card(&mut app, col, title);
        let s = board(&app).settings.clone();
        let mut patch = CardPatch { priority: Some(s.priorities.get(n % 3).map(|e| e.id.clone())), card_type: Some(s.types.get(kind).map(|e| e.id.clone())), ..Default::default() };
        if title == "Plan the menu" {
            patch.description = Some("Something for everyone, and cake.".into());
            patch.checklist = Some([("Ask about allergies", true), ("Choose a cake", false), ("Buy lemonade", false)].map(|(t, done)| ChecklistItem { text: t.into(), done }).to_vec());
        }
        app.run_op(Op::UpdateCard { card_id: id, patch }).unwrap();
    }
    app.toasts.items.clear();
    (d, app)
}

#[test]
#[ignore = "films the app for the README"]
fn drag_cards() {
    let (_d, app) = party();
    let mut f = Film::new(app, "drag");
    f.wait(500);
    for (card, beside) in [("Pick a date", "Borrow extra chairs"), ("Send the invitations", "Plan the menu")] {
        let (from, to) = (f.find(card), f.find(beside));
        f.go(from, 600);
        f.wait(120);
        f.press();
        f.go(to + iced::Vector::new(10.0, 34.0), 800);
        f.wait(260);
        f.release();
        f.wait(1000);
    }
    f.go(Point::new(600.0, 500.0), 500);
    f.wait(700);
}

#[test]
#[ignore = "films the app for the README"]
fn open_a_card() {
    let (_d, app) = party();
    let mut f = Film::new(app, "card");
    f.wait(400);
    let card = f.find("Plan the menu");
    f.go(card, 600);
    f.click();
    f.wait(900);
    let list = f.find("Checklist");
    // The circles of the second and third item.
    for y in [88.0, 127.0] {
        f.go(list + iced::Vector::new(-53.0, y), 500);
        f.click();
        f.wait(700);
    }
    f.wait(900);
}

#[test]
#[ignore = "films the app for the README"]
fn an_ai_helps() {
    let (d, app) = party();
    let mut f = Film::new(app, "ai");
    let id = f.app.current.clone().unwrap();
    let ai = kanban_core::store::Store::open(d.path().to_path_buf(), Author::Claude).unwrap();
    let cols: Vec<String> = board(&f.app).columns.iter().map(|c| c.id.clone()).collect();
    let lights = board(&f.app).columns[0].cards[2].id.clone();
    let add = |title: &str, index| Op::AddCard { column_id: cols[0].clone(), index, card: Card::new(title, jiff::Timestamp::now()) };
    f.wait(700);
    for op in [add("Make a playlist", 3), add("Check the weather", 4), Op::MoveCard { card_id: lights, to_column: cols[1].clone(), to_index: 1 }] {
        ai.execute(&id, op).unwrap();
        let _ = f.app.update(Message::Disk(vec![watch::DiskEvent::Board(id.clone())]));
        f.wait(1100);
    }
    f.wait(1500);
}
