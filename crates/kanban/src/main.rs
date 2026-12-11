mod app;
mod color;
mod icons;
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
        Some("mcp") => {
            eprintln!("MCP server arrives in stage 3");
            std::process::exit(2)
        }
        Some(other) => {
            eprintln!("unknown argument {other:?}\nusage: kanban [mcp]");
            std::process::exit(2)
        }
    }
}
