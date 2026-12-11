//! The GUI and `kanban mcp` write the same files. Two real processes must never lose a write.
use kanban_core::activity;
use kanban_core::model::{Author, Card};
use kanban_core::ops::Op;
use kanban_core::presets::Preset;
use kanban_core::store::Store;
use std::process::Command;

const PER_CHILD: usize = 50;

#[test]
fn two_processes_never_lose_writes() {
    let d = tempfile::tempdir().unwrap();
    let s = Store::open(d.path().into(), Author::User).unwrap();
    let b = s.create_board("Race", Preset::Simple).unwrap();
    let children: Vec<_> = ["c1", "c2"]
        .iter()
        .map(|tag| {
            Command::new(std::env::current_exe().unwrap())
                .args(["child_writer", "--exact", "--ignored", "--nocapture", "--test-threads=1"])
                .env("KANBAN_TEST_DIR", d.path())
                .env("KANBAN_TEST_BOARD", &b)
                .env("KANBAN_TEST_TAG", tag)
                .spawn()
                .unwrap()
        })
        .collect();
    for mut c in children {
        assert!(c.wait().unwrap().success());
    }
    let ctx = s.load_board(&b).unwrap();
    let titles: Vec<_> = ctx.board.columns[0].cards.iter().map(|c| c.title.clone()).collect();
    assert_eq!(titles.len(), 2 * PER_CHILD);
    assert_eq!(titles.iter().filter(|t| t.starts_with("c1-")).count(), PER_CHILD);
    assert_eq!(activity::read(&s.board_dir(&b).join("activity.jsonl")).unwrap().len(), 2 * PER_CHILD);
}

#[test]
#[ignore = "run only as a child of two_processes_never_lose_writes"]
fn child_writer() {
    let (Ok(dir), Ok(board), Ok(tag)) =
        (std::env::var("KANBAN_TEST_DIR"), std::env::var("KANBAN_TEST_BOARD"), std::env::var("KANBAN_TEST_TAG"))
    else {
        return;
    };
    let s = Store::open(dir.into(), Author::Claude).unwrap();
    let col = s.load_board(&board).unwrap().board.columns[0].id.clone();
    for i in 0..PER_CHILD {
        let card = Card::new(&format!("{tag}-{i}"), jiff::Timestamp::now());
        s.execute(&board, Op::AddCard { column_id: col.clone(), index: 0, card }).unwrap();
    }
}
