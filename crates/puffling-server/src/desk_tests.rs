use super::*;
use crate::boards::tests::{board, guide, title};
use crate::test_app::App;
use kanban_core::ops::BoardCtx;

/// Someone connected to the desk, without a network.
struct Pal {
    app: App,
    desk: Desk,
    conn: Conn,
    from: mpsc::UnboundedReceiver<Sent>,
    waiting: Arc<Waiting>,
    asked: u64,
}

fn say(desk: &Desk, letter: Letter) {
    assert!(desk.0.blocking_send(letter).is_ok());
}

/// Waits until the desk has read everything so far.
fn settle(desk: &Desk) {
    let (to, _from, _) = outbox();
    let (done, wait) = oneshot::channel();
    say(desk, Letter::Open { first: ToServer::Fetch { board: String::new() }, to, done });
    assert!(wait.blocking_recv().is_err());
}

fn stop(desk: &Desk) {
    let (done, wait) = oneshot::channel();
    say(desk, Letter::Stop { done });
    wait.blocking_recv().unwrap();
}

fn connect(desk: &Desk, app: App, first: ToServer) -> Pal {
    let (to, from, waiting) = outbox();
    let (done, conn) = oneshot::channel();
    say(desk, Letter::Open { first, to, done });
    let conn = conn.blocking_recv().unwrap_or(0);
    let mut pal = Pal { app, desk: desk.clone(), conn, from, waiting, asked: 0 };
    pal.read();
    pal
}

fn join(desk: &Desk, code: &str, name: &str) -> Pal {
    connect(desk, App::default(), ToServer::Join { format: FORMAT, code: code.into(), name: name.into(), computer: "PC".into() })
}

fn again(desk: &Desk, pal: Pal) -> Pal {
    let hello = pal.app.hello();
    connect(desk, pal.app, hello)
}

impl Pal {
    fn say(&self, what: ToServer) {
        say(&self.desk, Letter::Said { conn: self.conn, what, size: 0 });
    }
    /// Reads all there is, and answers.
    fn read(&mut self) {
        loop {
            settle(&self.desk);
            let mut back = Vec::new();
            while let Ok(s) = self.from.try_recv() {
                self.waiting.done(&s);
                back.extend(self.app.hear(serde_json::from_str(&s.text).unwrap()));
            }
            if back.is_empty() {
                return;
            }
            back.into_iter().for_each(|m| self.say(m));
        }
    }
    fn make(&mut self, op: Op) {
        let m = self.app.make("b", op).unwrap();
        self.say(m);
        self.read();
    }
    fn ask(&mut self, what: Ask) -> Result<Value, String> {
        self.asked += 1;
        self.say(ToServer::Ask { number: self.asked, what });
        self.read();
        self.app.replies.remove(&self.asked).unwrap_or(Ok(Value::Null))
    }
    fn invite(&mut self) -> String {
        self.ask(Ask::Invite).unwrap()["code"].as_str().unwrap().into()
    }
    fn share(&mut self, ctx: BoardCtx) {
        let id = ctx.board.id.clone();
        self.ask(Ask::StartBoard { board: Box::new(ctx), pages: vec![guide()], files: vec![] }).unwrap();
        self.ask(Ask::Page { board: id.clone(), id: "guide".into(), text: "one\n".into() }).unwrap();
        self.ask(Ask::FinishBoard { id }).unwrap();
    }
    fn over(&mut self) -> bool {
        self.read();
        self.from.is_closed() && self.from.is_empty()
    }
    fn card(&self) -> &kanban_core::model::Card {
        &self.app.boards["b"].mirror.shown.ctx.board.columns[0].cards[0]
    }
}

/// Robin, the owner, with board `b`, and Sam.
fn two(folder: &Path) -> (Desk, Pal, Pal) {
    let code = people::owner_link(&mut db::open(folder).unwrap(), Timestamp::now()).unwrap();
    let desk = start(folder).unwrap();
    let mut robin = join(&desk, &code, "Robin");
    robin.share(board("b"));
    let code = robin.invite();
    let sam = join(&desk, &code, "Sam");
    robin.read();
    (desk, robin, sam)
}

#[test]
fn everyone_hears_and_the_sender_gets_an_answer() {
    let d = tempfile::tempdir().unwrap();
    let (_desk, mut robin, mut sam) = two(d.path());
    assert_eq!(sam.app.team.people.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["Robin", "Sam"]);
    assert_eq!(robin.app.team.people.len(), 2);
    assert_eq!(sam.app.boards["b"].mirror.confirmed.shelf.pages["Guide"], "one\n");
    sam.make(title("new"));
    robin.read();
    assert_eq!((robin.card().title.as_str(), sam.app.waiting(), sam.app.answered.len(), robin.app.answered.len()), ("new", 0, 1, 0));
    // Every 100th change the app compares its board; the stand-in fails if they differ.
    for i in 0..100 {
        robin.make(title(&format!("t{i}")));
    }
    sam.read();
    assert_eq!(sam.app.boards["b"].mirror.confirmed, robin.app.boards["b"].mirror.confirmed);
}

