#![allow(clippy::unit_arg)]
use super::*;
use crate::model::{Card, LayoutMode};
use crate::ops::CardPatch;
use crate::ops::test_util::{ctx, now};
use crate::presets::Preset;
use crate::shelf::{Memory, Shelf};
use crate::store::Store;
use crate::sync::change::{Change, Named, Stage};
use crate::sync::referee::{Answer, Numbered, Referee};
use crate::sync::space::Space;
use crate::sync::wire::{FromServer, Person, ToServer};
use tempfile::TempDir;

type Records = HashMap<String, (String, Option<Answer>)>;

/// Robin's folder with one board, and what the server has.
struct Desk {
    dir: TempDir,
    store: Store,
    server: Referee<Memory>,
    records: Records,
    board: String,
}

fn start() -> Space {
    let mut s = Space::new(ctx(), Memory::default());
    for (title, text) in [("Guide", "one\n\ntwo\n\nthree\n"), ("Plan", "see [[Guide]]\n")] {
        let names = [Named { kind: Shelved::Page, name: title.into(), id: format!("id-{}", title.to_lowercase()) }];
        s.play(&write(title, text), &crate::ops::Stamp { by: Author::User, who: None, now: now() }, &names).unwrap();
    }
    s
}

fn desk() -> Desk {
    desk_with(start())
}

fn desk_with(space: Space) -> Desk {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("cloud");
    std::fs::create_dir(&folder).unwrap();
    let a = Account { address: "http://127.0.0.1".into(), me: "robin".into(), team: Team::default(), stopped: None, before: vec![] };
    save_json(&folder.join(ACCOUNT), &a).unwrap();
    let store = open(&dir, Author::User);
    let board = space.ctx.board.id.clone();
    let cloud = store.cloud.as_ref().unwrap();
    cloud.create(&board).unwrap();
    cloud.edit(&board, "robin", |l| Ok(l.replace(space.clone(), 0, None, false, "robin", now()))).unwrap();
    cloud.add(&board).unwrap();
    Desk { dir, store, server: Referee::new(space, 0), records: Records::new(), board }
}

fn open(dir: &TempDir, by: Author) -> Store {
    Store::open_cloud(dir.path().join("cloud"), by, dir.path().join("aside")).unwrap()
}

fn write(title: &str, text: &str) -> Op {
    Op::WriteDoc { title: title.into(), text: Some(text.into()) }
}
fn title(t: &str) -> Op {
    Op::UpdateCard { card_id: "a".into(), patch: CardPatch { title: Some(t.into()), ..Default::default() } }
}
fn card(id: &str) -> Op {
    Op::AddCard { column_id: String::new(), index: 0, card: Card { id: id.into(), ..Card::new(id, now()) } }
}

impl Desk {
    fn cloud(&self) -> &Cloud {
        self.store.cloud.as_ref().unwrap()
    }
    fn folder(&self) -> PathBuf {
        self.store.board_dir(&self.board)
    }
    fn page(&self, title: &str) -> String {
        std::fs::read_to_string(self.folder().join(format!("docs/{title}.md"))).unwrap()
    }
    fn aside(&self) -> Vec<(String, String)> {
        let files = std::fs::read_dir(self.dir.path().join("aside")).into_iter().flatten().flatten();
        let mut v: Vec<_> = files.map(|e| (e.file_name().into_string().unwrap(), std::fs::read_to_string(e.path()).unwrap())).collect();
        v.sort();
        v
    }
    fn waiting(&self) -> Vec<Change> {
        self.cloud().look(&self.board, "robin", |l| l.mirror.pending.clone()).unwrap()
    }
    /// The server decides about `c`.
    fn take(&mut self, c: Change, who: &str) -> Answer {
        let id = c.id.clone();
        let a = self.server.take(c, who, now(), &self.records);
        self.records.insert(id, (who.into(), Some(a.clone())));
        a
    }
    /// Sam does something that the server takes.
    fn sam(&mut self, op: Op) -> Numbered {
        let mut sam = crate::sync::mirror::Mirror::open("sam", self.server.space.clone(), self.server.seq, vec![]);
        let c = sam.make(op, Author::User, now()).unwrap();
        match self.take(c, "sam") {
            Answer::Done { numbered, .. } => *numbered,
            a => panic!("{a:?}"),
        }
    }
    fn hear(&self, n: &[Numbered]) {
        self.cloud().edit(&self.board, "robin", |l| Ok(l.hear(n).unwrap())).unwrap();
    }
    /// Everything that waits goes to the server, and comes back with its answer.
    fn send(&mut self) {
        for c in self.cloud().edit(&self.board, "robin", |l| Ok(l.mirror.to_send(true))).unwrap() {
            let (id, a) = (c.id.clone(), self.take(c, "robin"));
            self.cloud().edit(&self.board, "robin", |l| {
                if let Answer::Done { numbered, .. } = &a {
                    l.hear(std::slice::from_ref(numbered)).unwrap();
                }
                l.mirror.answered(&id, &a);
                Ok(())
            }).unwrap();
        }
    }
    /// The files are what's shown, also for a program that starts now.
    fn files_fit(&self) {
        let again = open(&self.dir, Author::User);
        let notices = self.cloud().notices().unwrap().len();
        for s in [&self.store, &again] {
            s.cloud.as_ref().unwrap().look(&self.board, "robin", |l| {
                let shown = &l.mirror.shown;
                let disk = s.load_board(&self.board).unwrap();
                assert_eq!((&disk.board, &disk.archive), (&shown.ctx.board, &shown.ctx.archive));
                let titles: Vec<&String> = shown.shelf.pages.keys().collect();
                assert_eq!(crate::ops::docs::list_docs(&self.folder().join("docs")).unwrap().iter().collect::<Vec<_>>(), titles);
                titles.iter().for_each(|t| assert_eq!(self.page(t), shown.shelf.pages[*t]));
            }).unwrap();
        }
        assert_eq!(self.cloud().notices().unwrap().len(), notices, "{:?}", self.cloud().notices());
    }
}

