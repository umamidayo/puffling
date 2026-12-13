//! Puts a team's changes to their boards in order, keeps them, and passes them on.
mod backup;
mod boards;
mod db;
mod desk;
mod net;
mod people;
#[cfg(test)]
mod test_app;
#[cfg(test)]
mod test_net;

use db::{Error, no};
use jiff::Timestamp;
use std::fs::{File, TryLockError};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;
use tokio::sync::oneshot;
use tokio::time::timeout;

const HELP: &str = "\
puffling-server [--folder <folder>] [--port <port>]
    Run the server. Everything is kept in the folder (./puffling-data); the port is 8484.
    PUFFLING_FOLDER and PUFFLING_PORT do the same.
puffling-server owner-link
    Make a new link for the owner, also while the server runs.
puffling-server moved-to <address>
    Tell everyone's Puffling where the server is now; moved-to --clear takes it back.
puffling-server check <backup>
    See whether a backup is whole, and what's in it. It isn't changed.
puffling-server restore <backup>
    Go back to a backup, while the server is stopped.";

struct Settings {
    folder: PathBuf,
    port: u16,
    rest: Vec<String>,
}

fn settings(mut args: impl Iterator<Item = String>, env: impl Fn(&str) -> Option<String>) -> Result<Settings, Error> {
    let mut folder = env("PUFFLING_FOLDER").unwrap_or("puffling-data".into());
    let mut port = env("PUFFLING_PORT").unwrap_or("8484".into());
    let mut rest = Vec::new();
    while let Some(a) = args.next() {
        let mut value = || args.next().ok_or_else(|| Error::No(format!("{a} needs a value")));
        match a.as_str() {
            "--folder" => folder = value()?,
            "--port" => port = value()?,
            _ => rest.push(a),
        }
    }
    let Ok(port) = port.parse() else { return no("the port is a number up to 65535") };
    Ok(Settings { folder: folder.into(), port, rest })
}

fn main() -> ExitCode {
    // The usual message could quote from a board.
    std::panic::set_hook(Box::new(|p| eprintln!("a mistake in the program, at {}", p.location().map(ToString::to_string).unwrap_or_default())));
    let done = settings(std::env::args().skip(1), |k| std::env::var(k).ok()).and_then(|s| {
        match s.rest.iter().map(String::as_str).collect::<Vec<_>>()[..] {
            [] => run(&s.folder, s.port),
            ["owner-link"] => {
                print_link(&people::owner_link(&mut existing(&s.folder)?, Timestamp::now())?);
                Ok(())
            }
            ["moved-to", "--clear"] => db::set_meta(&existing(&s.folder)?, "moved_to", None),
            ["moved-to", to] if to.starts_with("https://") || to.starts_with("http://") => {
                db::set_meta(&existing(&s.folder)?, "moved_to", Some(to))?;
                println!("From now on, every Puffling that connects here is sent to {to}");
                Ok(())
            }
            ["moved-to", _] => no("the address starts with https://"),
            ["check", file] => backup::check(Path::new(file)).map(|said| println!("{said}")),
            ["restore", file] => {
                let _lock = alone(&s.folder)?;
                println!("{}", backup::restore(&s.folder, Path::new(file), Timestamp::now())?);
                Ok(())
            }
            _ => {
                println!("{HELP}");
                Ok(())
            }
        }
    });
    if let Err(e) = done {
        eprintln!("{e}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

/// For commands: a wrong folder must not become a new, empty server.
fn existing(folder: &Path) -> Result<rusqlite::Connection, Error> {
    if !folder.join("puffling.db").exists() {
        return no(&format!("there's no server in {}; give its folder with --folder", folder.display()));
    }
    db::open(folder)
}

fn print_link(code: &str) {
    println!("The owner joins with this link, once. Put your server's address in place of the first part:\n  https://your-server/join/{code}");
}

/// Held as long as the folder is in use.
fn alone(folder: &Path) -> Result<File, Error> {
    let lock = std::fs::create_dir_all(folder)
        .and_then(|()| File::create(folder.join("puffling.lock")))
        .map_err(|e| Error::No(format!("the server can't write to its folder {}: {e}", folder.display())))?;
    match lock.try_lock() {
        Ok(()) => Ok(lock),
        Err(TryLockError::WouldBlock) => no("a server is already running on this folder"),
        Err(TryLockError::Error(e)) => Err(e.into()),
    }
}

fn run(folder: &Path, port: u16) -> Result<(), Error> {
    let _lock = alone(folder)?;
    let mut db = db::open(folder)?;
    if people::owner(&db)?.is_none() {
        print_link(&people::owner_link(&mut db, Timestamp::now())?);
    }
    if let Some(to) = db::meta(&db, "moved_to")? {
        println!("This server sends everyone to {to}. If this is the new one: puffling-server moved-to --clear");
    }
    drop(db);
    tokio::runtime::Builder::new_multi_thread().enable_all().build()?.block_on(async {
        let listener = tokio::net::TcpListener::bind(("0.0.0.0", port)).await?;
        let desk = desk::start(folder)?;
        let stop = stopped()?;
        println!("Running on port {}, with everything in {}", listener.local_addr()?.port(), folder.display());
        println!("It speaks plain http: put a web server with https in front before using it over the internet.");
        tokio::select! {
            end = net::serve(listener, desk.clone()) => end?,
            () = backup::every_day(folder.into(), desk.clone()) => {}
            () = stop => {}
        }
        println!("Stopping");
        let (done, wait) = oneshot::channel();
        let _ = timeout(Duration::from_secs(20), async { desk.send(desk::Letter::Stop { done }).await && wait.await.is_ok() }).await;
        Ok(())
    })
}

/// Ends when someone wants the server to stop. It listens for that from the call on.
fn stopped() -> std::io::Result<impl Future<Output = ()>> {
    #[cfg(unix)]
    let (mut a, mut b) = {
        use tokio::signal::unix::{SignalKind, signal};
        (signal(SignalKind::interrupt())?, signal(SignalKind::terminate())?)
    };
    #[cfg(windows)]
    let (mut a, mut b, mut c) = {
        use tokio::signal::windows::{ctrl_break, ctrl_c, ctrl_close};
        (ctrl_c()?, ctrl_break()?, ctrl_close()?)
    };
    Ok(async move {
        #[cfg(unix)]
        tokio::select! { _ = a.recv() => {}, _ = b.recv() => {} }
        #[cfg(windows)]
        tokio::select! { _ = a.recv() => {}, _ = b.recv() => {}, _ = c.recv() => {} }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_come_from_words_then_the_environment() {
        let read = |args: &[&str]| settings(args.iter().map(ToString::to_string), |k| (k == "PUFFLING_PORT").then(|| "9000".into()));
        let s = read(&["--folder", "x", "check", "y"]).unwrap();
        assert_eq!((s.folder, s.port, s.rest), ("x".into(), 9000, vec!["check".to_string(), "y".into()]));
        assert_eq!(read(&["--port", "1"]).unwrap().port, 1);
        assert!(read(&["--port", "many"]).is_err() && read(&["--folder"]).is_err());
    }
}