#[test]
fn what_was_missed_comes_before_what_is_new() {
    let d = tempfile::tempdir().unwrap();
    let (desk, mut robin, sam) = two(d.path());
    say(&desk, Letter::Closed { conn: sam.conn });
    robin.make(title("while away"));
    robin.share(board("c"));
    let mut sam = again(&desk, sam);
    assert!(sam.app.ready && sam.app.boards.contains_key("c"));
    assert_eq!(sam.card().title, "while away");
    robin.make(title("live"));
    sam.read();
    assert_eq!(sam.card().title, "live");
    // A change made while away is sent once it's back.
    say(&desk, Letter::Closed { conn: sam.conn });
    let _ = sam.app.make("b", title("offline")).unwrap();
    let sam = again(&desk, sam);
    robin.read();
    assert_eq!((robin.card().title.as_str(), sam.app.waiting()), ("offline", 0));
}

#[test]
fn the_first_words_say_why_not() {
    let d = tempfile::tempdir().unwrap();
    let (desk, robin, _sam) = two(d.path());
    let first = |m| {
        let mut pal = connect(&desk, App::default(), m);
        assert!(pal.over());
        pal.app.ended
    };
    let hello = |format, key: &str| ToServer::Hello { format, key: key.into(), boards: vec![] };
    assert_eq!(first(hello(99, "no")), Some(FromServer::WrongFormat { format: FORMAT }));
    assert_eq!(first(hello(FORMAT, "no")), Some(FromServer::UnknownKey));
    let wrong = ToServer::Join { format: FORMAT, code: "no".into(), name: "Kim".into(), computer: "PC".into() };
    assert!(matches!(first(wrong), Some(FromServer::CantJoin { .. })));
    let there = "https://new.example";
    db::set_meta(&db::open(d.path()).unwrap(), "moved_to", Some(there)).unwrap();
    assert_eq!(first(hello(FORMAT, &robin.app.key)), Some(FromServer::Moved { address: there.into() }));
}

#[test]
fn someone_removed_is_out_at_once_and_off_their_cards() {
    let d = tempfile::tempdir().unwrap();
    let (desk, mut robin, mut sam) = two(d.path());
    robin.share(board("c"));
    sam.read();
    let people = CardPatch { people: Some(vec![robin.app.me.clone(), sam.app.me.clone()]), ..Default::default() };
    robin.make(Op::UpdateCard { card_id: "a".into(), patch: people });
    // Both are on their way to the desk: the removal, then Sam's change.
    let late = sam.app.make("b", title("too late")).unwrap();
    robin.say(ToServer::Ask { number: 99, what: Ask::RemovePerson { id: sam.app.me.clone() } });
    sam.say(late);
    robin.read();
    assert_eq!((robin.card().title.as_str(), &robin.card().people), ("a", &vec![robin.app.me.clone()]));
    assert!(sam.over());
    assert_eq!(sam.app.ended, Some(FromServer::Removed));
    let sam = again(&desk, sam);
    assert_eq!(sam.app.ended, Some(FromServer::Removed));
    assert!(robin.app.team.people[1].gone);
}

#[test]
fn a_member_is_refused_what_only_the_owner_may() {
    let d = tempfile::tempdir().unwrap();
    let (desk, mut robin, mut sam) = two(d.path());
    let (boss, pc) = (robin.app.me.clone(), robin.app.team.computers[0].id.clone());
    let me = sam.app.me.clone();
    robin.share(board("old"));
    robin.ask(Ask::DeleteBoard { id: "old".into() }).unwrap();
    let invite = robin.ask(Ask::Invite).unwrap()["id"].as_str().unwrap().to_string();
    let list = [
        Ask::DeleteBoard { id: "b".into() }, Ask::RestoreBoard { id: "old".into() }, Ask::Invite, Ask::InviteFor { person: boss.clone() },
        Ask::DropInvite { id: invite }, Ask::RemovePerson { id: boss.clone() }, Ask::RemoveComputer { id: pc }, Ask::HandOver { to: me.clone() },
    ];
    for what in list {
        assert!(sam.ask(what.clone()).is_err(), "{what:?}");
    }
    // Once it's theirs, they may, on the same connection.
    robin.ask(Ask::HandOver { to: me }).unwrap();
    sam.ask(Ask::RestoreBoard { id: "old".into() }).unwrap();
    assert!(robin.ask(Ask::Invite).is_err());
    robin.read();
    assert!(!robin.app.boards["old"].gone);
    robin.ask(Ask::Leave).unwrap();
    assert!(robin.over() && !desk.0.is_closed());
}

