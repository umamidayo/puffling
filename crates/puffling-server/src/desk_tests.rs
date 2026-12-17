use super::*;
use crate::boards::tests::{board, guide, title};
use crate::test_app::App;
use kanban_core::cloud::{What, share};
use kanban_core::ops::BoardCtx;
use kanban_core::presets::Preset;
use kanban_core::store::{Store, StoreError};
use kanban_core::sync::wire::{Caret, On};
use std::collections::BTreeMap;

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

fn again(desk: &Desk, mut pal: Pal) -> Pal {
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
            let mut all = Vec::new();
            while let Ok(s) = self.from.try_recv() {
                self.waiting.done(&s);
                all.push(serde_json::from_str(&s.text).unwrap());
            }
            let back = self.app.hear(all);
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
fn a_look_can_be_changed() {
    let d = tempfile::tempdir().unwrap();
    let (_desk, mut robin, mut sam) = two(d.path());
    let look = |name: &str, color: &str| Ask::Look { name: name.into(), color: color.into() };
    for bad in [look(" ", "green"), look("Sam", "#ff0000"), look(&"x".repeat(41), "green")] {
        assert!(sam.ask(bad).is_err());
    }
    sam.ask(look("Samantha", "orange")).unwrap();
    robin.read();
    let p = &robin.app.team.people[1];
    assert_eq!((p.name.as_str(), p.color.as_str()), ("Samantha", "orange"));
}

#[test]
fn a_shared_boards_comments_are_its_makers() {
    let d = tempfile::tempdir().unwrap();
    let (_desk, mut robin, mut sam) = two(d.path());
    let mut made = board("mine");
    let comment = kanban_core::model::Comment { id: "c".into(), author: Author::User, text: "hi".into(), at: Timestamp::now(), who: Some("made up".into()) };
    made.board.columns[0].cards[0].comments.push(comment);
    sam.share(made);
    robin.read();
    let card = &robin.app.boards["mine"].mirror.shown.ctx.board.columns[0].cards[0];
    assert_eq!((card.comments[0].who.as_ref(), card.last_moved_who.as_ref()), (Some(&sam.app.me), Some(&sam.app.me)));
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

fn write_page(title: &str, text: &str) -> Op {
    Op::WriteDoc { title: title.into(), text: Some(text.into()) }
}

fn unsent(app: &App) -> String {
    std::fs::read_to_string(app.unsent.as_ref().expect("a file with what wasn't sent")).unwrap()
}

fn notices(app: &App) -> Vec<What> {
    app.store(Author::User).notices().unwrap().into_iter().map(|n| n.what).collect()
}

/// Someone who was in a team before uses a link.
fn join_as(desk: &Desk, code: &str, name: &str, mut app: App) -> Pal {
    (app.joining, app.ready) = (true, false);
    connect(desk, app, ToServer::Join { format: FORMAT, code: code.into(), name: name.into(), computer: "PC".into() })
}

#[test]
fn a_deleted_board_comes_back_with_what_waited() {
    let d = tempfile::tempdir().unwrap();
    let (desk, mut robin, mut sam) = two(d.path());
    say(&desk, Letter::Closed { conn: sam.conn });
    sam.app.make("b", title("waited")).unwrap();
    robin.ask(Ask::DeleteBoard { id: "b".into() }).unwrap();
    let mut sam = again(&desk, sam);
    assert!(!sam.app.folder().join("boards/b").exists() && sam.app.store(Author::User).list_boards().unwrap().is_empty());
    // The app starts again, and meanwhile the board comes back.
    say(&desk, Letter::Closed { conn: sam.conn });
    sam.app.restart();
    robin.ask(Ask::RestoreBoard { id: "b".into() }).unwrap();
    let sam = again(&desk, sam);
    robin.read();
    assert_eq!((robin.card().title.as_str(), sam.card().title.as_str(), sam.app.waiting()), ("waited", "waited", 0));
    assert!(sam.app.folder().join("boards/b/docs/Guide.md").exists() && !sam.app.folder().join("gone/b").exists());
}

#[test]
fn being_removed_keeps_the_unsent_as_a_file() {
    let d = tempfile::tempdir().unwrap();
    let (desk, mut robin, mut sam) = two(d.path());
    say(&desk, Letter::Closed { conn: sam.conn });
    sam.app.make("b", write_page("Long thoughts", "first\n\nsecond\n")).unwrap();
    sam.app.make("b", title("offline")).unwrap();
    robin.ask(Ask::RemovePerson { id: sam.app.me.clone() }).unwrap();
    let sam = again(&desk, sam);
    assert_eq!(sam.app.ended, Some(FromServer::Removed));
    assert!(!sam.app.folder().exists());
    let text = unsent(&sam.app);
    assert!(["## Plans", "Long thoughts", "> first", "> second", "to “offline”"].iter().all(|w| text.contains(w)), "{text}");
    // With nothing to send there's no file.
    let code = robin.invite();
    let mut sam = join_as(&desk, &code, "Sam", App::default());
    robin.say(ToServer::Ask { number: 98, what: Ask::RemovePerson { id: sam.app.me.clone() } });
    robin.read();
    assert!(sam.over() && !sam.app.folder().exists() && sam.app.unsent.is_none() && !sam.app.aside().exists());
}

#[test]
fn an_unknown_key_removes_nothing() {
    let d = tempfile::tempdir().unwrap();
    let (desk, _robin, mut sam) = two(d.path());
    say(&desk, Letter::Closed { conn: sam.conn });
    sam.app.make("b", title("kept")).unwrap();
    let key = std::mem::replace(&mut sam.app.key, "no".into());
    let mut sam = again(&desk, sam);
    assert_eq!(sam.app.ended, Some(FromServer::UnknownKey));
    let store = sam.app.store(Author::User);
    assert_eq!(store.load_board("b").unwrap().board.columns[0].cards[0].title, "kept");
    assert!(matches!(store.execute("b", title("x")), Err(StoreError::ReadOnly(_))));
    sam.app.key = key;
    let sam = again(&desk, sam);
    assert_eq!((sam.app.waiting(), sam.app.ended.clone()), (0, None));
    store.execute("b", title("x")).unwrap();
}

#[test]
fn another_team_keeps_the_unsent_as_a_file() {
    let (d, other) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (desk, _robin, mut sam) = two(d.path());
    say(&desk, Letter::Closed { conn: sam.conn });
    sam.app.make("b", write_page("Mine", "words\n")).unwrap();
    let code = people::owner_link(&mut db::open(other.path()).unwrap(), Timestamp::now()).unwrap();
    let desk = start(other.path()).unwrap();
    let mut kim = join(&desk, &code, "Kim");
    kim.share(board("c"));
    // A link that doesn't work changes nothing.
    let sam = join_as(&desk, "wrong", "Sam", sam.app);
    assert!(matches!(sam.app.ended, Some(FromServer::CantJoin { .. })) && sam.app.folder().join("boards/b").exists());
    let code = kim.invite();
    let sam = join_as(&desk, &code, "Sam", sam.app);
    let boards: Vec<String> = sam.app.store(Author::User).list_boards().unwrap().into_iter().map(|b| b.0).collect();
    assert_eq!(boards, ["c"]);
    assert!(!sam.app.folder().join("gone/b").exists() && !sam.app.folder().join("boards/b").exists());
    let said = notices(&sam.app);
    let [What::Removed { unsent: Some(file) }] = &said[..] else { panic!("{said:?}") };
    assert!(std::fs::read_to_string(file).unwrap().contains("> words"));
}

#[test]
fn a_new_link_to_the_same_team_goes_on() {
    for new_person in [false, true] {
        let d = tempfile::tempdir().unwrap();
        let (desk, mut robin, mut sam) = two(d.path());
        robin.share(board("c"));
        sam.read();
        say(&desk, Letter::Closed { conn: sam.conn });
        sam.app.make("b", title("goes on")).unwrap();
        if !new_person {
            robin.ask(Ask::DeleteBoard { id: "c".into() }).unwrap();
        }
        let was = sam.app.me.clone();
        let what = if new_person { Ask::Invite } else { Ask::InviteFor { person: was.clone() } };
        let code = robin.ask(what).unwrap()["code"].as_str().unwrap().to_string();
        let mut sam = join_as(&desk, &code, "Sam", sam.app);
        robin.read();
        assert_eq!((robin.card().title.as_str(), sam.app.waiting(), sam.app.me == was), ("goes on", 0, !new_person));
        assert!(notices(&sam.app).is_empty() && sam.app.folder().join("boards/c").exists() == new_person);
        // One's own change can be taken back, whoever one is now.
        let id = sam.app.mine(0).unwrap();
        let m = sam.app.undo("b", &id).unwrap();
        sam.say(m);
        robin.read();
        assert_eq!(robin.card().title, "a");
    }
}

#[test]
fn a_board_that_always_differs_is_fetched_once() {
    let d = tempfile::tempdir().unwrap();
    let (_desk, mut robin, _sam) = two(d.path());
    robin.make(title("x"));
    let wrong = || FromServer::Checksum { board: "b".into(), seq: 1, sum: "wrong".into() };
    assert_eq!(robin.app.hear(vec![wrong()]), [ToServer::Fetch { board: "b".into() }]);
    assert!(robin.app.hear(vec![wrong(), wrong()]).is_empty());
    assert_eq!(robin.card().title, "x");
}

/// What a server says never leads outside the folder, or ends the app.
#[test]
fn odd_messages_do_nothing() {
    let d = tempfile::tempdir().unwrap();
    let (_desk, mut robin, _sam) = two(d.path());
    let mut ctx = board("b");
    ctx.board.id = "../../out".into();
    let space = Box::new(kanban_core::sync::space::Space::new(ctx, Default::default()));
    let out = || "../out".to_string();
    let odd = vec![
        FromServer::Board { seq: 1, last: None, space, pages: 0, parted: false },
        FromServer::BoardGone { board: out(), by: None },
        FromServer::UnknownBoard { board: out() },
        FromServer::Checksum { board: out(), seq: 1, sum: "x".into() },
        FromServer::Page { board: "b".into(), id: "guide".into(), text: "x".into() },
        FromServer::Reply { number: 77, said: Ok(Value::Null) },
    ];
    assert!(robin.app.hear(odd).is_empty());
    assert!(!robin.app.dir.path().join("out").exists() && !robin.app.dir.path().join("cloud/out").exists());
    // A board nobody has told about before comes as a whole.
    assert_eq!(robin.app.hear(vec![FromServer::Checksum { board: "z".into(), seq: 1, sum: "x".into() }]), [ToServer::Fetch { board: "z".into() }]);
}

#[test]
fn two_pages_and_one_name() {
    let d = tempfile::tempdir().unwrap();
    let (desk, mut robin, mut sam) = two(d.path());
    say(&desk, Letter::Closed { conn: sam.conn });
    sam.app.make("b", write_page("Plan", "sam's\n")).unwrap();
    robin.make(write_page("Plan", "robin's\n"));
    let sam = again(&desk, sam);
    robin.read();
    for app in [&robin.app, &sam.app] {
        let page = |t: &str| std::fs::read_to_string(app.folder().join(format!("boards/b/docs/{t}.md"))).unwrap();
        assert_eq!((page("Plan").as_str(), page("Plan (2)").as_str()), ("robin's\n", "sam's\n"));
    }
    assert_eq!(notices(&sam.app), [What::Renamed { from: "Plan".into(), to: "Plan (2)".into() }]);
}

#[test]
fn what_was_refused_is_said() {
    let d = tempfile::tempdir().unwrap();
    let (desk, mut robin, mut sam) = two(d.path());
    say(&desk, Letter::Closed { conn: sam.conn });
    sam.app.make("b", title("too late")).unwrap();
    let id = sam.app.mine(0).unwrap();
    // Taking back what's refused later isn't worth a second word.
    sam.app.undo("b", &id).unwrap();
    robin.make(Op::RemoveCard { card_id: "a".into() });
    let sam = again(&desk, sam);
    let said = notices(&sam.app);
    let [What::Refused { text, why, .. }] = &said[..] else { panic!("{said:?}") };
    assert_eq!(text, "Renamed “a” to “too late”");
    assert_eq!(sam.app.session.as_ref().unwrap().account().unwrap().reason(why), "Robin deleted “a”");
    assert_eq!(sam.app.waiting(), 0);
}

#[test]
fn a_shared_copy_is_the_same_board() {
    let (d, mine) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (_desk, mut robin, mut sam) = two(d.path());
    let local = Store::open(mine.path().into(), Author::User).unwrap();
    let b = local.create_board("Garden", Preset::Simple).unwrap();
    let column = local.load_board(&b).unwrap().board.columns[0].id.clone();
    for (id, links) in [("k1", vec!["Plan".to_string()]), ("k2", vec![])] {
        let card = kanban_core::model::Card { id: id.into(), links, ..kanban_core::model::Card::new(id, Timestamp::now()) };
        local.execute(&b, Op::AddCard { column_id: column.clone(), index: 0, card }).unwrap();
    }
    local.execute(&b, Op::ArchiveCard { card_id: "k2".into() }).unwrap();
    local.execute(&b, write_page("Plan", "see [[Other]]\n")).unwrap();
    local.execute(&b, write_page("Other", "x\n")).unwrap();
    let before = files(mine.path());
    let asks = share(&local, &b).unwrap();
    let Ask::StartBoard { board, .. } = &asks[0] else { panic!() };
    let id = board.board.id.clone();
    asks.into_iter().for_each(|a| drop(robin.ask(a).unwrap()));
    sam.read();
    let there = sam.app.store(Author::User);
    let (mut a, b2) = (local.load_board(&b).unwrap(), there.load_board(&id).unwrap());
    assert_ne!(id, b);
    let maker = Some(robin.app.me.clone());
    (a.board.columns[0].cards[0].last_moved_who, a.archive[0].card.last_moved_who) = (maker.clone(), maker);
    assert_eq!((&a.board.columns, &a.archive, &a.board.settings, &a.board.name), (&b2.board.columns, &b2.archive, &b2.board.settings, &b2.board.name));
    for page in ["Plan", "Other"] {
        let read = |s: &Store, id: &str| std::fs::read_to_string(s.board_dir(id).join(format!("docs/{page}.md"))).unwrap();
        assert_eq!(read(&local, &b), read(&there, &id));
    }
    assert_eq!(files(mine.path()), before, "the local board stays as it was");
    local.execute(&b, write_page("Much", &"x".repeat(5 << 20))).unwrap();
    local.execute(&b, write_page("Much", &"x".repeat((5 << 20) + 1))).unwrap();
    assert!(share(&local, &b).unwrap_err().contains("“Much”"));
}

fn files(dir: &Path) -> BTreeMap<std::path::PathBuf, Vec<u8>> {
    let mut out = BTreeMap::new();
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        if e.path().is_dir() { out.extend(files(&e.path())) } else { drop(out.insert(e.path(), std::fs::read(e.path()).unwrap_or_default())) }
    }
    out
}

fn at(board: &str, near: &str) -> Spot {
    let caret = Caret { block: 0, at: 1, near: near.into(), typing: true };
    Spot { board: board.into(), on: On::Page { id: "guide".into(), caret: Some(caret) } }
}

impl Pal {
    /// What's said about places, without the rest.
    fn places(&mut self) -> Vec<(String, Option<Spot>)> {
        settle(&self.desk);
        let mut all = Vec::new();
        while let Ok(s) = self.from.try_recv() {
            self.waiting.done(&s);
            if let FromServer::Here { person, spot, .. } = serde_json::from_str(&s.text).unwrap() {
                all.push((person, spot));
            }
        }
        all
    }
    fn here(&self, spot: Option<Spot>, size: usize) {
        say(&self.desk, Letter::Said { conn: self.conn, what: ToServer::Here { spot }, size });
    }
}

#[test]
fn places_are_passed_on_and_forgotten() {
    let d = tempfile::tempdir().unwrap();
    let (desk, mut robin, mut sam) = two(d.path());
    let (me, spot) = (sam.app.me.clone(), at("b", "quite unusual"));
    sam.here(Some(spot.clone()), 100);
    assert_eq!(robin.places(), [(me.clone(), Some(spot.clone()))]);
    assert_eq!(sam.places(), [], "one knows where one is");
    // Someone who comes later hears it at once.
    let code = robin.invite();
    let first = ToServer::Join { format: FORMAT, code, name: "Mika".into(), computer: "PC".into() };
    let (to, from, waiting) = outbox();
    let (done, conn) = oneshot::channel();
    say(&desk, Letter::Open { first, to, done });
    let mut mika = Pal { app: App::default(), desk: desk.clone(), conn: conn.blocking_recv().unwrap(), from, waiting, asked: 0 };
    assert_eq!(mika.places(), [(me.clone(), Some(spot.clone()))]);
    robin.places();
    // Back on a new line before the old one is known to be over.
    let first = sam.conn;
    let mut old = again(&desk, sam);
    say(&desk, Letter::Closed { conn: first });
    let hello = old.app.hello();
    let (to, from, waiting) = outbox();
    let (done, conn) = oneshot::channel();
    say(&desk, Letter::Open { first: hello, to, done });
    let new = Pal { app: App::default(), desk: desk.clone(), conn: conn.blocking_recv().unwrap(), from, waiting, asked: 0 };
    old.here(Some(spot.clone()), 100);
    new.here(Some(at("b", "new")), 100);
    robin.places();
    say(&desk, Letter::Closed { conn: old.conn });
    assert_eq!(robin.places(), [(me.clone(), Some(at("b", "new")))]);
    say(&desk, Letter::Closed { conn: new.conn });
    assert_eq!(robin.places(), [(me, None)]);
    stop(&desk);
    for f in std::fs::read_dir(d.path()).unwrap().filter_map(|f| std::fs::read(f.unwrap().path()).ok()) {
        assert!(!f.windows(13).any(|w| w == b"quite unusual"));
    }
}

#[test]
fn a_place_is_small() {
    let d = tempfile::tempdir().unwrap();
    let (_desk, mut robin, mut sam) = two(d.path());
    sam.here(Some(at("b", "x")), MAX_SPOT + 1);
    sam.here(Some(at("no such board", "x")), 100);
    assert_eq!(robin.places(), []);
    sam.make(title("still there"));
    robin.read();
    assert_eq!(robin.card().title, "still there");
    sam.here(Some(at("b", "x")), MAX_SPOT);
    assert_eq!(robin.places().len(), 1);
    // Someone who's removed isn't anywhere.
    robin.ask(Ask::RemovePerson { id: sam.app.me.clone() }).unwrap();
    sam.here(Some(at("b", "x")), 100);
    assert_eq!(robin.places(), []);
}