#[test]
fn a_change_shows_and_waits() {
    let d = desk();
    let e = d.store.execute(&d.board, title("x")).unwrap();
    assert_eq!((e.text.as_str(), e.who.as_deref(), e.write_id.as_str()), ("Renamed “a” to “x”", Some("robin"), d.store.write_id()));
    d.store.execute(&d.board, write("New", "n\n")).unwrap();
    let other = open(&d.dir, Author::Claude);
    assert_eq!(other.load_board(&d.board).unwrap().board.columns[0].cards[0].title, "x");
    let log = other.activity(&d.board).unwrap();
    assert_eq!(log.iter().map(|e| e.text.as_str()).collect::<Vec<_>>(), ["Renamed “a” to “x”", "Created doc New"]);
    assert_eq!(d.page("New"), "n\n");
    d.files_fit();
}

#[test]
fn what_comes_back_is_there_once() {
    let mut d = desk();
    for i in 0..5 {
        d.store.execute(&d.board, title(&format!("t{i}"))).unwrap();
    }
    let news = d.sam(write("Guide", "ONE\n\ntwo\n\nthree\n"));
    d.hear(&[news]);
    d.send();
    assert!(d.waiting().is_empty());
    assert_eq!(d.page("Guide"), "ONE\n\ntwo\n\nthree\n");
    let log = open(&d.dir, Author::User).activity(&d.board).unwrap();
    assert_eq!(log.iter().map(|e| e.who.as_deref().unwrap()).collect::<Vec<_>>(), ["sam", "robin", "robin", "robin", "robin", "robin"]);
    d.files_fit();
}

#[test]
fn many_changes_are_loaded_again() {
    let mut d = desk();
    let news: Vec<Numbered> = (0..250).map(|i| d.sam(card(&format!("s{i}")))).collect();
    news.chunks(30).for_each(|n| d.hear(n));
    let again = open(&d.dir, Author::User);
    again.cloud.as_ref().unwrap().look(&d.board, "robin", |l| {
        assert_eq!((l.mirror.seq, l.heard.len(), l.snapshot), (250, 250, 240));
        assert_eq!(l.mirror.confirmed.checksum(), d.server.space.checksum());
        assert_eq!(l.last.as_ref(), Some(&news[249].entry.id));
    }).unwrap();
    d.files_fit();
}

#[test]
fn one_program_reads_a_board_once() {
    let mut d = desk();
    let cloud = || Cloud { loaded: shared(&d.dir.path().join("cloud")), ..Cloud::new(d.dir.path().join("cloud"), d.dir.path().join("aside")) };
    let (window, line) = (cloud(), cloud());
    let first = window.activity(&d.board).unwrap().len();
    let heard = d.folder().join("sync/heard.jsonl");
    let n = d.sam(title("from Sam"));
    line.edit(&d.board, "robin", |l| Ok(l.hear(&[n]).unwrap())).unwrap();
    // Not read from here again, or it would miss something.
    std::fs::write(&heard, "").unwrap();
    assert_eq!(window.activity(&d.board).unwrap().len(), first + 1);
    // Nobody uses it any more: it's read afresh.
    drop((window, line));
    assert_eq!(shared(&d.dir.path().join("cloud")).lock().unwrap().len(), 0);
}

#[test]
fn two_programs_and_the_line() {
    let mut d = desk();
    let news: Vec<Numbered> = (0..60).map(|i| d.sam(card(&format!("s{i}")))).collect();
    std::thread::scope(|s| {
        for by in [Author::User, Author::Claude] {
            let (dir, board) = (&d.dir, &d.board);
            s.spawn(move || {
                let store = open(dir, by);
                for i in 0..60 {
                    store.execute(board, card(&format!("{}{i}", if by == Author::User { "u" } else { "c" }))).unwrap();
                }
            });
        }
        let d = &d;
        s.spawn(move || news.chunks(7).for_each(|n| d.hear(n)));
    });
    assert_eq!(d.store.load_board(&d.board).unwrap().board.columns[0].cards.len(), 2 + 180);
    assert_eq!(d.waiting().len(), 120);
    d.files_fit();
    d.send();
    d.cloud().look(&d.board, "robin", |l| assert_eq!(l.mirror.shown.checksum(), d.server.space.checksum())).unwrap();
}

