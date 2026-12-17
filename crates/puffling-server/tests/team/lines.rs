//! The app's own connection, against the built server.
#[allow(dead_code)]
#[path = "../../../kanban/src/cloud/line.rs"]
mod line;

use crate::program::{Program, command};
use crate::{board, card};
use kanban_core::cloud::{Notice, Stopped, What, share};
use kanban_core::model::Author;
use kanban_core::ops::{CardPatch, Op};
use kanban_core::presets::Preset;
use kanban_core::store::Store;
use kanban_core::sync::wire::{Ask, FromServer, On, Spot};
use line::{Handle, Keys, Say, State, handle};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tempfile::TempDir;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use tokio::time::{Instant, sleep, timeout};

#[derive(Clone, Default)]
struct Memory(Arc<Mutex<Option<String>>>);

impl Keys for Memory {
    fn get(&self) -> Option<String> {
        self.0.lock().unwrap().clone()
    }
    fn put(&self, key: Option<&str>) -> Result<(), String> {
        *self.0.lock().unwrap() = key.map(String::from);
        Ok(())
    }
}

/// A computer with its line running.
struct Side {
    dir: TempDir,
    keys: Memory,
    handle: Handle,
    said: mpsc::UnboundedReceiver<Say>,
    task: JoinHandle<()>,
}

fn at(port: u16) -> String {
    format!("http://127.0.0.1:{port}")
}

async fn join(dir: &Path, keys: &Memory, port: u16, code: &str, name: &str) -> Result<(), String> {
    let link = format!("{}/join/{code}", at(port));
    line::join(dir.join("cloud"), dir.join("aside"), &link, name, "PC", keys).await
}

impl Side {
    fn start(dir: TempDir, keys: Memory) -> Side {
        let ((handle, orders), (say, said)) = (handle(), mpsc::unbounded_channel());
        let task = tokio::spawn(line::run(dir.path().join("cloud"), dir.path().join("aside"), keys.clone(), orders, say));
        Side { dir, keys, handle, said, task }
    }
    async fn joined(port: u16, code: &str, name: &str) -> Side {
        let (dir, keys) = (tempfile::tempdir().unwrap(), Memory::default());
        join(dir.path(), &keys, port, code, name).await.unwrap();
        let mut side = Side::start(dir, keys);
        side.state(|s| s == State::On).await;
        side
    }
    fn store(&self, by: Author) -> Store {
        Store::open_cloud(self.dir.path().join("cloud"), by, self.dir.path().join("aside")).unwrap()
    }
    /// The program ends.
    async fn stop(self) -> (TempDir, Memory) {
        self.task.abort();
        let _ = self.task.await;
        (self.dir, self.keys)
    }
    async fn next(&mut self) -> Say {
        timeout(Duration::from_secs(30), self.said.recv()).await.expect("waited for 30 seconds").expect("the line ended")
    }
    async fn state(&mut self, wanted: impl Fn(State) -> bool) -> State {
        loop {
            if let Say::State(s) = self.next().await
                && wanted(s)
            {
                return s;
            }
        }
    }
    async fn notice(&mut self) -> Notice {
        loop {
            if let Say::Notices(mut n) = self.next().await {
                return n.remove(0);
            }
        }
    }
    async fn invite(&self) -> String {
        self.handle.ask(Ask::Invite).await.unwrap()["code"].as_str().unwrap().into()
    }
    async fn share_b(&self) {
        self.handle.ask(Ask::StartBoard { board: Box::new(board()), pages: vec![], files: vec![] }).await.unwrap();
        self.handle.ask(Ask::FinishBoard { id: "b".into() }).await.unwrap();
        self.has(0).await;
    }
    fn cards(&self) -> Option<usize> {
        Some(self.store(Author::User).load_board("b").ok()?.board.columns[0].cards.len())
    }
    /// Waits until the folder has so many cards, and gives how long that took.
    async fn has(&self, cards: usize) -> Duration {
        let begun = Instant::now();
        while self.cards() != Some(cards) {
            assert!(begun.elapsed() < Duration::from_secs(30), "{:?} of {cards} cards", self.cards());
            sleep(Duration::from_millis(10)).await;
        }
        begun.elapsed()
    }
}

