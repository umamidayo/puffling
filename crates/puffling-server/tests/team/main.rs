//! A team on real connections to the built program, through cuts, kills, restores and moves.
mod lines;
mod program;
mod running;
#[path = "../../src/test_app.rs"]
mod test_app;
#[path = "../../src/test_net.rs"]
mod test_net;

use futures_util::StreamExt;
use jiff::Timestamp;
use kanban_core::cloud::What;
use kanban_core::sync::referee::Answer;
use kanban_core::model::{Author, Board, Card, Column, Comment};
use kanban_core::ops::{BoardCtx, CardPatch, Op};
use kanban_core::sync::wire::{Ask, FromServer, ToServer};
use program::{Program, command};
use std::collections::BTreeSet;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU16, AtomicUsize, Ordering::Relaxed};
use std::time::Duration;
use test_app::App;
use test_net::Pal;
use tokio::time::{sleep, timeout};

fn board() -> BoardCtx {
    let columns = ["todo", "done"].map(|id| Column { id: id.into(), name: id.into(), color: "blue".into(), icon: None, wip_limit: None, cards: vec![] });
    let board = Board { id: "b".into(), name: "Plans".into(), icon: None, color: None, settings: Default::default(), layout: Default::default(), looks: Default::default(), columns: columns.into() };
    BoardCtx { board, archive: vec![], docs_dir: Default::default() }
}

fn card(title: &str) -> Op {
    Op::AddCard { column_id: "todo".into(), index: 0, card: Card::new(title, Timestamp::now()) }
}

/// The first is the owner, and all have the board `b`.
async fn team(p: &Program, names: &[&str]) -> Vec<Pal> {
    let mut robin = Pal::join(p.port, p.code.as_ref().unwrap(), names[0]).await;
    robin.share(board()).await;
    let mut all = vec![];
    for name in &names[1..] {
        let code = robin.invite().await;
        all.push(Pal::join(p.port, &code, name).await);
    }
    all.insert(0, robin);
    all
}

async fn make(pal: &mut Pal, op: Op) {
    let m = pal.app.make("b", op).unwrap();
    pal.send(&m).await;
    assert!(pal.until(|a| a.waiting() == 0).await);
}

/// Reads what others did until this one has change `seq`.
async fn reach(pal: &mut Pal, seq: u64) {
    assert!(pal.until(|a| a.boards["b"].mirror.seq >= seq).await);
}

/// What's on the disk is what the server has.
fn files_fit(app: &App) {
    let space = &app.boards["b"].mirror.confirmed;
    let disk = app.store(Author::User).load_board("b").unwrap();
    assert_eq!((&disk.board, &disk.archive), (&space.ctx.board, &space.ctx.archive));
    let docs = kanban_core::ops::docs::list_docs(&disk.docs_dir).unwrap();
    assert_eq!(docs.len(), space.shelf.pages.len());
    for d in docs {
        assert_eq!(std::fs::read_to_string(disk.docs_dir.join(format!("{d}.md"))).unwrap(), space.shelf.pages[&d]);
    }
}

fn alike(a: &App, b: &App) {
    let (a, b) = (&a.boards["b"].mirror, &b.boards["b"].mirror);
    assert_eq!((a.seq, a.confirmed.checksum()), (b.seq, b.confirmed.checksum()));
}

/// Anything of a board, also things others may just have deleted.
fn something(app: &mut App, random: &mut impl FnMut(usize) -> usize) -> Option<ToServer> {
    // An AI in another program, on the same folder.
    if random(20) == 0 {
        return Some(app.make_by(&app.store(Author::Claude), "b", card("from an AI")).unwrap());
    }
    let shown = &app.boards["b"].mirror.shown.ctx.board;
    let cards: Vec<String> = shown.columns.iter().flat_map(|c| &c.cards).map(|c| c.id.clone()).collect();
    let word = format!("w{}", random(1000));
    let id = cards.get(random(cards.len().max(1))).cloned();
    let op = match (random(9), id) {
        (0 | 1, _) | (_, None) => card(&word),
        (2 | 3, Some(card_id)) => Op::UpdateCard { card_id, patch: CardPatch { title: Some(word), ..Default::default() } },
        (4, Some(card_id)) => Op::MoveCard { card_id, to_column: ["todo", "done"][random(2)].into(), to_index: 0 },
        (5, Some(card_id)) => Op::RemoveCard { card_id },
        (6, Some(card_id)) => {
            let comment = Comment { id: kanban_core::ids::new_id(), author: Author::User, text: word, at: Timestamp::now(), who: None };
            Op::AddComment { card_id, comment }
        }
        (7, _) => Op::WriteDoc { title: format!("Page {}", random(4)), text: Some(format!("{word}\n\nsame\n")) },
        _ => {
            let id = app.mine(random(1 + app.made()))?;
            return app.undo("b", &id).ok();
        }
    };
    app.make("b", op).ok()
}