/// The program stops after every possible write, and each time another program finds all of it or nothing.
#[test]
fn stopped_at_every_point() {
    let busy = |d: &mut Desk| -> Result<(), StoreError> {
        let board = d.board.clone();
        d.store.execute(&board, title("mine"))?;
        d.store.execute(&board, write("Guide", "one\n\ntwo\n\nTHREE\n"))?;
        let op = Op::RenameDoc { from: "Plan".into(), to: "plan".into() };
        d.store.execute(&board, op)?;
        let first = d.waiting()[0].clone();
        let sent = d.cloud().edit(&board, "robin", |l| Ok(l.mirror.to_send(false)))?;
        assert_eq!(sent[0].id, first.id);
        let a = d.take(first.clone(), "robin");
        let Answer::Done { numbered, .. } = &a else { panic!() };
        let sam = d.sam(write("Guide", "ONE\n\ntwo\n\nthree\n"));
        d.cloud().edit(&board, "robin", |l| Ok(l.hear(&[(**numbered).clone(), sam.clone()]).unwrap()))?;
        d.cloud().edit(&board, "robin", |l| Ok(drop(l.mirror.answered(&first.id, &a))))?;
        let space = d.server.space.clone();
        d.cloud().edit(&board, "robin", |l| Ok(l.replace(space, 2, Some(sam.entry.id.clone()), false, "robin", now())))
    };
    let mut points = 0;
    for stop in 0.. {
        let mut d = desk();
        d.cloud().stop.store(stop, std::sync::atomic::Ordering::Relaxed);
        let done = busy(&mut d).is_ok();
        let again = open(&d.dir, Author::User);
        again.cloud.as_ref().unwrap().look(&d.board, "robin", |l| {
            // Once made, each of the three counts, whether it waits or has come back.
            let shown = &l.mirror.shown;
            let named = shown.ctx.board.columns[0].cards[0].title == "mine";
            let wrote = shown.shelf.page("Guide").unwrap().contains("THREE");
            let renamed = shown.shelf.pages.contains_key("plan");
            assert!(named >= wrote && wrote >= renamed, "{stop}: {named} {wrote} {renamed}");
            // One that has come back isn't put on the board a second time.
            assert!(l.mirror.pending.iter().all(|c| !l.mirror.log.contains_key(&c.id) || !matches!(c.stage, Stage::Waiting | Stage::Sent)), "{stop}");
            assert_eq!(l.activity("robin").iter().filter(|e| e.text.starts_with("Renamed “a”")).count(), named as usize, "{stop}");
        }).unwrap();
        drop(std::mem::replace(&mut d.store, again));
        d.files_fit();
        assert!(d.cloud().notices().unwrap().is_empty(), "{stop}: {:?}", d.cloud().notices());
        if done {
            break;
        }
        points += 1;
    }
    assert!(points > 25, "{points}");
}

#[test]
fn an_edit_from_outside_is_kept() {
    let mut d = desk();
    let docs = d.folder().join("docs");
    std::fs::write(docs.join("Guide.md"), "from outside").unwrap();
    let news = d.sam(write("Guide", "ONE\n\ntwo\n\nthree\n"));
    d.hear(&[news]);
    assert_eq!(d.page("Guide"), "ONE\n\ntwo\n\nthree\n");
    assert_eq!(d.aside(), [("Guide.md".into(), "from outside".into())]);
    // While the app was closed: a page, a new one, and the board itself.
    std::fs::write(docs.join("Guide.md"), "again").unwrap();
    std::fs::write(docs.join("Dropped.md"), "dropped").unwrap();
    let mut board = d.store.load_board(&d.board).unwrap().board;
    board.name = "Changed".into();
    save_json(&d.folder().join("board.json"), &board).unwrap();
    let again = open(&d.dir, Author::User);
    again.activity(&d.board).unwrap();
    assert_eq!(d.page("Guide"), "ONE\n\ntwo\n\nthree\n");
    assert!(!docs.join("Dropped.md").exists() && again.load_board(&d.board).unwrap().board.name != "Changed");
    let aside = d.aside();
    assert_eq!(aside.len(), 4, "{aside:?}");
    assert!(aside.contains(&("Guide (2).md".into(), "again".into())) && aside.contains(&("Dropped.md".into(), "dropped".into())));
    assert_eq!(d.cloud().notices().unwrap().iter().filter(|n| matches!(n.what, What::MovedAside { .. })).count(), 4);
    d.files_fit();
}

#[test]
fn undo_reaches_back_after_a_restart() {
    let mut d = desk();
    d.store.execute(&d.board, title("mine")).unwrap();
    d.send();
    let news = d.sam(write("Guide", "sam\n"));
    d.hear(std::slice::from_ref(&news));
    let again = open(&d.dir, Author::User);
    let last = again.last_undoable(&d.board, Author::User, None).unwrap().unwrap();
    assert_eq!(last.text, "Renamed “a” to “mine”", "only one's own");
    let name = || again.load_board(&d.board).unwrap().board.columns[0].cards[0].title.clone();
    let u = again.undo(&d.board, &last.id).unwrap();
    assert_eq!((name(), u.text.as_str()), ("a".into(), "Undid: Renamed “a” to “mine”"));
    let r = again.last_redoable(&d.board, Author::User, None).unwrap().unwrap();
    again.undo(&d.board, &r.id).unwrap();
    assert_eq!(name(), "mine");
    // Undoing the change itself takes back the redo.
    again.undo(&d.board, &last.id).unwrap();
    assert_eq!(name(), "a");
    d.send();
    assert_eq!(d.server.space.ctx.board.columns[0].cards[0].title, "a");
    // Someone else's change can be taken back when it's asked for.
    d.store.undo(&d.board, &news.entry.id).unwrap();
    assert_eq!(d.page("Guide"), "one\n\ntwo\n\nthree\n");
}

#[test]
fn my_layout_stays_mine() {
    let mut d = desk();
    let layout = Layout { mode: LayoutMode::Wrap, ..Default::default() };
    let e = d.store.execute(&d.board, Op::SetLayout { layout }).unwrap();
    assert!(d.waiting().is_empty() && e.inverse.is_some());
    let mode = |s: &Store| s.load_board(&d.board).unwrap().board.layout.mode;
    let again = open(&d.dir, Author::User);
    again.execute(&d.board, title("x")).unwrap();
    assert_eq!((mode(&d.store), mode(&again)), (LayoutMode::Wrap, LayoutMode::Wrap));
    let news = d.sam(card("s"));
    d.hear(&[news]);
    assert_eq!(d.store.load_board(&d.board).unwrap().board.layout.mode, LayoutMode::Wrap);
    d.files_fit();
}