#[test]
fn a_board_appears_for_others_only_when_finished() {
    let d = tempfile::tempdir().unwrap();
    let (desk, robin, mut sam) = two(d.path());
    let pages: Vec<_> = ["guide", "two", "three"].map(|id| kanban_core::sync::change::Named { name: id.into(), id: id.into(), ..guide() }).into();
    let begin = || Ask::StartBoard { board: Box::new(board("c")), pages: pages.clone(), files: vec![] };
    let page = |id: &str| Ask::Page { board: "c".into(), id: id.into(), text: "x".into() };
    assert_eq!(sam.ask(begin()).unwrap(), json!([]));
    sam.ask(page("guide")).unwrap();
    sam.ask(page("two")).unwrap();
    assert!(sam.ask(Ask::FinishBoard { id: "c".into() }).is_err());
    // The connection breaks; only what's missing is sent again.
    say(&desk, Letter::Closed { conn: sam.conn });
    let mut robin = again(&desk, robin);
    let mut sam = again(&desk, sam);
    assert!(!robin.app.boards.contains_key("c"));
    assert_eq!(sam.ask(begin()).unwrap(), json!(["guide", "two"]));
    sam.ask(page("three")).unwrap();
    sam.ask(Ask::FinishBoard { id: "c".into() }).unwrap();
    robin.read();
    assert_eq!(robin.app.boards["c"].mirror.shown.shelf.pages.len(), 3);
    assert!(sam.app.boards.contains_key("c"));
}

#[test]
fn a_change_for_a_deleted_board_counts_once_its_back() {
    let d = tempfile::tempdir().unwrap();
    let (_desk, mut robin, mut sam) = two(d.path());
    let late = sam.app.make("b", title("waited")).unwrap();
    robin.ask(Ask::DeleteBoard { id: "b".into() }).unwrap();
    sam.say(late);
    sam.read();
    assert!(sam.app.boards["b"].gone && sam.app.waiting() == 1);
    assert_eq!(robin.app.team.deleted[0].id, "b");
    robin.ask(Ask::RestoreBoard { id: "b".into() }).unwrap();
    sam.read();
    robin.read();
    assert_eq!((robin.card().title.as_str(), sam.app.waiting()), ("waited", 0));
}

#[test]
fn a_restored_server_gets_todays_changes_back() {
    let (d, old) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (desk, mut robin, mut sam) = two(d.path());
    let card = |t: &str| Op::AddCard { column_id: "done".into(), index: 0, card: kanban_core::model::Card::new(t, Timestamp::now()) };
    robin.make(card("before"));
    sam.read();
    db::copy(&db::open(d.path()).unwrap(), &old.path().join("puffling.db")).unwrap();
    for i in 0..5 {
        robin.make(card(&format!("robin {i}")));
        sam.make(card(&format!("sam {i}")));
    }
    robin.read();
    stop(&desk);
    let desk = start(old.path()).unwrap();
    // Sam's are numbered first this time, so the same numbers stand for other changes.
    let mut sam = again(&desk, sam);
    sam.make(title("after"));
    let robin = again(&desk, robin);
    sam.read();
    assert_eq!((robin.app.parted, sam.app.parted), (1, 1));
    let (r, s) = (&robin.app.boards["b"].mirror, &sam.app.boards["b"].mirror);
    assert_eq!((r.confirmed.checksum(), r.seq), (s.confirmed.checksum(), s.seq));
    assert_eq!((r.shown.ctx.board.columns[1].cards.len(), robin.card().title.as_str()), (11, "after"));
    assert_eq!(robin.app.waiting() + sam.app.waiting(), 0);
}

/// The numbers and the last id can be the same again after a restore, with another change before it.
#[test]
fn a_difference_under_the_same_last_number_is_found() {
    let (d, old) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (desk, mut robin, mut sam) = two(d.path());
    let code = robin.invite();
    let mut kim = join(&desk, &code, "Kim");
    db::copy(&db::open(d.path()).unwrap(), &old.path().join("puffling.db")).unwrap();
    let card = |t: &str| Op::AddCard { column_id: "done".into(), index: 0, card: kanban_core::model::Card::new(t, Timestamp::now()) };
    say(&desk, Letter::Closed { conn: kim.conn });
    kim.app.make("b", card("kim")).unwrap();
    sam.make(card("sam"));
    robin.make(card("robin"));
    sam.read();
    stop(&desk);
    let desk = start(old.path()).unwrap();
    let mut kim = again(&desk, kim);
    let mut robin = again(&desk, robin);
    let mut sam = again(&desk, sam);
    for pal in [&mut kim, &mut robin, &mut sam] {
        pal.read();
        assert_eq!(pal.app.boards["b"].mirror.shown.ctx.board.columns[1].cards.len(), 3);
    }
}