#[tokio::test(flavor = "multi_thread")]
async fn three_people_through_a_bad_network() {
    const EACH: usize = 300;
    let d = tempfile::tempdir().unwrap();
    let mut p = Program::start(d.path());
    let pals = team(&p, &["Robin", "Sam", "Kim"]).await;
    let (port, total) = (Arc::new(AtomicU16::new(p.port)), Arc::new(AtomicUsize::new(0)));
    let mut tasks = Vec::new();
    for (n, pal) in pals.into_iter().enumerate() {
        let (port, total) = (port.clone(), total.clone());
        tasks.push(tokio::spawn(async move {
            let mut state = 0x9e37_79b9_7f4a_7c15_u64.wrapping_mul(n as u64 + 1);
            let mut random = move |below: usize| {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                (state % below as u64) as usize
            };
            let (mut line, mut app) = (Some(pal), None);
            let mut made = 0;
            loop {
                let Some(pal) = &mut line else {
                    // Work goes on without a connection.
                    let mut offline: App = app.take().unwrap();
                    if random(5) == 0 {
                        offline.restart();
                    }
                    if made < EACH && something(&mut offline, &mut random).is_some() {
                        (made, _) = (made + 1, total.fetch_add(1, Relaxed));
                    }
                    match Pal::again(port.load(Relaxed), offline).await {
                        Ok(pal) => line = Some(pal),
                        Err(back) => {
                            app = Some(back);
                            sleep(Duration::from_millis(20)).await;
                        }
                    }
                    continue;
                };
                let mut whole = true;
                if made < EACH && let Some(m) = something(&mut pal.app, &mut random) {
                    (made, _) = (made + 1, total.fetch_add(1, Relaxed));
                    whole = pal.send(&m).await;
                } else if made == EACH && pal.app.waiting() == 0 {
                    return line.take().unwrap();
                }
                while whole && let Ok(message) = timeout(Duration::from_millis(5), pal.ws.next()).await {
                    whole = pal.take(message).await;
                }
                if !whole || made < EACH && random(40) == 0 {
                    app = line.take().map(|p| p.app);
                }
            }
        }));
    }
    for kill in 1..=5 {
        while total.load(Relaxed) < kill * EACH / 2 {
            sleep(Duration::from_millis(5)).await;
        }
        p.kill();
        p = Program::start(d.path());
        port.store(p.port, Relaxed);
    }
    let mut done = Vec::new();
    for t in tasks {
        let app = t.await.unwrap().app;
        assert_eq!(app.differed, 0);
        // Everyone is told about each of their changes exactly once. Saves of a page that waited can be one change.
        let told: BTreeSet<&String> = app.answered.iter().map(|(id, _)| id).collect();
        assert_eq!((told.len(), app.sent.len()), (app.answered.len(), EACH));
        for (id, page) in &app.sent {
            assert!(told.contains(id) || *page, "{id}");
        }
        let refused = app.answered.iter().filter(|(_, a)| matches!(a, Answer::Refused(_))).count();
        let said = app.store(Author::User).notices().unwrap();
        let said = said.iter().filter(|n| matches!(n.what, What::Refused { .. })).count();
        assert!(said <= refused && (said > 0 || refused < 5), "{said} of {refused}");
        done.push(app);
    }
    let mut seen = Vec::new();
    for app in done {
        seen.push(Pal::again(p.port, app).await.ok().unwrap().app);
    }
    alike(&seen[0], &seen[1]);
    alike(&seen[0], &seen[2]);
    seen.iter().for_each(files_fit);
    assert!(seen[0].boards["b"].mirror.seq > 500);
    assert!(p.stop());
}