#[test]
fn boards_need_the_server() {
    let d = desk();
    assert!(matches!(d.store.create_board("x", Preset::Simple), Err(StoreError::NeedsServer)));
    assert!(matches!(d.store.delete_board(&d.board), Err(StoreError::NeedsServer)));
    assert!(matches!(d.store.execute(&d.board, Op::RemoveFile { name: "a.png".into() }), Err(StoreError::Refused(_))));
    d.store.move_board(&d.board, 0).unwrap();
    assert!(matches!(d.store.execute("nope", title("x")), Err(StoreError::BoardNotFound(_))));
    assert!(!d.store.board_dir("nope").exists());
}

#[test]
fn a_copy_on_this_computer_is_my_own() {
    let mut s = start();
    let comment = |id: &str, who: Option<&str>| crate::model::Comment { id: id.into(), author: Author::User, text: "hi".into(), at: now(), who: who.map(String::from) };
    let card = &mut s.ctx.board.columns[0].cards[0];
    card.people = vec!["sam".into(), "robin".into()];
    card.last_moved_who = Some("sam".into());
    card.comments = vec![comment("1", Some("sam")), comment("2", Some("robin")), comment("3", None)];
    let (gone, id) = (card.clone(), s.ctx.board.id.clone());
    s.ctx.archive = vec![crate::model::ArchivedCard { card: Card { id: "old".into(), ..gone }, archived_at: now(), from_column_id: "c".into(), from_column_name: "c".into() }];
    let d = desk_with(s);
    let sam = Person { id: "sam".into(), name: "Sam".into(), color: "green".into(), owner: false, gone: false };
    let mut account = d.store.account().unwrap().unwrap();
    account.team.people = vec![sam];
    save_json(&d.dir.path().join("cloud").join(ACCOUNT), &account).unwrap();
    let before = tree(&d.store.board_dir(&id));
    let was = d.store.load_board(&id).unwrap();

    let local = Store::open(d.dir.path().join("mine"), Author::User).unwrap();
    let new = keep(&d.store, &id, &local).unwrap();
    assert_ne!(new, id);
    assert_eq!(local.list_boards().unwrap(), [(new.clone(), was.board.name.clone())]);
    let mine = local.load_board(&new).unwrap();
    for (c, was) in [(&mine.board.columns[0].cards[0], &was.board.columns[0].cards[0]), (&mine.archive[0].card, &was.archive[0].card)] {
        assert_eq!((&c.id, &c.title, &c.description), (&was.id, &was.title, &was.description));
        assert_eq!(c.comments.iter().map(|c| c.text.as_str()).collect::<Vec<_>>(), ["Sam: hi", "hi", "hi"]);
        assert!(c.people.is_empty() && c.last_moved_who.is_none() && c.comments.iter().all(|c| c.who.is_none()));
    }
    for page in ["Guide", "Plan"] {
        assert_eq!(std::fs::read(crate::ops::docs::doc_path(&mine.docs_dir, page)).unwrap(), std::fs::read(crate::ops::docs::doc_path(&was.docs_dir, page)).unwrap());
    }
    // It goes back as a board like any other.
    assert!(share(&local, &new).unwrap().len() == 4);
    assert_eq!((tree(&d.store.board_dir(&id)), d.store.load_board(&id).unwrap()), (before, was));
    // Not into the team's own folder.
    assert!(matches!(keep(&d.store, &id, &d.store), Err(StoreError::NeedsServer)));
    assert_eq!(std::fs::read_dir(d.dir.path().join("cloud").join("boards")).unwrap().count(), 1);
}

#[test]
fn i_am_told_when_i_get_a_card() {
    let mut d = desk();
    let mut s = Session::open(d.dir.path().join("cloud"), d.dir.path().join("aside")).unwrap().unwrap();
    let gives = |id: &str, people: &[&str]| Op::UpdateCard { card_id: id.into(), patch: CardPatch { people: Some(people.iter().map(|p| p.to_string()).collect()), ..Default::default() } };
    let mine = |id: &str| Op::AddCard { column_id: String::new(), index: 0, card: Card { id: id.into(), people: vec!["robin".into()], ..Card::new(id, now()) } };
    let told = |d: &Desk| -> Vec<(String, String, Option<String>)> {
        let all = d.cloud().notices().unwrap().into_iter();
        all.map(|n| match n.what {
            What::Given { card, title, by, .. } => (card, title, by),
            w => panic!("{w:?}"),
        })
        .collect()
    };
    let mut hear = |d: &Desk, n: Numbered| drop(s.hear(vec![FromServer::News { board: d.board.clone(), numbered: Box::new(n) }]).unwrap());
    let sam = Some("sam".to_string());
    let column = d.server.space.ctx.board.columns[0].id.clone();
    let there = |op| if let Op::AddCard { index, card, .. } = op { Op::AddCard { column_id: column.clone(), index, card } } else { panic!() };
    let title = d.server.space.card_title("a").unwrap();

    let first = d.sam(gives("a", &["sam", "robin"]));
    hear(&d, first.clone());
    assert_eq!(told(&d), [("a".to_string(), title, sam.clone())]);
    hear(&d, first);
    // I had it already.
    let n = d.sam(gives("a", &["robin"]));
    hear(&d, n);
    assert_eq!(told(&d).len(), 1);
    let n = d.sam(there(mine("n")));
    hear(&d, n);
    let n = d.sam(Op::Batch { ops: vec![there(mine("m")), gives("a", &[])] });
    hear(&d, n);
    assert_eq!(told(&d)[1..], [("n".to_string(), "n".to_string(), sam.clone()), ("m".into(), "m".into(), sam)]);
    // What I and my AI do isn't news.
    for by in [Author::User, Author::Claude] {
        let mut me = crate::sync::mirror::Mirror::open("robin", d.server.space.clone(), d.server.seq, vec![]);
        let c = me.make(gives("a", if by == Author::User { &["robin"] } else { &["robin", "sam"] }), by, now()).unwrap();
        let Answer::Done { numbered, .. } = d.take(c, "robin") else { panic!() };
        hear(&d, *numbered);
    }
    assert_eq!(told(&d).len(), 3);
}