/// Robin and Sam with board `b`.
async fn two(p: &Program) -> (Side, Side) {
    let robin = Side::joined(p.port, p.code.as_ref().unwrap(), "Robin").await;
    robin.share_b().await;
    let sam = Side::joined(p.port, &robin.invite().await, "Sam").await;
    sam.has(0).await;
    (robin, sam)
}

#[tokio::test(flavor = "multi_thread")]
async fn changes_travel_both_ways() {
    let d = tempfile::tempdir().unwrap();
    let p = Program::start(d.path());
    let (robin, sam) = two(&p).await;
    robin.store(Author::User).execute("b", card("from robin")).unwrap();
    let there = sam.has(1).await;
    sam.store(Author::User).execute("b", card("from sam")).unwrap();
    let back = robin.has(2).await;
    // Another program on the folder, that knows nothing of the line.
    sam.store(Author::Claude).execute("b", card("from an AI")).unwrap();
    let ai = robin.has(3).await;
    println!("there {there:?}, back {back:?}, an AI's {ai:?}");
    assert!([there, back, ai].iter().all(|t| *t < Duration::from_secs(1)), "{there:?} {back:?} {ai:?}");
    // A local board becomes the team's.
    let mine = tempfile::tempdir().unwrap();
    let local = Store::open(mine.path().into(), Author::User).unwrap();
    let b = local.create_board("Garden", Preset::Simple).unwrap();
    for ask in share(&local, &b).unwrap() {
        sam.handle.ask(ask).await.unwrap();
    }
    sleep(Duration::from_millis(500)).await;
    assert_eq!(robin.store(Author::User).list_boards().unwrap().len(), 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn made_offline_sent_later() {
    let d = tempfile::tempdir().unwrap();
    let mut p = Program::start(d.path());
    let (mut robin, sam) = two(&p).await;
    p.kill();
    robin.state(|s| matches!(s, State::Waiting { .. })).await;
    let store = robin.store(Author::User);
    (0..20).for_each(|i| drop(store.execute("b", card(&format!("offline {i}"))).unwrap()));
    assert_eq!(robin.handle.ask(Ask::Invite).await, Err("You're offline".into()));
    let _p = Program::start_on(d.path(), p.port);
    robin.handle.try_now();
    sam.handle.try_now();
    sam.has(20).await;
    robin.state(|s| s == State::On).await;
    // The program ends with something unsent, and goes on the next time.
    let (dir, keys) = robin.stop().await;
    let store = Store::open_cloud(dir.path().join("cloud"), Author::User, dir.path().join("aside")).unwrap();
    store.execute("b", card("the last")).unwrap();
    let robin = Side::start(dir, keys);
    sam.has(21).await;
    sleep(Duration::from_millis(300)).await;
    assert_eq!((robin.cards(), sam.cards()), (Some(21), Some(21)));
}

/// A computer that has joined, whose server is gone.
async fn alone() -> (TempDir, Program, Side) {
    let d = tempfile::tempdir().unwrap();
    let mut p = Program::start(d.path());
    let side = Side::joined(p.port, p.code.as_ref().unwrap(), "Robin").await;
    p.kill();
    (d, p, side)
}

#[tokio::test(flavor = "multi_thread")]
async fn it_waits_longer_each_time_and_tries_at_once_when_told() {
    let (d, p, mut side) = alone().await;
    for seconds in [1, 2, 4, 8, 16, 32, 60, 60] {
        let State::Waiting { until } = side.state(|s| matches!(s, State::Waiting { .. })).await else { panic!() };
        let pause = (until - Instant::now()).as_secs_f32();
        assert!((seconds as f32 - 0.5..seconds as f32 * 1.25 + 0.1).contains(&pause), "{pause} instead of {seconds}");
        side.handle.try_now();
    }
    side.state(|s| matches!(s, State::Waiting { .. })).await;
    let _p = Program::start_on(d.path(), p.port);
    side.handle.try_now();
    let begun = Instant::now();
    side.state(|s| s == State::On).await;
    assert!(begun.elapsed() < Duration::from_secs(3));
    // After that it begins with a second again.
    drop(_p);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_silent_server_is_left() {
    let (_d, p, mut side) = alone().await;
    side.state(|s| matches!(s, State::Waiting { .. })).await;
    // It greets and then says nothing.
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", p.port)).await.unwrap();
    let silent = tokio::spawn(async move {
        let mut open = Vec::new();
        while let Ok((s, _)) = listener.accept().await {
            open.push(tokio_tungstenite::accept_async(s).await);
        }
    });
    side.handle.try_now();
    side.state(|s| s == State::Connecting).await;
    let begun = Instant::now();
    side.state(|s| matches!(s, State::Waiting { .. })).await;
    assert!((5..12).contains(&begun.elapsed().as_secs()), "{:?}", begun.elapsed());
    silent.abort();
}

/// A server that greets and hangs up every time isn't asked every second.
#[tokio::test(flavor = "multi_thread")]
async fn a_server_that_hangs_up_is_asked_less_often() {
    use futures_util::{SinkExt, StreamExt};
    let (_d, p, mut side) = alone().await;
    side.state(|s| matches!(s, State::Waiting { .. })).await;
    let team = side.store(Author::User).account().unwrap().unwrap().team;
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", p.port)).await.unwrap();
    let server = tokio::spawn(async move {
        while let Ok((s, _)) = listener.accept().await {
            let mut ws = tokio_tungstenite::accept_async(s).await.unwrap();
            // Unread, it would make Windows drop the answer.
            ws.next().await;
            for m in [FromServer::Welcome { me: "me".into(), key: None, team: team.clone() }, FromServer::Ready] {
                ws.send(tokio_tungstenite::tungstenite::Message::text(serde_json::to_string(&m).unwrap())).await.unwrap();
            }
            let _ = ws.close(None).await;
        }
    });
    side.state(|s| s == State::On).await;
    let mut pauses = Vec::new();
    for _ in 0..3 {
        let State::Waiting { until } = side.state(|s| matches!(s, State::Waiting { .. })).await else { panic!() };
        pauses.push((until - Instant::now()).as_secs_f32());
        side.handle.try_now();
    }
    assert!(pauses[2] > 6.0, "{pauses:?}");
    server.abort();
}

#[tokio::test(flavor = "multi_thread")]
async fn it_follows_a_move() {
    let (old, new) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let p = Program::start(old.path());
    let (mut robin, sam) = two(&p).await;
    let port = p.port;
    assert!(p.stop());
    std::fs::copy(old.path().join("puffling.db"), new.path().join("puffling.db")).unwrap();
    let there = Program::start(new.path());
    assert!(command(old.path(), &["moved-to", &at(there.port)]).status.success());
    let _before = Program::start_on(old.path(), port);
    robin.handle.try_now();
    robin.state(|s| s == State::On).await;
    assert_eq!(robin.store(Author::User).account().unwrap().unwrap().address, at(there.port));
    robin.store(Author::User).execute("b", card("moved")).unwrap();
    sam.handle.try_now();
    sam.has(1).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_circle_of_moves_ends() {
    let (one, two) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let p = Program::start(one.path());
    let mut side = Side::joined(p.port, p.code.as_ref().unwrap(), "Robin").await;
    let port = p.port;
    assert!(p.stop());
    std::fs::copy(one.path().join("puffling.db"), two.path().join("puffling.db")).unwrap();
    assert!(command(two.path(), &["moved-to", &at(port)]).status.success());
    let q = Program::start(two.path());
    assert!(command(one.path(), &["moved-to", &at(q.port)]).status.success());
    let _p = Program::start_on(one.path(), port);
    side.handle.try_now();
    let mut tries = 0;
    let begun = Instant::now();
    while let Ok(Some(say)) = timeout(Duration::from_secs(5).saturating_sub(begun.elapsed()), side.said.recv()).await {
        tries += matches!(say, Say::State(State::Connecting)) as usize;
    }
    assert!((2..9).contains(&tries), "{tries}");
    assert_eq!(side.store(Author::User).account().unwrap().unwrap().address, at(port));
}

/// Where the old server points to is someone else's: what that one says about the key means nothing.
#[tokio::test(flavor = "multi_thread")]
async fn a_move_to_a_wrong_place_changes_nothing() {
    let (one, other) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let p = Program::start(one.path());
    let mut side = Side::joined(p.port, p.code.as_ref().unwrap(), "Robin").await;
    side.share_b().await;
    let port = p.port;
    assert!(p.stop());
    let q = Program::start(other.path());
    assert!(command(one.path(), &["moved-to", &at(q.port)]).status.success());
    let _p = Program::start_on(one.path(), port);
    side.handle.try_now();
    side.state(|s| s == State::Connecting).await;
    side.state(|s| s == State::Connecting).await;
    side.state(|s| matches!(s, State::Waiting { .. })).await;
    let account = side.store(Author::User).account().unwrap().unwrap();
    assert_eq!((account.address, account.stopped), (at(port), None));
    side.store(Author::User).execute("b", card("goes on")).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn only_one_line_for_a_folder() {
    let d = tempfile::tempdir().unwrap();
    let p = Program::start(d.path());
    let (robin, sam) = two(&p).await;
    let ((handle, orders), (say, mut said)) = (handle(), mpsc::unbounded_channel());
    let (dir, aside) = (robin.dir.path().join("cloud"), robin.dir.path().join("aside"));
    let second = tokio::spawn(line::run(dir, aside, robin.keys.clone(), orders, say));
    assert!(matches!(said.recv().await, Some(Say::State(State::Off))));
    assert!(join(robin.dir.path(), &robin.keys, p.port, "x", "Robin").await.unwrap_err().contains("connected already"));
    // The first one ends, and the second takes over.
    let (_dir, _) = robin.stop().await;
    while !matches!(timeout(Duration::from_secs(10), said.recv()).await.unwrap(), Some(Say::State(State::On))) {}
    sam.store(Author::User).execute("b", card("heard by the second")).unwrap();
    drop(handle);
    sleep(Duration::from_millis(800)).await;
    let store = Store::open_cloud(_dir.path().join("cloud"), Author::User, _dir.path().join("aside")).unwrap();
    assert_eq!(store.load_board("b").unwrap().board.columns[0].cards.len(), 1);
    second.abort();
}

#[tokio::test(flavor = "multi_thread")]
async fn what_has_to_be_said_is_said_once() {
    let d = tempfile::tempdir().unwrap();
    let mut p = Program::start(d.path());
    let (robin, mut sam) = two(&p).await;
    let store = sam.store(Author::User);
    let id = match card("x") {
        Op::AddCard { card, .. } => {
            store.execute("b", Op::AddCard { column_id: "todo".into(), index: 0, card: card.clone() }).unwrap();
            card.id
        }
        _ => panic!(),
    };
    robin.has(1).await;
    p.kill();
    sam.state(|s| matches!(s, State::Waiting { .. })).await;
    let patch = CardPatch { title: Some("too late".into()), ..Default::default() };
    store.execute("b", Op::UpdateCard { card_id: id.clone(), patch }).unwrap();
    robin.store(Author::User).execute("b", Op::RemoveCard { card_id: id }).unwrap();
    let _p = Program::start_on(d.path(), p.port);
    robin.handle.try_now();
    sleep(Duration::from_secs(1)).await;
    sam.handle.try_now();
    assert!(matches!(sam.notice().await.what, What::Refused { .. }));
    // It isn't news the next time.
    let (dir, keys) = sam.stop().await;
    let mut sam = Side::start(dir, keys);
    sam.state(|s| s == State::On).await;
    while let Ok(say) = timeout(Duration::from_secs(1), sam.said.recv()).await {
        assert!(!matches!(say, Some(Say::Notices(_))), "{say:?}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn someone_removed_has_nothing_left() {
    let d = tempfile::tempdir().unwrap();
    let p = Program::start(d.path());
    let (robin, mut sam) = two(&p).await;
    let me = sam.store(Author::User).me().unwrap().unwrap();
    robin.handle.ask(Ask::RemovePerson { id: me }).await.unwrap();
    while !matches!(sam.next().await, Say::Gone(None)) {}
    sam.task.await.unwrap();
    assert!(sam.keys.get().is_none() && !sam.dir.path().join("cloud").exists() && !sam.dir.path().join("aside").exists());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_lost_key_stops_it() {
    let d = tempfile::tempdir().unwrap();
    let p = Program::start(d.path());
    let (robin, sam) = two(&p).await;
    let (dir, keys) = sam.stop().await;
    keys.put(None).unwrap();
    let mut sam = Side::start(dir, keys);
    sam.state(|s| s == State::Stopped(Stopped::UnknownKey)).await;
    assert!(sam.store(Author::User).execute("b", card("x")).is_err());
    // A new link for the same person puts it right.
    let me = sam.store(Author::User).me().unwrap().unwrap();
    let code = robin.handle.ask(Ask::InviteFor { person: me }).await.unwrap();
    let (dir, keys) = sam.stop().await;
    join(dir.path(), &keys, p.port, code["code"].as_str().unwrap(), "Sam").await.unwrap();
    let mut sam = Side::start(dir, keys);
    sam.state(|s| s == State::On).await;
    sam.store(Author::User).execute("b", card("x")).unwrap();
    robin.has(1).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_new_link_brings_a_forgotten_computer_back() {
    let d = tempfile::tempdir().unwrap();
    let mut p = Program::start(d.path());
    let (robin, mut sam) = two(&p).await;
    p.kill();
    sam.state(|s| matches!(s, State::Waiting { .. })).await;
    sam.store(Author::User).execute("b", card("made while nobody knew")).unwrap();
    sam.keys.put(None).unwrap();
    let p = Program::start_on(d.path(), p.port);
    sam.handle.try_now();
    sam.state(|s| s == State::Stopped(Stopped::UnknownKey)).await;
    let me = sam.store(Author::User).me().unwrap().unwrap();
    robin.handle.try_now();
    sleep(Duration::from_secs(1)).await;
    let code = robin.handle.ask(Ask::InviteFor { person: me }).await.unwrap()["code"].as_str().unwrap().to_string();
    // The old line ends while the link is being used.
    let ((dir, keys), joined) = tokio::join!(
        async {
            sleep(Duration::from_millis(500)).await;
            sam.task.abort();
            let _ = (&mut sam.task).await;
            (&sam.dir, &sam.keys)
        },
        join(sam.dir.path(), &sam.keys, p.port, &code, "Sam")
    );
    joined.unwrap();
    assert_eq!(dir.path(), sam.dir.path());
    let sam = Side::start(sam.dir, keys.clone());
    robin.has(1).await;
    assert_eq!(sam.cards(), Some(1));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_link_that_doesnt_work_leaves_nothing() {
    let d = tempfile::tempdir().unwrap();
    let mut p = Program::start(d.path());
    let (dir, keys) = (tempfile::tempdir().unwrap(), Memory::default());
    assert!(join(dir.path(), &keys, p.port, "abc123", "Kim").await.unwrap_err().contains("ask for a new one"));
    p.kill();
    assert!(join(dir.path(), &keys, p.port, "abc123", "Kim").await.unwrap_err().contains("Couldn't reach"));
    assert!(keys.get().is_none() && !dir.path().join("cloud").exists());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_address_can_be_changed_by_hand() {
    let (old, new) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let p = Program::start(old.path());
    let (mut robin, _sam) = two(&p).await;
    // Someone else's server doesn't know this computer, so the app goes home again.
    let other = tempfile::tempdir().unwrap();
    let wrong = Program::start(other.path());
    robin.handle.go_to(at(wrong.port));
    robin.state(|s| matches!(s, State::Waiting { .. })).await;
    robin.handle.try_now();
    robin.state(|s| s == State::On).await;
    assert!(p.stop());
    robin.state(|s| matches!(s, State::Waiting { .. })).await;
    std::fs::copy(old.path().join("puffling.db"), new.path().join("puffling.db")).unwrap();
    let there = Program::start(new.path());
    robin.handle.go_to(at(there.port));
    robin.state(|s| s == State::On).await;
    assert_eq!(robin.store(Author::User).account().unwrap().unwrap().address, at(there.port));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_copy_that_was_cut_off_never_shows() {
    let d = tempfile::tempdir().unwrap();
    let p = Program::start(d.path());
    let (robin, mut sam) = two(&p).await;
    let mine = tempfile::tempdir().unwrap();
    let local = Store::open(mine.path().into(), Author::User).unwrap();
    let b = local.create_board("Garden", Preset::Simple).unwrap();
    for title in ["One", "Two"] {
        local.execute(&b, Op::WriteDoc { title: title.into(), text: Some("x\n".into()) }).unwrap();
    }
    let mut asks = share(&local, &b).unwrap();
    assert_eq!(asks.len(), 4);
    asks.truncate(2);
    sam.handle.clone().ask_all(asks).await.unwrap();
    // The connection ends between the two pages.
    let port = p.port;
    assert!(p.stop());
    sam.state(|s| matches!(s, State::Waiting { .. })).await;
    assert_eq!(sam.handle.clone().ask_all(share(&local, &b).unwrap()).await, Err("You're offline".into()));
    let _p = Program::start_on(d.path(), port);
    robin.handle.try_now();
    sam.handle.try_now();
    sam.state(|s| s == State::On).await;
    sleep(Duration::from_millis(500)).await;
    let boards = |s: &Side| s.store(Author::User).list_boards().unwrap().len();
    assert_eq!((boards(&robin), boards(&sam)), (1, 1));
    sam.handle.clone().ask_all(share(&local, &b).unwrap()).await.unwrap();
    sleep(Duration::from_millis(500)).await;
    assert_eq!((boards(&robin), boards(&sam)), (2, 2));
}

impl Side {
    async fn places(&mut self) -> Vec<(String, Spot)> {
        loop {
            if let Say::Here(all) = self.next().await {
                return all;
            }
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn places_dont_flood() {
    let d = tempfile::tempdir().unwrap();
    let mut p = Program::start(d.path());
    let (robin, mut sam) = two(&p).await;
    let me = robin.store(Author::User).account().unwrap().unwrap().me;
    let at = |i: usize| Spot { board: "b".into(), on: On::Card { id: i.to_string() } };
    // Nobody was there so far.
    while sam.said.try_recv().is_ok() {}
    let begun = Instant::now();
    for i in 0..100 {
        robin.handle.here(Some(at(i)));
        sleep((begun + Duration::from_millis(10) * i as u32).saturating_duration_since(Instant::now())).await;
    }
    let (mut heard, mut last) = (0, vec![]);
    while last != [(me.clone(), at(99))] {
        (heard, last) = (heard + 1, sam.places().await);
    }
    let most = 1 + begun.elapsed().as_millis() / 200;
    println!("{heard} in {:?}", begun.elapsed());
    assert!(heard > 1 && heard <= most, "{heard} of at most {most}");
    // Nobody is anywhere while there's no connection; after that it's said again.
    p.kill();
    assert_eq!(sam.places().await, []);
    let _p = Program::start_on(d.path(), p.port);
    sam.handle.try_now();
    robin.handle.try_now();
    sam.state(|s| s == State::On).await;
    loop {
        let all = sam.places().await;
        if !all.is_empty() {
            assert_eq!(all, [(me.clone(), at(99))]);
            break;
        }
    }
    robin.handle.here(None);
    assert_eq!(sam.places().await, []);
}
