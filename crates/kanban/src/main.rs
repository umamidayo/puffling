// Release builds are GUI programs (no console window). `kanban mcp` still talks over the pipes Claude gives it.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod code;
mod color;
mod icons;
mod mcp;
mod media;
mod paths;
mod prefs;
mod setup;
mod sound;
mod theme;
mod widgets;
mod winnotify;

use iced::Font;

fn main() -> iced::Result {
    match std::env::args().nth(1).as_deref() {
        None if setup::is_installer() => setup::run(false),
        Some("uninstall") => setup::run(true),
        // How the installer is made: `kanban make-installer <file>`, with a release build.
        Some("make-installer") => {
            let made = std::env::args().nth(2).ok_or("which file?".to_string()).and_then(|f| setup::make_installer(f.as_ref()));
            if let Err(e) = made {
                eprintln!("{e}");
                std::process::exit(1)
            }
            Ok(())
        }
        None => iced::application(app::App::boot, app::App::update, app::App::view)
            .title("Puffling")
            .theme(|_: &app::App| theme::app_theme())
            .default_font(Font::with_name("Segoe UI"))
            .subscription(app::App::subscription)
            .window(iced::window::Settings { size: app::fit::DEFAULT, min_size: Some(app::fit::MIN), decorations: false, exit_on_close_request: false, ..Default::default() })
            .run(),
        Some("mcp") => mcp::run(),
        Some(other) => {
            eprintln!("unknown argument {other:?}\nusage: kanban [mcp]");
            std::process::exit(2)
        }
    }
}