impl Desk {
    /// What waits goes to the server, and what it can't take is said.
    fn asks(&mut self) {
        let mut s = Session::open(self.dir.path().join("cloud"), self.dir.path().join("aside")).unwrap().unwrap();
        let sent = self.cloud().edit(&self.board, "robin", |l| Ok(l.mirror.to_send(true))).unwrap();
        for c in sent {
            let (id, answer) = (c.id.clone(), self.take(c, "robin"));
            let news = match &answer {
                Answer::Done { numbered, .. } => Some(FromServer::News { board: self.board.clone(), numbered: numbered.clone() }),
                _ => None,
            };
            s.hear(news.into_iter().chain([FromServer::Answer { board: self.board.clone(), id, answer }]).collect()).unwrap();
        }
    }
    fn only(&self) -> Notice {
        let mut all = self.cloud().notices().unwrap();
        assert_eq!(all.len(), 1, "{all:?}");
        all.remove(0)
    }
    /// What the server has, once everything is sent.
    fn both_same(&mut self) {
        self.asks();
        assert!(self.waiting().is_empty());
        self.cloud().look(&self.board, "robin", |l| assert_eq!(l.mirror.shown.checksum(), self.server.space.checksum())).unwrap();
        assert!(self.cloud().notices().unwrap().is_empty(), "{:?}", self.cloud().notices());
        self.files_fit();
    }
}

#[test]
fn bringing_back_keeps_my_change() {
    let gone: [(&[Op], Op); 3] = [
        (&[Op::RemoveCard { card_id: "a".into() }], title("mine")),
        (&[Op::ArchiveCard { card_id: "a".into() }], title("mine")),
        (&[Op::WriteDoc { title: "Guide".into(), text: None }], Op::RenameDoc { from: "Guide".into(), to: "Ours".into() }),
    ];
    for (theirs, mine) in gone {
        let mut d = desk();
        d.store.execute(&d.board, mine.clone()).unwrap();
        for op in theirs {
            let n = d.sam(op.clone());
            d.hear(&[n]);
        }
        d.asks();
        let n = d.only();
        assert!(matches!(&n.what, What::Refused { why: Refusal::Gone { .. }, .. }), "{n:?}");
        assert_eq!(n.ways(), [Settle::BringBack, Settle::Drop]);
        d.store.settle(&n.id, Settle::BringBack).unwrap();
        assert_eq!(d.waiting().len(), theirs.len() + 1);
        if matches!(mine, Op::RenameDoc { .. }) {
            assert_eq!(d.page("Ours"), "one\n\ntwo\n\nthree\n");
        } else {
            let ctx = d.store.load_board(&d.board).unwrap();
            assert_eq!(ctx.board.columns[0].cards[0].title, "mine");
        }
        let log = d.store.activity(&d.board).unwrap();
        assert!(log.iter().rev().take(theirs.len() + 1).all(|e| e.who.as_deref() == Some("robin")));
        d.both_same();
    }
}

#[test]
fn bringing_back_says_what_it_replaces() {
    let mut d = desk();
    d.store.execute(&d.board, title("mine")).unwrap();
    for op in [title("Sam's"), Op::RemoveCard { card_id: "a".into() }] {
        let n = d.sam(op);
        d.hear(&[n]);
    }
    d.asks();
    d.store.settle(&d.only().id, Settle::BringBack).unwrap();
    let n = d.only();
    assert!(matches!(&n.what, What::Replaced { replaced, .. } if replaced.value.title.as_deref() == Some("Sam's")), "{n:?}");
    d.store.settle(&n.id, Settle::Theirs).unwrap();
    assert_eq!(d.store.load_board(&d.board).unwrap().board.columns[0].cards[0].title, "Sam's");
    d.both_same();
}

#[test]
fn a_message_can_be_put_back() {
    let mut d = desk();
    d.store.execute(&d.board, write("Guide", "one\n\nMINE\n\nthree\n")).unwrap();
    let n = d.sam(write("Guide", "one\n\nSAM\n\nthree\n"));
    d.hear(&[n]);
    d.asks();
    let n = d.only();
    d.store.settle(&n.id, Settle::Theirs).unwrap();
    d.store.ask_again(&n).unwrap();
    assert_eq!(d.only(), n);
    d.store.settle(&n.id, Settle::Mine).unwrap();
    assert_eq!(d.page("Guide"), "one\n\nMINE\n\nthree\n");
}

#[test]
fn places_with_odd_boards_are_dropped() {
    let d = desk();
    let here = |board: &str| FromServer::Here { computer: "c".into(), person: "sam".into(), spot: Some(crate::sync::wire::Spot { board: board.into(), on: crate::sync::wire::On::Board }) };
    let heard = session(&d).hear(vec![here("../x"), here(&d.board)]).unwrap();
    assert_eq!(heard.places.len(), 1);
}