fn backup_in(folder: &Path) -> std::path::PathBuf {
    let files = std::fs::read_dir(folder.join("backups")).unwrap().map(|f| f.unwrap().path());
    files.filter(|f| f.extension().unwrap() == "db").max().unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn yesterdays_backup() {
    let d = tempfile::tempdir().unwrap();
    let p = Program::start(d.path());
    let mut pals = team(&p, &["Robin", "Sam"]).await;
    for i in 0..10 {
        make(&mut pals[i % 2], card(&format!("before {i}"))).await;
    }
    assert!(p.stop());
    // It makes the day's backup when it starts.
    std::fs::remove_dir_all(d.path().join("backups")).unwrap();
    let p = Program::start(d.path());
    sleep(Duration::from_secs(1)).await;
    let backup = backup_in(d.path());
    let mut on = Vec::new();
    for pal in pals {
        on.push(Pal::again(p.port, pal.app).await.ok().unwrap());
    }
    for i in 0..30 {
        make(&mut on[i % 2], card(&format!("today {i}"))).await;
    }
    let backup = backup.to_str().unwrap();
    assert!(!command(d.path(), &["restore", backup]).status.success(), "it's still running");
    assert!(p.stop());
    assert!(command(d.path(), &["restore", backup]).status.success());
    let p = Program::start(d.path());
    // One after the other: the second finds other changes under the numbers it knows.
    let mut back = Vec::new();
    for pal in on.into_iter().rev() {
        let mut pal = Pal::again(p.port, pal.app).await.ok().unwrap();
        make(&mut pal, card("after")).await;
        back.push(pal);
    }
    for pal in &mut back {
        reach(pal, 42).await;
        assert_eq!((pal.app.parted, &pal.app.ended), (1, &None));
        assert_eq!(pal.app.boards["b"].mirror.confirmed.ctx.board.columns[0].cards.len(), 42);
    }
    alike(&back[0].app, &back[1].app);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_folder_moves() {
    let (old, new) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let p = Program::start(old.path());
    let mut robin = team(&p, &["Robin"]).await.remove(0);
    make(&mut robin, card("moved along")).await;
    assert!(p.stop());
    std::fs::copy(old.path().join("puffling.db"), new.path().join("puffling.db")).unwrap();
    let p = Program::start(new.path());
    assert_eq!(p.code, None);
    let robin = Pal::again(p.port, robin.app).await.ok().unwrap();
    assert!(robin.app.parted == 0 && robin.app.boards["b"].mirror.seq == 1);
    // The old one sends people on.
    assert!(command(old.path(), &["moved-to", "https://new.example"]).status.success());
    let before = Program::start(old.path());
    let sent = Pal::again(before.port, robin.app).await.ok().unwrap();
    assert_eq!(sent.app.ended, Some(FromServer::Moved { address: "https://new.example".into() }));
}

#[tokio::test(flavor = "multi_thread")]
async fn someone_removed_while_sending() {
    let d = tempfile::tempdir().unwrap();
    let p = Program::start(d.path());
    let mut pals = team(&p, &["Robin", "Sam"]).await;
    let (mut sam, mut robin) = (pals.remove(1), pals.remove(0));
    let who = sam.app.me.clone();
    let sending = tokio::spawn(async move {
        loop {
            let m = sam.app.make("b", card("sam's")).unwrap();
            // If it can't be sent, the reason may still be there to read.
            let sent = sam.send(&m).await;
            if !sam.until(|a| sent && a.waiting() == 0 || a.ended.is_some()).await || sam.app.ended.is_some() {
                return sam.app;
            }
        }
    });
    assert!(robin.until(|a| a.boards["b"].mirror.seq > 20).await);
    robin.ask(Ask::RemovePerson { id: who }).await.unwrap();
    let then = robin.app.boards["b"].mirror.seq;
    let app = sending.await.unwrap();
    assert_eq!(app.ended, Some(FromServer::Removed));
    let robin = Pal::again(p.port, robin.app).await.ok().unwrap();
    assert_eq!(robin.app.boards["b"].mirror.seq, then);
    let sam = Pal::again(p.port, app).await.ok().unwrap();
    assert_eq!(sam.app.ended, Some(FromServer::Removed));
}