#[test]
fn a_board_the_server_never_had_is_not_a_deleted_one() {
    let (d, old) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (desk, mut robin, sam) = two(d.path());
    db::copy(&db::open(d.path()).unwrap(), &old.path().join("puffling.db")).unwrap();
    robin.share(board("c"));
    stop(&desk);
    let desk = start(old.path()).unwrap();
    let mut robin = again(&desk, robin);
    assert!(!robin.app.boards["c"].gone && robin.app.unknown == ["c"]);
    let m = robin.app.make("c", Op::RenameBoard { name: "x".into() }).unwrap();
    robin.say(m);
    robin.read();
    assert!(!robin.app.boards["c"].gone);
    drop(sam);
}

#[test]
fn once_moved_nothing_more_counts_here() {
    let d = tempfile::tempdir().unwrap();
    let (desk, mut robin, mut sam) = two(d.path());
    let there = "https://new.example";
    let db = db::open(d.path()).unwrap();
    db::set_meta(&db, "moved_to", Some(there)).unwrap();
    let m = sam.app.make("b", title("too late")).unwrap();
    sam.say(m);
    assert!(sam.over() && robin.over());
    for pal in [&robin, &sam] {
        assert_eq!(pal.app.ended, Some(FromServer::Moved { address: there.into() }));
    }
    assert_eq!(sam.app.waiting(), 1);
    // Someone who only listens hears it too.
    db::set_meta(&db, "moved_to", None).unwrap();
    let mut sam = again(&desk, sam);
    db::set_meta(&db, "moved_to", Some(there)).unwrap();
    say(&desk, Letter::Tick);
    assert!(sam.over());
}

#[test]
fn asking_for_boards_without_reading_doesnt_fill_memory() {
    let d = tempfile::tempdir().unwrap();
    let (desk, mut robin, mut sam) = two(d.path());
    robin.make(Op::WriteDoc { title: "Long".into(), text: Some("x".repeat(300_000)) });
    sam.read();
    for _ in 0..20 {
        sam.say(ToServer::Fetch { board: "b".into() });
    }
    settle(&desk);
    let mut queued = 0;
    while let Ok(s) = sam.from.try_recv() {
        queued += s.text.len();
        sam.waiting.done(&s);
    }
    assert!(queued < 700_000, "{queued}");
    // The last request still gets its board.
    settle(&desk);
    settle(&desk);
    assert!(sam.from.try_recv().is_ok());
}

#[test]
fn a_computer_that_stops_reading_is_cut_off() {
    let d = tempfile::tempdir().unwrap();
    let (_desk, mut robin, sam) = two(d.path());
    let long = |i: usize| Op::WriteDoc { title: "Long".into(), text: Some(format!("{i}{}", "x".repeat(90_000))) };
    for i in 0..17 {
        robin.make(long(i));
    }
    assert!(sam.from.is_closed() && robin.app.waiting() == 0);
    assert!(sam.waiting.news.load(Ordering::Relaxed) <= MAX_WAITING + 200_000);
}

#[test]
fn one_broken_board_and_one_failed_write_stop_nobody_else() {
    let d = tempfile::tempdir().unwrap();
    let (desk, mut robin, sam) = two(d.path());
    robin.share(board("c"));
    stop(&desk);
    let db = db::open(d.path()).unwrap();
    db.execute("UPDATE boards SET space = 'rubbish' WHERE id = 'b'", []).unwrap();
    let desk = start(d.path()).unwrap();
    let mut sam = again(&desk, sam);
    assert!(sam.app.ready && sam.app.boards.contains_key("c"));
    // The disk is full: no answer, and the connection ends, so that it's tried again.
    db.execute_batch("CREATE TRIGGER full BEFORE UPDATE OF seq ON boards BEGIN SELECT RAISE(FAIL, 'disk full'); END").unwrap();
    let m = sam.app.make("c", title("x")).unwrap();
    sam.say(m);
    assert!(sam.over() && sam.app.waiting() == 1);
    db.execute_batch("DROP TRIGGER full").unwrap();
    let sam = again(&desk, sam);
    assert_eq!(sam.app.waiting(), 0);
}