#[test]
fn what_is_gone_for_good_is_said() {
    let mut d = desk();
    d.store.execute(&d.board, title("mine")).unwrap();
    for op in [Op::ArchiveCard { card_id: "a".into() }, Op::PurgeArchived { card_id: "a".into() }] {
        let n = d.sam(op);
        d.hear(&[n]);
    }
    d.asks();
    let n = d.only();
    assert_eq!(d.store.settle(&n.id, Settle::BringBack).unwrap_err().to_string(), "That can't be brought back any more");
    assert_eq!(d.only().id, n.id);
    d.store.settle(&n.id, Settle::Drop).unwrap();
    d.both_same();
}

#[test]
fn a_refused_one_can_be_tried_again() {
    let mut d = desk();
    d.store.execute(&d.board, Op::RemoveCard { card_id: "a".into() }).unwrap();
    let n = d.sam(title("new"));
    d.hear(&[n]);
    d.asks();
    let n = d.only();
    assert!(matches!(&n.what, What::Refused { why: Refusal::ChangedSince { .. }, change, .. } if change.deletes()), "{n:?}");
    assert!(d.store.settle(&n.id, Settle::Mine).is_err());
    d.store.settle(&n.id, Settle::Again).unwrap();
    assert!(d.store.load_board(&d.board).unwrap().board.find_card("a").is_none());
    d.both_same();
}

#[test]
fn a_version_is_never_lost() {
    for (how, want) in [
        (Settle::Theirs, "new\n\none\n\nSAM\n\nthree\n"),
        (Settle::Mine, "new\n\none\n\nMINE\n\nthree\n"),
        (Settle::Both, "new\n\none\n\nSAM\n\nMINE\n\nthree\n"),
    ] {
        let mut d = desk();
        d.store.execute(&d.board, write("Guide", "one\n\nMINE\n\nthree\n")).unwrap();
        for text in ["one\n\nSAM\n\nthree\n", "new\n\none\n\nSAM\n\nthree\n"] {
            let n = d.sam(write("Guide", text));
            d.hear(&[n]);
        }
        d.asks();
        d.store.settle(&d.only().id, how).unwrap();
        assert_eq!(d.page("Guide"), want, "{how:?}");
        d.both_same();
    }
}

#[test]
fn theirs_only_if_it_still_fits() {
    for third in [false, true] {
        let mut d = desk();
        d.store.execute(&d.board, title("mine")).unwrap();
        let n = d.sam(title("theirs"));
        d.hear(&[n]);
        d.asks();
        let n = d.only();
        assert!(matches!(&n.what, What::Replaced { .. }));
        if third {
            let s = d.sam(title("third"));
            d.hear(&[s]);
            let e = d.store.settle(&n.id, Settle::Theirs).unwrap_err();
            assert_eq!(e.to_string(), "It was changed again since");
            assert_eq!(d.only().id, n.id);
            d.store.settle(&n.id, Settle::Mine).unwrap();
        } else {
            d.store.settle(&n.id, Settle::Theirs).unwrap();
        }
        let want = if third { "third" } else { "theirs" };
        assert_eq!(d.store.load_board(&d.board).unwrap().board.columns[0].cards[0].title, want);
        d.both_same();
    }
}

#[test]
fn dealt_with_stays_so() {
    let d = desk();
    let tell = |from: &str| d.cloud().tell(None, What::Renamed { from: from.into(), to: "x".into() }).unwrap();
    tell("a");
    tell("b");
    let first = d.cloud().notices().unwrap().remove(0);
    // Another program adds one meanwhile.
    let other = open(&d.dir, Author::Claude);
    std::thread::scope(|s| {
        s.spawn(|| (0..20).for_each(|_| other.cloud.as_ref().unwrap().tell(None, What::Renamed { from: "c".into(), to: "x".into() }).unwrap()));
        s.spawn(|| d.store.settle(&first.id, Settle::Drop).unwrap());
    });
    let left = open(&d.dir, Author::User).notices().unwrap();
    assert_eq!(left.len(), 21);
    assert!(left.iter().all(|n| n.id != first.id));
    d.store.settle(&first.id, Settle::Drop).unwrap();
}

#[test]
fn what_waits_is_known() {
    let mut d = desk();
    assert_eq!(d.store.waiting().unwrap(), []);
    d.store.execute(&d.board, title("x")).unwrap();
    d.store.execute(&d.board, title("y")).unwrap();
    let all = open(&d.dir, Author::User).waiting().unwrap();
    assert_eq!(all.iter().map(|w| (w.board.as_str(), w.text.as_str())).collect::<Vec<_>>(), [(d.board.as_str(), "Renamed “a” to “x”"), (d.board.as_str(), "Renamed “x” to “y”")]);
    d.asks();
    assert_eq!(d.store.waiting().unwrap(), []);
}

#[test]
fn nothing_changes_while_stopped() {
    let d = desk();
    let e = d.store.execute(&d.board, title("x")).unwrap();
    let a = Account { stopped: Some(Stopped::ServerTooOld), ..d.cloud().account().unwrap() };
    d.cloud().set_account(&a).unwrap();
    assert!(matches!(d.store.execute(&d.board, title("y")), Err(StoreError::ReadOnly(_))));
    assert!(matches!(d.store.undo(&d.board, &e.id), Err(StoreError::ReadOnly(_))));
    assert_eq!((d.store.load_board(&d.board).unwrap().board.columns[0].cards[0].title.as_str(), d.waiting().len()), ("x", 1));
}

#[test]
fn too_much_is_said_at_once() {
    let d = desk();
    let batch = Op::Batch { ops: vec![title("y"); crate::sync::wire::MAX_PARTS + 1] };
    for op in [write("Guide", &"x".repeat(crate::sync::wire::MAX_PAGE + 1)), batch] {
        assert!(matches!(d.store.execute(&d.board, op), Err(StoreError::Refused(_))));
    }
    assert!(d.waiting().is_empty());
    d.files_fit();
}

