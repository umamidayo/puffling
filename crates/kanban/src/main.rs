// Release builds are GUI programs (no console window). `kanban mcp` still talks over the pipes Claude gives it.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod autostart;
mod cloud;
mod code;
mod color;
mod git;
mod icons;
mod linked;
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

fn window(hidden: bool) -> iced::Result {
    iced::daemon(move || app::App::boot(hidden), app::App::update, app::App::view_of)
        .title("Puffling")
        .theme(|_: &app::App, _| theme::app_theme())
        .default_font(Font::with_name("Segoe UI"))
        .subscription(app::App::subscription)
        .run()
}

fn main() -> iced::Result {
    match std::env::args().nth(1).as_deref() {
        None if setup::is_installer() => setup::run(setup::Start::Ask),
        // How the app starts the installer of a new version.
        Some("update") if setup::is_installer() => setup::run(setup::Start::Update),
        Some("uninstall") => setup::run(setup::Start::Remove),
        // How the installer is made: `kanban make-installer <file>`, with a release build.
        Some("make-installer") => {
            let made = std::env::args().nth(2).ok_or("which file?".to_string()).and_then(|f| setup::make_installer(f.as_ref()));
            if let Err(e) = made {
                eprintln!("{e}");
                std::process::exit(1)
            }
            Ok(())
        }
        // `tray`: how Windows starts it, without its window if it has an icon beside the clock.
        how @ (None | Some("tray")) => {
            let tray = prefs::Prefs::load(&paths::prefs_dir()).tray;
            if tray && app::tray::wake(how.is_none()) {
                return Ok(());
            }
            window(tray && how.is_some())
        }
        Some("mcp") => mcp::run(),
        Some(other) => {
            eprintln!("unknown argument {other:?}\nusage: kanban [mcp]");
            std::process::exit(2)
        }
    }
}
