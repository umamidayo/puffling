// Release builds are GUI programs (no console window). `kanban mcp` still talks over the pipes Claude gives it.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod code;
mod color;
mod icons;
mod mcp;
#[allow(dead_code)] // wired up in the next commit
mod media;
mod paths;
mod prefs;
mod theme;
mod widgets;

use iced::Font;

fn main() -> iced::Result {
    match std::env::args().nth(1).as_deref() {
        None => iced::application(app::App::boot, app::App::update, app::App::view)
            .title("Kanban")
            .theme(|_: &app::App| theme::app_theme())
            .default_font(Font::with_name("Segoe UI"))
            .subscription(app::App::subscription)
            .window_size((1280.0, 800.0))
            .decorations(false)
            .run(),
        Some("mcp") => mcp::run(),
        Some(other) => {
            eprintln!("unknown argument {other:?}\nusage: kanban [mcp]");
            std::process::exit(2)
        }
    }
}