#[test]
fn a_server_back_on_a_backup_gets_mine_again() {
    let mut d = desk();
    let (old, records) = (d.server.space.clone(), d.records.clone());
    let sam = d.sam(card("s"));
    d.hear(&[sam]);
    d.store.execute(&d.board, title("mine")).unwrap();
    d.send();
    d.store.execute(&d.board, write("Guide", "mine too\n")).unwrap();
    (d.server, d.records) = (Referee::new(old.clone(), 0), records);
    d.cloud().edit(&d.board, "robin", |l| Ok(l.replace(old, 0, None, true, "robin", now()))).unwrap();
    assert_eq!(d.waiting().iter().map(|c| c.stage).collect::<Vec<_>>(), [Stage::Sent, Stage::Waiting]);
    assert_eq!(d.store.load_board(&d.board).unwrap().board.columns[0].cards[0].title, "mine");
    let log = d.store.activity(&d.board).unwrap();
    assert!(log[0].who.as_deref() == Some("sam") && log[0].inverse.is_none() && log.len() == 3, "{log:?}");
    d.send();
    d.cloud().look(&d.board, "robin", |l| assert_eq!(l.mirror.shown.checksum(), d.server.space.checksum())).unwrap();
    assert_eq!(d.server.space.shelf.page("Guide").unwrap(), "mine too\n");
    d.files_fit();
}

#[test]
fn old_history_goes() {
    let mut d = desk();
    let news: Vec<Numbered> = (0..5).map(|i| d.sam(title(&format!("{i}")))).collect();
    d.hear(&news);
    let later = now() + SignedDuration::from_hours(1);
    assert_eq!(d.cloud().edit(&d.board, "robin", |l| Ok(l.trim(later, 2))).unwrap(), 3);
    let again = open(&d.dir, Author::User);
    assert_eq!(again.activity(&d.board).unwrap().len(), 2);
    again.cloud.as_ref().unwrap().look(&d.board, "robin", |l| assert_eq!(l.mirror.confirmed.checksum(), d.server.space.checksum())).unwrap();
}

fn tree(dir: &Path) -> Vec<String> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let name = e.file_name().into_string().unwrap();
        if e.path().is_dir() { out.extend(tree(&e.path()).iter().map(|n| format!("{name}/{n}"))) } else { out.push(name) }
    }
    out.sort();
    out
}

/// The list was written down before cloud folders existed.
#[test]
fn a_local_folder_is_as_before() {
    let dir = tempfile::tempdir().unwrap();
    let s = Store::open(dir.path().into(), Author::User).unwrap();
    let b = s.create_board("P", Preset::Simple).unwrap();
    s.execute(&b, card("k")).unwrap();
    s.execute(&b, write("Page", "x\n")).unwrap();
    s.execute(&b, Op::ArchiveCard { card_id: "k".into() }).unwrap();
    let last = s.last_undoable(&b, Author::User, None).unwrap().unwrap();
    s.undo(&b, &last.id).unwrap();
    let files = ["activity.jsonl", "archive.json", "archive.json.bak", "board.json", "board.json.bak", "board.lock", "docs/Page.md"];
    let mut expected: Vec<String> = files.iter().map(|f| format!("boards/{b}/{f}")).collect();
    expected.extend(["activity.jsonl", "boards.json", "boards.json.bak", "boards.lock"].map(String::from));
    expected.sort();
    assert_eq!(tree(dir.path()), expected);
}

/// By hand: cargo test --release -p kanban-core how_long -- --ignored --nocapture
#[test]
#[ignore = "measures; run by hand in release"]
fn how_long_it_takes() {
    let mut s = start();
    let stamp = crate::ops::Stamp { by: Author::User, who: None, now: now() };
    for i in 0..1000 {
        s.play(&card(&format!("k{i}")), &stamp, &[]).unwrap();
    }
    for i in 0..200 {
        let names = [Named { kind: Shelved::Page, name: format!("P{i}"), id: format!("p{i}") }];
        s.play(&write(&format!("P{i}"), &"some words\n\n".repeat(1700)), &stamp, &names).unwrap();
    }
    let median = |f: &mut dyn FnMut(usize)| {
        let mut t: Vec<_> = (0..40).map(|i| { let t = std::time::Instant::now(); f(i); t.elapsed() }).collect();
        t.sort();
        (t[20], t[39])
    };
    let mut d = desk_with(s.clone());
    let local = tempfile::tempdir().unwrap();
    let l = Store::open(local.path().into(), Author::User).unwrap();
    let b = l.create_board("P", Preset::Simple).unwrap();
    save_json(&l.board_dir(&b).join("board.json"), &crate::model::Board { id: b.clone(), ..s.ctx.board.clone() }).unwrap();
    s.shelf.pages.iter().for_each(|(t, x)| drop(l.execute(&b, write(t, x)).unwrap()));
    let page = |i: usize| write("P7", &format!("{i}\n\n{}", "some words\n\n".repeat(1700)));
    println!("card, local {:?}", median(&mut |i| drop(l.execute(&b, title(&format!("{i}"))).unwrap())));
    println!("card, cloud {:?}", median(&mut |i| drop(d.store.execute(&d.board, title(&format!("{i}"))).unwrap())));
    println!("page, local {:?}", median(&mut |i| drop(l.execute(&b, page(i)).unwrap())));
    println!("page, cloud {:?}", median(&mut |i| drop(d.store.execute(&d.board, page(i)).unwrap())));
    let one: Vec<Numbered> = (0..40).map(|i| d.sam(title(&format!("s{i}")))).collect();
    println!("one heard {:?}", median(&mut |i| d.hear(&one[i..=i])));
    let many: Vec<Vec<Numbered>> = (0..40).map(|i| (0..50).map(|j| d.sam(if j % 5 == 0 { write(&format!("P{j}"), &format!("{i}\n")) } else { title(&format!("m{i} {j}")) })).collect()).collect();
    println!("50 heard {:?}", median(&mut |i| d.hear(&many[i])));
    let t = std::time::Instant::now();
    open(&d.dir, Author::User).activity(&d.board).unwrap();
    println!("loaded in {:?}", t.elapsed());
}

