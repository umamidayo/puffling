//! Starting, stopping and the commands.
use crate::program::{Program, code_in, command};
use std::time::{Duration, Instant};

fn said(o: &std::process::Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr))
}

#[test]
fn it_starts_prints_a_link_and_stops_cleanly() {
    let d = tempfile::tempdir().unwrap();
    let p = Program::start(d.path());
    assert_eq!(p.code.as_ref().unwrap().len(), 64);
    // The first backup is made right away.
    let begun = Instant::now();
    while !std::fs::read_dir(d.path().join("backups")).is_ok_and(|mut f| f.any(|f| f.unwrap().path().extension().unwrap() == "db")) {
        assert!(begun.elapsed() < Duration::from_secs(10));
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(p.stop());
}

#[test]
fn a_second_one_on_the_folder_stops() {
    let d = tempfile::tempdir().unwrap();
    let mut first = Program::start(d.path());
    let second = command(d.path(), &["--port", "0"]);
    assert!(!second.status.success() && said(&second).contains("already running"));
    // After a hard stop the folder is free again.
    first.kill();
    assert!(Program::start(d.path()).stop());
}

#[test]
fn a_folder_it_cant_use_is_named() {
    let d = tempfile::tempdir().unwrap();
    let file = d.path().join("in the way");
    std::fs::write(&file, "").unwrap();
    let o = command(&file, &["--port", "0"]);
    assert!(!o.status.success() && said(&o).contains("in the way"), "{}", said(&o));
}

#[test]
fn commands_work_while_it_runs_and_need_a_server() {
    let d = tempfile::tempdir().unwrap();
    let _p = Program::start(d.path());
    let link = command(d.path(), &["owner-link"]);
    assert_eq!(code_in(&said(&link)).unwrap().len(), 64);
    assert!(command(d.path(), &["moved-to", "https://new.example"]).status.success());
    assert!(command(d.path(), &["moved-to", "--clear"]).status.success());
    assert!(!command(d.path(), &["moved-to", "new.example"]).status.success());
    // A mistyped folder doesn't become a new server.
    let wrong = d.path().join("wrong");
    assert!(!command(&wrong, &["owner-link"]).status.success() && !wrong.exists());
    assert!(said(&command(d.path(), &["help"])).contains("moved-to"));
}