#[test]
fn only_safe_addresses() {
    let join = |link: &str| Session::join(link, " Sam ", "PC").map(|(a, m)| {
        let crate::sync::wire::ToServer::Join { code, name, .. } = m else { panic!() };
        assert_eq!(name, "Sam");
        (a, code)
    });
    let ok = |a: &str| Ok((a.to_string(), "ab12".to_string()));
    for link in ["https://puffling.example/join/ab12", "  HTTPS://puffling.example/join/ab12/?x=1 \n", "puffling.example/join/ab12"] {
        assert_eq!(join(link), ok("https://puffling.example"), "{link}");
    }
    assert_eq!(join("https://example.com:8443/team/join/ab12"), ok("https://example.com:8443/team"));
    for here in ["http://127.0.0.1:4321", "http://localhost", "http://[::1]:80"] {
        assert_eq!(join(&format!("{here}/join/ab12")), ok(here));
    }
    for bad in ["http://example.com/join/ab12", "http://127.0.0.1.example.com/join/ab12", "http://localhost@example.com/join/ab12", "ftp://example.com/join/ab12", "https:///join/ab12", "https://example.com/join/", "hello"] {
        assert!(join(bad).is_err(), "{bad}");
    }
}

#[test]
fn what_waits_for_a_deleted_board_is_kept_for_a_month() {
    let d = desk();
    d.store.execute(&d.board, write("Guide", "waited\n")).unwrap();
    d.cloud().leave(&d.board, "robin").unwrap();
    assert!(!d.folder().exists() && d.store.list_boards().unwrap().is_empty());
    let day = |n: i64| Timestamp::now() + SignedDuration::from_hours(24 * n);
    d.cloud().forget_gone(day(29)).unwrap();
    assert!(d.aside().is_empty());
    d.cloud().forget_gone(day(31)).unwrap();
    assert!(d.aside()[0].1.contains("> waited") && !d.dir.path().join("cloud/gone").join(&d.board).exists());
    assert!(matches!(&d.cloud().notices().unwrap()[..], [Notice { what: What::Unsent { .. }, .. }]));
    d.cloud().forget_gone(day(31)).unwrap();
    assert_eq!(d.aside().len(), 1);
}

#[test]
fn an_edit_from_outside_survives_the_board() {
    let d = desk();
    std::fs::write(d.folder().join("docs/Guide.md"), "from outside").unwrap();
    d.cloud().leave(&d.board, "robin").unwrap();
    assert_eq!(d.aside(), [("Guide.md".into(), "from outside".into())]);
    assert!(d.cloud().back(&d.board, "robin").unwrap());
    d.files_fit();
}

fn session(d: &Desk) -> Session {
    Session::open(d.dir.path().join("cloud"), d.dir.path().join("aside")).unwrap().unwrap()
}

/// They may be another team's. If they aren't, they come whole.
#[test]
fn a_new_team_isnt_told_about_the_boards_from_before() {
    let d = desk();
    d.store.execute(&d.board, title("mine")).unwrap();
    let hello = FromServer::Welcome { me: "me".into(), key: None, team: Team::default() };
    let (s, _) = Session::welcomed(d.dir.path().join("cloud"), d.dir.path().join("aside"), "https://b.example", hello).unwrap();
    let ToServer::Hello { boards, .. } = s.unwrap().hello("key", "https://b.example").unwrap() else { panic!() };
    assert!(boards.is_empty(), "{boards:?}");
}

/// What another server than one's own says about this person means nothing.
#[test]
fn only_ones_own_server_ends_the_membership() {
    let d = desk();
    let mut s = session(&d);
    s.hello("key", "https://elsewhere.example").unwrap();
    let heard = s.hear(vec![FromServer::Removed]).unwrap();
    assert!(heard.end.is_some() && !matches!(heard.end, Some(End::Removed(_))) && d.folder().exists());
    assert_eq!(d.cloud().account().unwrap().stopped, None);
    s.hello("key", "http://127.0.0.1").unwrap();
    assert!(matches!(s.hear(vec![FromServer::Removed]).unwrap().end, Some(End::Removed(_))) && !d.dir.path().join("cloud").exists());
}

/// A connection can last for days.
#[test]
fn a_board_that_was_right_again_can_be_fetched_again() {
    let d = desk();
    let mut s = session(&d);
    let sum = |s: &str| FromServer::Checksum { board: d.board.clone(), seq: 0, sum: s.into() };
    let right = d.cloud().look(&d.board, "robin", |l| l.mirror.confirmed.checksum()).unwrap();
    let fetch = [ToServer::Fetch { board: d.board.clone() }];
    assert_eq!(s.hear(vec![sum("wrong")]).unwrap().send, fetch);
    assert!(s.hear(vec![sum("wrong")]).unwrap().send.is_empty());
    assert!(s.hear(vec![sum(&right)]).unwrap().send.is_empty());
    assert_eq!(s.hear(vec![sum("wrong")]).unwrap().send, fetch);
}
