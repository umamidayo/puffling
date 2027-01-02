use super::*;
use crate::app::docs::Msg as D;
use crate::app::docs::editor::Msg as E;
use crate::app::watch::DiskEvent;
use crate::app::{BoardTab, Message, drag, keys};
use iced::widget::text_editor::{Action, Cursor, Edit, Motion, Position};
use jiff::Timestamp;
use kanban_core::cloud::{Session, Stopped};
use kanban_core::model::{Author, Board, Card};
use kanban_core::ops::BoardCtx;
use kanban_core::presets::{Preset, default_columns};
use kanban_core::shelf::Memory;
use kanban_core::sync::mirror::Mirror;
use kanban_core::sync::referee::{Answer, Referee};
use kanban_core::sync::space::Space;
use kanban_core::sync::wire::{FromServer, Person, Team, ToServer};
use std::collections::HashMap;
use std::time::Duration;

/// Robin's app on a shared board, and a server that Sam uses too.
pub struct Desk {
    _dir: tempfile::TempDir,
    pub app: App,
    session: Session,
    server: Referee<Memory>,
    records: HashMap<String, (String, Option<Answer>)>,
    told: usize,
}

fn write(title: &str, text: &str) -> Op {
    Op::WriteDoc { title: title.into(), text: Some(text.into()) }
}

fn named(id: &str, title: &str) -> Op {
    Op::UpdateCard { card_id: id.into(), patch: CardPatch { title: Some(title.into()), ..Default::default() } }
}

fn add(id: &str, index: usize) -> Op {
    Op::AddCard { column_id: "todo".into(), index, card: Card { id: id.into(), ..Card::new(id, Timestamp::now()) } }
}

const PAGE: &str = "one\n\ntwo\n\nthree\n";

pub fn desk() -> Desk {
    let dir = tempfile::tempdir().unwrap();
    let prefs = dir.path().join("Kanban");
    std::fs::create_dir(&prefs).unwrap();
    let (folder, aside) = (crate::paths::cloud_dir(&prefs), crate::paths::aside_dir(&prefs));
    let person = |id: &str, name: &str| Person { id: id.into(), name: name.into(), color: if id == "sam" { "green" } else { "pink" }.into(), owner: id == "sam", gone: false };
    let team = Team { people: vec![person("robin", "Robin"), person("sam", "Sam")], ..Default::default() };
    let hello = FromServer::Welcome { me: "robin".into(), key: None, team };
    let session = Session::welcomed(folder.clone(), aside, "http://127.0.0.1:1", hello).unwrap().0.unwrap();

    let columns = default_columns();
    let mut board = Board { id: "b".into(), name: "Team".into(), icon: None, color: None, settings: Preset::Simple.settings(), layout: Default::default(), looks: Default::default(), columns };
    board.columns[0].id = "todo".into();
    let ctx = BoardCtx { board, archive: vec![], docs_dir: Default::default() };
    let mut d = Desk { app: App::open(prefs.clone(), prefs.clone()).0, _dir: dir, session, server: Referee::new(Space::new(ctx, Memory::default()), 0), records: HashMap::new(), told: 0 };
    for op in [add("a", 0), add("b", 1), add("c", 2), write("Guide", PAGE), write("Plan", "plan\n")] {
        d.take("sam", op, Author::User);
    }
    let pages = [("Guide", PAGE), ("Plan", "plan\n")];
    let mut all = vec![FromServer::Board { seq: d.server.seq, last: None, space: Box::new(d.server.space.clone()), pages: pages.len(), parted: false }];
    all.extend(pages.map(|(title, text)| FromServer::Page { board: "b".into(), id: d.id(title), text: text.into() }));
    all.push(FromServer::Ready);
    d.app = App::open(folder, prefs).0;
    assert!(d.app.shows_cloud() && d.app.current.is_none());
    d.session.hear(all).unwrap();
    // Joined with the window open: the first board that comes is shown.
    let _ = d.app.update(Message::Disk(vec![DiskEvent::Board("b".into()), DiskEvent::Boards]));
    assert_eq!(d.app.current.as_deref(), Some("b"));
    d
}

impl Desk {
    fn id(&self, title: &str) -> String {
        self.server.space.id(Shelved::Page, title).unwrap().into()
    }
    fn take(&mut self, who: &str, op: Op, by: Author) -> Vec<FromServer> {
        let mut m = Mirror::open(who, self.server.space.clone(), self.server.seq, vec![]);
        let change = m.make(op, by, Timestamp::now()).unwrap();
        self.decide(who, change)
    }
    fn decide(&mut self, who: &str, change: Change) -> Vec<FromServer> {
        let id = change.id.clone();
        let answer = self.server.take(change, who, Timestamp::now(), &self.records);
        self.records.insert(id.clone(), (who.into(), Some(answer.clone())));
        let news = match &answer {
            Answer::Done { numbered, .. } => Some(FromServer::News { board: "b".into(), numbered: numbered.clone() }),
            _ => None,
        };
        let answer = (who == "robin").then_some(FromServer::Answer { board: "b".into(), id, answer });
        news.into_iter().chain(answer).collect()
    }
    /// Sam does something. The app hasn't noticed yet.
    pub fn sam(&mut self, op: Op) {
        let news = self.take("sam", op, Author::User);
        self.session.hear(news).unwrap();
    }
    /// What waits goes to the server, and its answers come back.
    pub fn send(&mut self) {
        for m in self.session.to_send().unwrap() {
            let ToServer::Change { change, .. } = m else { panic!() };
            let heard = self.decide("robin", *change);
            self.session.hear(heard).unwrap();
        }
    }
    /// The window notices what's new, as the watcher and the line would tell it.
    pub fn see(&mut self) {
        let _ = self.app.update(Message::Disk(vec![DiskEvent::Board("b".into())]));
        let new = self.session.notices().unwrap().split_off(self.told);
        self.told += new.len();
        if !new.is_empty() {
            let _ = self.app.update(Message::Cloud(Say::Notices(new)));
        }
    }
    fn msg(&mut self, m: D) {
        let _ = self.app.update(Message::Docs(m));
    }
    fn open(&mut self, title: &str) {
        let _ = self.app.update(Message::Tab(BoardTab::Docs));
        self.msg(D::Open(title.into()));
    }
    fn act(&mut self, block: usize, a: Action) {
        self.msg(D::Editor(E::Edit(block, a)));
    }
    /// Types at the end of a block.
    fn types(&mut self, block: usize, s: &str) {
        self.act(block, Action::Move(Motion::DocumentEnd));
        s.chars().for_each(|c| self.act(block, Action::Edit(Edit::Insert(c))));
    }
    fn saves(&mut self) {
        let _ = self.app.update(Message::Tick(Instant::now() + Duration::from_millis(600)));
    }
    /// What the server has.
    pub fn session_hears(&mut self, m: FromServer) {
        self.session.hear(vec![m]).unwrap();
    }
    pub fn page(&self, title: &str) -> &str {
        &self.server.space.shelf.pages[title]
    }
    pub fn toasts(&mut self) -> Vec<String> {
        std::mem::take(&mut self.app.toasts.items).into_iter().map(|t| t.text).collect()
    }
    fn cards(&self) -> Vec<String> {
        self.app.ctx.as_ref().unwrap().board.columns[0].cards.iter().map(|c| c.title.clone()).collect()
    }
    fn aside(&self) -> Vec<String> {
        let files = std::fs::read_dir(&self.app.cloud.as_ref().unwrap().aside).into_iter().flatten().flatten();
        files.map(|f| f.file_name().into_string().unwrap()).collect()
    }
}

fn typed(d: &Desk) -> &crate::app::docs::editor::Editor {
    d.app.docs.open.as_ref().unwrap()
}

#[test]
fn others_are_silent() {
    let mut d = desk();
    d.app.alerts.focused = false;
    d.sam(named("a", "A!"));
    d.sam(add("n", 0));
    d.sam(Op::UpdateColumn { column_id: "todo".into(), patch: kanban_core::ops::ColumnPatch { wip_limit: Some(Some(2)), ..Default::default() } });
    let theirs = d.take("sam", named("b", "by Sam's AI"), Author::Claude);
    d.session.hear(theirs).unwrap();
    d.see();
    assert_eq!(d.cards(), ["n", "A!", "by Sam's AI", "c"]);
    assert_eq!((d.toasts(), d.app.alerts.cues.len(), d.app.alerts.notes.len()), (vec![], 0, 0));
    // One's own AI is named, also when its change came in behind others'.
    let ai = Store::open_cloud(d.app.store.data_dir().into(), Author::Claude, d.app.cloud.as_ref().unwrap().aside.clone()).unwrap();
    ai.execute("b", named("c", "by mine")).unwrap();
    d.sam(named("a", "A!!"));
    d.see();
    assert_eq!(d.cards(), ["n", "A!!", "by Sam's AI", "by mine"]);
    let t = d.toasts();
    assert!(t.len() == 1 && t[0].starts_with("AI: "), "{t:?}");
    let glow = |id: &str| d.app.anims.seen(id, Instant::now()).wash > 0.0;
    assert_eq!((glow("a"), glow("c")), (false, true));
    d.send();
    d.see();
    assert_eq!(d.toasts(), [""; 0], "once is enough");
}

#[test]
fn news_behind_a_waiting_change_is_seen() {
    let mut d = desk();
    d.app.run_op(named("a", "mine")).unwrap();
    d.see();
    d.sam(named("b", "Sam's"));
    d.see();
    assert_eq!(d.cards(), ["mine", "Sam's", "c"]);
    assert_eq!(d.app.log.last().unwrap().who.as_deref(), Some("robin"), "one's own waits behind");
    d.send();
    d.see();
    assert_eq!(d.cards(), ["mine", "Sam's", "c"]);
    assert_eq!(d.server.space.card_title("a").as_deref(), Some("mine"));
}

#[test]
fn a_drag_lands_where_it_was_dropped() {
    let mut d = desk();
    let drag = |d: &mut Desk, e| drop(d.app.update(Message::Drag(e)));
    drag(&mut d, drag::Event::Press(drag::Item::Card { id: "a".into(), from_col: 0, from_idx: 0 }));
    for x in [0.0, 30.0] {
        let _ = d.app.update(Message::CursorMoved(iced::Point::new(x, 0.0)));
    }
    d.sam(add("n", 0));
    d.see();
    assert_eq!(d.cards(), ["a", "b", "c"], "nothing moves under the pointer");
    // Between b and c.
    drag(&mut d, drag::Event::HoverCard { col: 0, idx: 2, y: 1.0, height: 60.0, lane: None });
    drag(&mut d, drag::Event::Release);
    assert_eq!(d.cards(), ["n", "b", "a", "c"]);
    d.send();
    d.see();
    assert_eq!(d.cards(), ["n", "b", "a", "c"]);
}

/// What a task says, run to its end.
fn run(app: &mut App, t: iced::Task<Message>) -> std::thread::JoinHandle<Vec<Message>> {
    let _ = app;
    std::thread::spawn(move || {
        let Some(stream) = iced_test::runtime::task::into_stream(t) else { return Vec::new() };
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let said = rt.block_on(futures_util::StreamExt::collect::<Vec<_>>(stream));
        said.into_iter().filter_map(|a| if let iced_test::runtime::Action::Output(m) = a { Some(m) } else { None }).collect()
    })
}

/// Answers `n` questions and gives them.
fn answer(orders: &mut crate::cloud::line::Orders, n: usize) -> Vec<Ask> {
    (0..n)
        .map(|_| {
            let crate::cloud::line::Order::Ask(what, reply) = orders.all.blocking_recv().unwrap() else { panic!() };
            reply.send(Ok(Value::Null)).unwrap();
            what
        })
        .collect()
}

#[test]
fn a_new_cloud_board_opens_when_it_comes() {
    let mut d = desk();
    let mut orders = crate::app::team::tests::online(&mut d.app);
    let _ = d.app.update(Message::AddBoard);
    let _ = d.app.update(Message::EditChanged("Trip".into()));
    let task = d.app.update(Message::CommitEdit);
    let said = run(&mut d.app, task);
    let asks = answer(&mut orders, 2);
    let Ask::StartBoard { board, .. } = &asks[0] else { panic!() };
    let id = board.board.id.clone();
    assert!(board.board.name == "Trip" && board.board.columns.len() == 3 && asks[1] == Ask::FinishBoard { id: id.clone() });
    for text in ["Trip", "Making it…"] {
        assert!(ui(&d.app).find(text).is_ok());
    }
    for m in said.join().unwrap() {
        let _ = d.app.update(m);
    }
    assert_eq!(d.app.current.as_deref(), Some("b"), "it isn't here yet");
    let space = Space::new((**board).clone(), Memory::default());
    d.session.hear(vec![FromServer::Board { seq: 0, last: None, space: Box::new(space), pages: 0, parted: false }]).unwrap();
    let _ = d.app.update(Message::Disk(vec![DiskEvent::Boards]));
    assert_eq!(d.app.current, Some(id));
    assert!(d.app.cloud.as_ref().unwrap().coming.is_none() && d.toasts().is_empty());

    // Without a connection nothing is asked.
    let until = tokio::time::Instant::now();
    let _ = d.app.update(Message::Cloud(Say::State(State::Waiting { until })));
    let _ = d.app.update(Message::Start(crate::app::start::Msg::Make(Template::Week)));
    assert!(orders.all.try_recv().is_err() && d.app.cloud.as_ref().unwrap().coming.is_none());
    assert_eq!(d.toasts(), ["You're offline"]);
}

#[test]
fn only_the_owner_deletes_boards() {
    let mut d = desk();
    let mut orders = crate::app::team::tests::online(&mut d.app);
    let open = |d: &mut Desk| drop(d.app.update(Message::Context(crate::app::menus::Target::Board("b".into()))));
    let click = |d: &mut Desk, label: &str| {
        let strips = d.app.menu_groups(&d.app.menu.as_ref().unwrap().id.clone()).remove(0).strips;
        let press = strips.into_iter().find(|s| s.label == label).unwrap_or_else(|| panic!("no {label}")).press.unwrap();
        let crate::app::Message::Menu(m) = press else { panic!() };
        // As the window does it: a pick closes the menu, then does its thing.
        let mut tasks = vec![d.app.update(Message::Menu(m))];
        while let Some(t) = tasks.pop() {
            let app = &mut d.app;
            for m in run(app, t).join().unwrap() {
                tasks.push(d.app.update(m));
            }
        }
    };
    open(&mut d);
    let labels = |d: &Desk| d.app.menu_groups(&d.app.menu.as_ref().unwrap().id).remove(0).strips.into_iter().map(|s| s.label).collect::<Vec<_>>();
    assert_eq!(labels(&d), ["Rename", "Color and icon", "Choose project folder", "Copy to this computer"]);
    crate::app::team::tests::make_owner(&mut d.app, "robin");
    click(&mut d, "Delete board");
    assert!(orders.all.try_recv().is_err());
    assert_eq!(labels(&d).last().unwrap(), "Delete for everyone?");
    // Opened again, it asks again.
    open(&mut d);
    assert_eq!(labels(&d).last().unwrap(), "Delete board");
    click(&mut d, "Delete board");
    let there = std::thread::spawn(move || answer(&mut orders, 1));
    click(&mut d, "Delete for everyone?");
    assert_eq!(there.join().unwrap(), [Ask::DeleteBoard { id: "b".into() }]);
    assert_eq!(d.app.boards.len(), 1, "it goes when the server says so");
}

#[test]
fn copying_says_what_stays() {
    let mut d = desk();
    let mut orders = crate::app::team::tests::online(&mut d.app);
    let _ = d.app.update(Message::Profile(crate::app::profile::Msg::Show(false)));
    assert!(!d.app.shows_cloud());
    let id = d.app.make_board("Garden", Template::Simple).unwrap();
    d.app.run_op(write("Seeds", "peas\n")).unwrap();
    let docs = d.app.store.board_dir(&id).join("docs");
    let files = kanban_core::ops::files::files_dir(&docs);
    std::fs::create_dir_all(&files).unwrap();
    for f in ["a.png", "b.png", "c.png"] {
        std::fs::write(files.join(f), "x").unwrap();
    }
    let copy = || Message::Copies(Msg::ToCloud(id.clone()));
    d.toasts();
    let task = d.app.update(copy());
    let said = run(&mut d.app, task);
    assert!(matches!(&answer(&mut orders, 3)[1], Ask::Page { text, .. } if text == "peas\n"));
    assert!(ui(&d.app).find("Copying…").is_ok());
    for m in said.join().unwrap() {
        let _ = d.app.update(m);
    }
    assert_eq!(d.toasts(), ["Your team has a copy now. Its 3 files stay on this computer for now."]);
    assert!(d.app.cloud.as_ref().unwrap().coming.is_none() && d.app.current.as_deref() == Some(&id));

    std::fs::write(docs.join("Long.md"), "x".repeat(kanban_core::sync::wire::MAX_PAGE + 1)).unwrap();
    let _ = d.app.update(copy());
    assert!(d.toasts()[0].contains("“Long”") && orders.all.try_recv().is_err() && d.app.cloud.as_ref().unwrap().coming.is_none());
    std::fs::remove_file(docs.join("Long.md")).unwrap();

    // One that's cut off says so, and can be copied again.
    let task = d.app.update(copy());
    let said = run(&mut d.app, task);
    answer(&mut orders, 1);
    drop(orders);
    for m in said.join().unwrap() {
        let _ = d.app.update(m);
    }
    assert_eq!(d.toasts(), ["“Garden” didn't get to your team: You're offline"]);
    assert_eq!(d.app.cant_bring(), None);

    // And back, into the local folder.
    let _ = d.app.update(Message::Profile(crate::app::profile::Msg::Show(true)));
    let _ = d.app.update(Message::Copies(Msg::ToHere("b".into())));
    assert_eq!(d.toasts(), ["“Team” is on this computer too now. The copy is only yours."]);
    let _ = d.app.update(Message::Profile(crate::app::profile::Msg::Show(false)));
    assert_eq!(d.app.boards.iter().map(|b| b.1.as_str()).collect::<Vec<_>>(), ["Garden", "Team"]);
    d.app.cloud = None;
    assert_eq!(d.app.cant_bring(), Some("Join a team first"));
    for icon in ["cloud-upload", "monitor-down"] {
        assert!(crate::icons::builtin(icon).is_some(), "{icon}");
    }
}

fn given(id: &str, people: &[&str]) -> Op {
    Op::UpdateCard { card_id: id.into(), patch: CardPatch { people: Some(people.iter().map(|p| p.to_string()).collect()), ..Default::default() } }
}

#[test]
fn a_card_is_given_to_people() {
    use crate::app::details::{Detail, Pick, all};
    let mut d = desk();
    d.app.open_card("a".into());
    let names = |d: &Desk| d.app.detail_strips(Detail::People).into_iter().map(|s| (s.label, s.on)).collect::<Vec<_>>();
    assert_eq!(names(&d), [("You".to_string(), false), ("Sam".into(), false)]);
    let pick = |d: &mut Desk, p: &str| drop(d.app.update(Message::Detail(Pick::Person(p.into()))));
    let people = |d: &Desk| d.app.card("a").unwrap().people.clone();
    pick(&mut d, "sam");
    pick(&mut d, "robin");
    assert_eq!(people(&d), ["sam", "robin"]);
    let shown = d.app.set_to(&d.app.ctx.as_ref().unwrap().board, d.app.card("a").unwrap(), Detail::People).unwrap();
    assert_eq!((shown.1.as_str(), shown.0.letter.as_deref()), ("Sam, You", Some("S")));
    pick(&mut d, "sam");
    assert_eq!((people(&d), names(&d)[0].1), (vec!["robin".to_string()], true));
    d.app.account.as_mut().unwrap().team.people[1].gone = true;
    assert_eq!(names(&d).len(), 1);
    assert!(!all(false).contains(&Detail::People) && all(true).contains(&Detail::People));
}

#[test]
fn mine_finds_my_cards() {
    use crate::app::filter_bar::{Msg as F, active_count};
    let mut d = desk();
    d.app.run_op(given("a", &["robin"])).unwrap();
    d.app.run_op(given("b", &["sam"])).unwrap();
    let groups = d.app.menu_groups(&crate::app::menus::MenuId::Filter);
    assert_eq!((groups[0].title, groups[0].strips.iter().map(|s| s.label.as_str()).collect::<Vec<_>>()), ("Who", vec!["Mine", "Sam"]));
    let shown = |d: &Desk| d.app.ctx.as_ref().unwrap().board.columns[0].cards.iter().filter(|c| d.app.is_visible(c)).map(|c| c.id.clone()).collect::<Vec<_>>();
    let filter = |d: &mut Desk, p: &str| drop(d.app.update(Message::Filter(F::Person(p.into()))));
    filter(&mut d, "robin");
    assert_eq!((shown(&d), active_count(&d.app.filter)), (vec!["a".to_string()], 1));
    filter(&mut d, "sam");
    assert_eq!((shown(&d), active_count(&d.app.filter)), (vec!["a".to_string(), "b".into()], 2));
    // Sam leaves the team.
    let account = d.app.cloud.as_ref().unwrap().folder.join(ACCOUNT);
    let mut a: Account = kanban_core::storage::load_json(&account).unwrap();
    a.team.people[1].gone = true;
    kanban_core::storage::save_json(&account, &a).unwrap();
    let _ = d.app.update(Message::Disk(vec![DiskEvent::Team]));
    assert_eq!((shown(&d), d.app.filter.people.clone()), (vec!["a".to_string()], vec!["robin".to_string()]));
}

#[test]
fn reminders_come_from_both() {
    use crate::app::alerts;
    use crate::prefs::CloudDue;
    let mut d = desk();
    let day = jiff::civil::date(2026, 12, 1);
    let due = |id: &str| Op::UpdateCard { card_id: id.into(), patch: CardPatch { due: Some(Some(day)), ..Default::default() } };
    for op in [due("a"), given("a", &["robin"]), due("b"), given("b", &["sam"])] {
        d.app.run_op(op).unwrap();
    }
    let _ = d.app.update(Message::Profile(crate::app::profile::Msg::Show(false)));
    d.app.make_board("Home", Template::Simple).unwrap();
    let column = d.app.ctx.as_ref().unwrap().board.columns[0].id.clone();
    d.app.run_op(Op::AddCard { column_id: column, index: 0, card: Card { id: "h".into(), due: Some(day), ..Card::new("Rent", Timestamp::now()) } }).unwrap();
    let noon = jiff::civil::date(2026, 12, 12).at(12, 0, 0, 0);
    let says = |d: &mut Desk, which, local: bool| {
        (d.app.prefs.notify.cloud_due, d.app.prefs.notify.due) = (which, local);
        let _ = std::fs::remove_file(d.app.prefs_dir.join("due-announced.json"));
        d.app.start_alerts();
        d.app.alerts.notes.clear();
        d.app.check_due(noon);
        std::mem::take(&mut d.app.alerts.notes)
    };
    let body = |n: &[crate::winnotify::Note]| n.iter().flat_map(|n| format!("{}\n{}", n.title, n.body).lines().map(String::from).collect::<Vec<_>>()).filter(|l| l.contains("overdue")).count();
    assert_eq!([(CloudDue::Mine, true), (CloudDue::All, true), (CloudDue::Off, true), (CloudDue::Mine, false), (CloudDue::Off, false)].map(|(c, l)| body(&says(&mut d, c, l))), [2, 3, 1, 1, 0]);
    let note = says(&mut d, CloudDue::Mine, false).remove(0);
    assert!(!d.app.shows_cloud());
    let _ = d.app.update(Message::Alerts(alerts::Msg::Clicked(note.target.unwrap())));
    assert!(d.app.shows_cloud() && d.app.current.as_deref() == Some("b"));
    assert!(matches!(&d.app.modal, Modal::CardEditor(s) if s.card.id == "a"));
    // The same from the other side.
    d.app.modal = Modal::None;
    assert_eq!(body(&says(&mut d, CloudDue::Mine, true)), 2);
}

#[test]
fn someone_gives_me_a_card() {
    let mut d = desk();
    d.app.alerts.focused = false;
    d.sam(given("a", &["robin"]));
    let _ = d.app.update(Message::Disk(vec![DiskEvent::Board("b".into())]));
    let new = d.session.notices().unwrap();
    d.app.cloud_msg(Say::Notices(new.clone()));
    assert_eq!(d.toasts(), ["Sam gave you “a”"]);
    let n = std::mem::take(&mut d.app.alerts.notes).remove(0);
    assert_eq!((n.title.as_str(), n.body.as_str(), n.target.unwrap().card.as_deref()), ("Sam gave you “a”", "Team", Some("a")));
    assert!(n.tag.len() <= 64);
    d.app.prefs.notify.given = false;
    d.app.cloud_msg(Say::Notices(new));
    assert!(d.app.alerts.notes.is_empty() && d.toasts().len() == 1);
}

#[test]
fn faces_are_on_the_card() {
    let mut d = desk();
    let _ = d.app.update(Message::SetLayout(kanban_core::model::Layout { card_height: kanban_core::model::CardHeight::Compact, ..Default::default() }));
    let faces = |d: &Desk| ui(&d.app).find(iced_test::selector::id("card-people")).ok().map(|f| f.bounds().width);
    assert_eq!(faces(&d), None);
    d.app.run_op(given("a", &["robin"])).unwrap();
    let one = faces(&d).unwrap();
    d.app.run_op(given("a", &["robin", "sam"])).unwrap();
    assert!(faces(&d).unwrap() > one * 1.5, "the second one isn't cut off");
}

#[test]
fn ctrl_z_leaves_others_alone() {
    let mut d = desk();
    d.app.run_op(named("a", "mine")).unwrap();
    d.send();
    d.sam(named("b", "Sam's"));
    d.see();
    let _ = d.app.update(Message::Key(keys::Action::Undo));
    assert_eq!(d.cards(), ["a", "Sam's", "c"]);
    d.toasts();
    let _ = d.app.update(Message::Key(keys::Action::Undo));
    assert_eq!((d.cards(), d.toasts()), (vec!["a".to_string(), "Sam's".into(), "c".into()], vec!["Nothing to undo".to_string()]));
}

#[test]
fn typing_stays_while_others_write() {
    let mut d = desk();
    d.open("Guide");
    d.types(1, "!");
    let place = Cursor { position: Position { line: 0, column: 2 }, selection: Some(Position { line: 0, column: 1 }) };
    d.app.docs.open.as_mut().unwrap().contents[1].move_to(place);
    d.sam(write("Guide", "new\n\nONE\n\ntwo\n\nthree\n"));
    d.see();
    let e = typed(&d);
    assert_eq!((e.focus, e.page.blocks[2].text.as_str(), e.contents[2].cursor()), (Some(2), "two!", place));
    assert!(e.dirty_at.is_some() && e.conflict.is_none());
    d.saves();
    d.send();
    d.see();
    assert_eq!(d.page("Guide"), "new\n\nONE\n\ntwo!\n\nthree\n");
    assert_eq!((typed(&d).contents[2].cursor(), typed(&d).dirty_at), (place, None));
    // Saved at the very moment someone else did: nothing of either is lost.
    d.types(2, "?");
    d.sam(write("Guide", "new\n\nONE\n\ntwo!\n\nTHREE\n"));
    d.saves();
    d.send();
    d.see();
    assert_eq!(d.page("Guide"), "new\n\nONE\n\ntwo!?\n\nTHREE\n");
    assert_eq!(typed(&d).page.blocks[3].text, "THREE");
    assert_eq!(d.toasts(), [""; 0]);
}

#[test]
fn the_same_block_asks() {
    for mine in [true, false] {
        let mut d = desk();
        d.open("Guide");
        d.types(1, " mine");
        d.types(2, " too");
        d.sam(write("Guide", "ONE\n\ntwo Sam's\n\nthree\n"));
        d.see();
        assert!(typed(&d).conflict.is_some());
        assert_eq!(typed(&d).page.blocks[1].text, "two mine");
        d.saves();
        assert_eq!(d.session.to_send().unwrap().len(), 0, "nothing is written while it asks");
        d.msg(if mine { D::KeepMine } else { D::ShowTheirs });
        let want = if mine { "ONE\n\ntwo mine\n\nthree too\n" } else { "ONE\n\ntwo Sam's\n\nthree too\n" };
        d.send();
        d.see();
        assert_eq!(d.page("Guide"), want);
        assert_eq!(markdown::serialize(&typed(&d).page), want);
        assert!(typed(&d).conflict.is_none() && typed(&d).dirty_at.is_none());
        let words = "Sam changed the same part of “Guide”. Your version is kept.";
        assert_eq!(d.toasts(), if mine { vec![] } else { vec![words.to_string()] });
    }
}

#[test]
fn a_page_renamed_by_someone_is_followed() {
    for dirty in [true, false] {
        let mut d = desk();
        d.open("Guide");
        d.types(0, "!");
        if !dirty {
            d.saves();
            d.send();
        }
        d.sam(Op::RenameDoc { from: "Guide".into(), to: "Handbook".into() });
        d.sam(write("Guide", "another\n"));
        // The save can come before the window has noticed.
        d.saves();
        d.send();
        d.see();
        assert_eq!(typed(&d).title, "Handbook");
        assert_eq!((d.page("Handbook"), d.page("Guide")), ("one!\n\ntwo\n\nthree\n", "another\n"));
        assert_eq!(d.app.docs.pages, ["Guide", "Handbook", "Plan"]);
    }
}

#[test]
fn folders_and_looks_are_shared() {
    use crate::app::docs::Msg;
    use kanban_core::ops::docs::folder_key;
    let mut d = desk();
    d.open("Guide");
    let look = kanban_core::model::DocLook { icon: Some("builtin:bug".into()), color: Some("red".into()) };
    for m in [Msg::MoveTo("Guide".into(), Some("A".into())), Msg::MoveTo("Plan".into(), Some("A".into()))] {
        d.msg(m);
        d.send();
    }
    for name in [folder_key("A"), "A - Plan".into()] {
        d.app.run_op(Op::SetDocLook { name, look: look.clone() }).unwrap();
    }
    for m in [Msg::NameFolder("A".into()), Msg::RenameInput("B".into()), Msg::CommitRename] {
        d.msg(m);
    }
    d.send();
    d.see();
    assert_eq!(d.app.docs.pages, ["B - Guide", "B - Plan"]);
    assert_eq!(typed(&d).title, "B - Guide");
    let looks: Vec<_> = d.server.space.ctx.board.looks.clone().into_iter().collect();
    assert_eq!(looks, [("b - ".to_string(), look.clone()), ("b - plan".into(), look)]);
}

#[test]
fn a_page_deleted_by_someone_comes_back_with_typing() {
    let gone = Op::WriteDoc { title: "Guide".into(), text: None };
    let mut d = desk();
    d.open("Guide");
    d.types(0, "!");
    d.sam(gone.clone());
    d.see();
    d.saves();
    d.send();
    d.see();
    assert_eq!(d.page("Guide"), "one!\n\ntwo\n\nthree\n");
    d.types(0, "?");
    d.saves();
    d.send();
    d.see();
    assert_eq!(d.page("Guide"), "one!?\n\ntwo\n\nthree\n");
    assert_eq!(d.toasts(), [""; 0]);
    // Without typing it just goes.
    d.sam(gone);
    d.see();
    assert!(d.app.docs.open.is_none());
}

#[test]
fn what_cant_be_saved_is_said_once() {
    let mut d = desk();
    d.open("Guide");
    d.act(0, Action::Edit(Edit::Paste("x".repeat(5 << 20).into())));
    let text = "x".repeat(5 << 20);
    d.app.docs.open.as_mut().unwrap().page.blocks[0].text = text;
    for _ in 0..3 {
        d.saves();
    }
    let said = d.toasts();
    assert!(said.len() == 1 && said[0].contains("5 MB"), "{said:?}");
    // Undo in the page never drops it.
    d.msg(D::Undo(false));
    d.msg(D::Undo(false));
    assert!(typed(&d).page.blocks[0].text.len() >= 5 << 20);
    // Leaving asks once.
    d.toasts();
    d.msg(D::Open("Plan".into()));
    assert_eq!(typed(&d).title, "Guide");
    assert!(d.toasts().last().unwrap().contains("once more"));
    d.msg(D::Open("Plan".into()));
    assert_eq!(typed(&d).title, "Plan");
    assert_eq!(d.page("Guide"), PAGE);
}

#[test]
fn nothing_changes_while_the_server_doesnt_know_this_computer() {
    let mut d = desk();
    d.session.hear(vec![FromServer::UnknownKey]).unwrap();
    assert!(d.app.run_op(named("a", "x")).is_none());
    assert_eq!(d.toasts(), [Stopped::UnknownKey.words()]);
    assert_eq!(d.cards(), ["a", "b", "c"]);
}

#[test]
fn each_notice_has_its_words() {
    let mut d = desk();
    // Deleted by Sam while Robin was offline.
    d.app.run_op(named("a", "x")).unwrap();
    d.app.run_op(Op::RemoveCard { card_id: "b".into() }).unwrap();
    d.app.run_op(named("c", "Robin's")).unwrap();
    for op in [Op::RemoveCard { card_id: "a".into() }, named("b", "B"), named("c", "Sam's")] {
        d.take("sam", op, Author::User);
    }
    let names: Vec<_> = d.session.to_send().unwrap();
    for m in names {
        let ToServer::Change { change, .. } = m else { panic!() };
        let heard = d.decide("robin", *change);
        // What Sam did comes first on a real line.
        d.session.hear(heard.into_iter().filter(|m| matches!(m, FromServer::Answer { .. })).collect()).unwrap();
    }
    let mut said = Vec::new();
    for n in d.session.notices().unwrap() {
        said.push(words(&n, &d.app.store));
    }
    assert_eq!(said, [
        "Sam deleted “a”. Your change wasn't saved.",
        "Sam changed “B” since, so it wasn't deleted.",
        "Sam also changed the title of “c”.",
    ]);
    let say = |what| words(&Notice { id: "n".into(), at: Timestamp::now(), board: Some("b".into()), what }, &d.app.store);
    assert_eq!(say(What::Renamed { from: "Plan".into(), to: "Plan (2)".into() }), "“Plan” is now called “Plan (2)”, as there was one already.");
    assert_eq!(say(What::MovedAside { name: "Plan.md".into(), to: "x".into() }), "“Plan.md” was changed outside Puffling. That version is now in Documents.");
    assert_eq!(say(What::Removed { unsent: None }), "You're in another team now. The boards from before are gone from this computer.");
    assert_eq!(say(What::Removed { unsent: Some("x".into()) }), "You're in another team now. The boards from before are gone from this computer. What you hadn't sent is in Documents.");
    let p = |p: CardPatch| parts(&p);
    assert_eq!(p(CardPatch { title: Some("x".into()), due: Some(None), tags: Some(vec![]), ..Default::default() }), "title, tags and due date");
}

#[test]
fn losing_the_team_shows_the_local_boards() {
    let mut d = desk();
    d.open("Guide");
    d.types(0, "!");
    let home = d.app.prefs_dir.clone();
    std::fs::remove_dir_all(d.app.store.data_dir()).unwrap();
    let aside = crate::paths::aside_dir(&home);
    let _ = d.app.update(Message::Cloud(Say::Gone(None)));
    assert_eq!((d.app.store.data_dir(), d.app.cloud.is_none()), (home.as_path(), true));
    assert_eq!(d.toasts(), ["You're no longer in this team. What wasn't sent is in Documents."]);
    assert_eq!(std::fs::read_to_string(aside.join("Guide.md")).unwrap(), "one!\n\ntwo\n\nthree\n");
}

#[test]
fn a_new_cards_title_is_kept_too() {
    let mut d = desk();
    let _ = d.app.update(Message::StartEdit(crate::app::Editing::NewCard { column_id: "todo".into(), value: "Buy seeds".into(), lane: None }));
    let aside = d.app.cloud.as_ref().unwrap().aside.clone();
    let _ = d.app.update(Message::Cloud(Say::Gone(None)));
    assert_eq!(std::fs::read_to_string(aside.join("New card.md")).unwrap(), "Buy seeds");
}

#[test]
fn a_board_deleted_under_typing_leaves_the_typing() {
    let mut d = desk();
    d.open("Guide");
    d.types(0, "!");
    d.session.hear(vec![FromServer::BoardGone { board: "b".into(), by: Some("sam".into()) }]).unwrap();
    d.see();
    assert!(d.app.current.is_none());
    assert_eq!(d.aside(), ["Guide.md"]);
}

/// The list of boards can be noticed before the board's own files.
#[test]
fn typing_survives_whatever_is_noticed_first() {
    for another in [false, true] {
        let mut d = desk();
        if another {
            let board = Board { id: "z".into(), ..d.server.space.ctx.board.clone() };
            let ctx = BoardCtx { board, archive: vec![], docs_dir: Default::default() };
            let space = Box::new(Space::new(ctx, Memory::default()));
            d.session.hear(vec![FromServer::Board { seq: 0, last: None, space, pages: 0, parted: false }]).unwrap();
        }
        d.open("Guide");
        d.types(0, "!");
        d.toasts();
        d.session.hear(vec![FromServer::BoardGone { board: "b".into(), by: Some("sam".into()) }]).unwrap();
        for e in [DiskEvent::Boards, DiskEvent::Board("b".into()), DiskEvent::Boards, DiskEvent::Board("b".into())] {
            let _ = d.app.update(Message::Disk(vec![e]));
            d.saves();
        }
        assert_eq!(d.app.current.as_deref(), another.then_some("z"));
        assert_eq!(d.aside(), ["Guide.md"]);
        assert_eq!(d.toasts(), ["This board was deleted. What you were typing is in Documents."]);
    }
}

#[test]
fn typing_in_a_card_survives_its_board() {
    use crate::app::card_editor::{Msg as C, Piece};
    let mut d = desk();
    let card = |d: &mut Desk, m| drop(d.app.update(Message::Card(m)));
    let _ = d.app.update(Message::OpenCard("a".into()));
    card(&mut d, C::Start(Piece::Description));
    "words".chars().for_each(|c| card(&mut d, C::Type(Action::Edit(Edit::Insert(c)))));
    d.session.hear(vec![FromServer::BoardGone { board: "b".into(), by: Some("sam".into()) }]).unwrap();
    d.see();
    assert!(d.app.current.is_none() && matches!(d.app.modal, Modal::None));
    assert_eq!(d.aside(), ["a.md"]);
    assert_eq!(std::fs::read_to_string(crate::paths::aside_dir(&d.app.prefs_dir).join("a.md")).unwrap(), "words");
}

#[test]
fn no_cloud_folder_no_line() {
    let dir = tempfile::tempdir().unwrap();
    let prefs = dir.path().join("Kanban");
    let mut app = App::open(prefs.clone(), prefs).0;
    app.make_board("Mine", kanban_core::presets::Template::Simple).unwrap();
    assert!(app.cloud.is_none() && !app.shows_cloud());
    let board = app.current.clone().unwrap();
    for i in 0..50 {
        crate::app::tests::add_card(&mut app, 0, &format!("card {i}"));
    }
    let _ = app.update(Message::Disk(vec![DiskEvent::All]));
    let names = |d: &std::path::Path| {
        let mut v: Vec<String> = std::fs::read_dir(d).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        v.sort();
        v
    };
    assert_eq!(names(dir.path()), ["Kanban"]);
    assert!(!names(&app.store.board_dir(&board)).contains(&"sync".to_string()));
    assert!(!names(app.store.data_dir()).iter().any(|n| n.contains("cloud") || n.contains("line") || n.contains("notices")));
}

#[test]
fn switching_keeps_the_connection() {
    let mut d = desk();
    d.app.prefs.tray = true;
    d.app.tray.menu = Some(iced::window::Id::unique());
    let (line, mut orders) = crate::cloud::line::handle();
    for say in [Say::Line(line), Say::State(State::On), Say::Notices(vec![])] {
        let _ = d.app.update(Message::Cloud(say));
    }
    d.app.drafts.insert("a".into(), "begun".into());
    for cloud in [false, true, false] {
        let _ = d.app.show_profile(cloud);
        assert_eq!((d.app.in_cloud(), d.app.shows_cloud()), (cloud, cloud));
        let place = d.app.cloud.as_ref().unwrap();
        assert_eq!(place.state, State::On);
        place.line.as_ref().unwrap().try_now();
        assert!(orders.all.try_recv().is_ok());
        assert!(d.app.tray.menu.is_some() && d.app.drafts.len() == 1);
    }
}

#[test]
fn the_last_profile_opens_first() {
    let mut d = desk();
    let home = d.app.prefs_dir.clone();
    let start = || App::start(None, home.clone()).0;
    assert!(!start().in_cloud());
    let _ = d.app.show_profile(false);
    let _ = d.app.show_profile(true);
    let app = start();
    assert!(app.shows_cloud() && app.boards.len() == 1);
    std::fs::remove_file(crate::paths::cloud_dir(&home).join("cloud.json")).unwrap();
    let app = start();
    assert_eq!((app.store.data_dir(), app.in_cloud()), (home.as_path(), false));
    assert!(app.toasts.items.is_empty());
}

#[test]
fn typing_comes_along_or_holds_the_switch() {
    let mut d = desk();
    d.open("Guide");
    d.types(0, "!");
    let _ = d.app.show_profile(false);
    assert!(!d.app.in_cloud());
    d.send();
    assert_eq!(d.page("Guide"), PAGE.replacen("one", "one!", 1));
    let _ = d.app.show_profile(true);
    d.open("Guide");
    d.types(0, "?");
    d.app.docs.open.as_mut().unwrap().page.blocks[0].text = "x".repeat(5 << 20);
    d.toasts();
    let _ = d.app.show_profile(false);
    assert!(d.app.in_cloud() && typed(&d).title == "Guide" && !d.toasts().is_empty());
}

#[test]
fn the_data_folder_choice_stays_local() {
    let mut d = desk();
    let (home, other) = (d.app.prefs_dir.clone(), tempfile::tempdir().unwrap());
    d.app.switch_data_folder(Some(other.path().into())).unwrap();
    assert!(d.app.shows_cloud() && d.app.local_folder() == other.path());
    assert!(d.app.switch_data_folder(Some(crate::paths::cloud_dir(&home))).is_err());
    let _ = d.app.show_profile(false);
    assert_eq!(d.app.store.data_dir(), other.path());
}

#[test]
fn a_forgotten_computer_asks_for_a_link() {
    let mut d = desk();
    d.session.hear(vec![FromServer::UnknownKey]).unwrap();
    for s in [State::Stopped(Stopped::UnknownKey), State::Connecting, State::Waiting { until: tokio::time::Instant::now() }] {
        let _ = d.app.update(Message::Cloud(Say::State(s)));
        assert!(d.app.asks_for_link() && d.app.boards.len() == 1);
        assert_eq!(d.app.join.as_ref().unwrap().name, "Robin");
    }
    // The boards stay readable, and it isn't asked again at every try.
    d.app.select_board("b".into());
    let _ = d.app.update(Message::Cloud(Say::State(State::Stopped(Stopped::UnknownKey))));
    assert!(!d.app.asks_for_link() && ui(&d.app).find("a").is_ok());
    let _ = d.app.update(Message::Menu(crate::app::menus::Msg::Toggle(crate::app::menus::MenuId::Waits)));
    let mut window = ui(&d.app);
    window.click("Use a new link").unwrap();
    let all: Vec<_> = window.into_messages().collect();
    all.into_iter().for_each(|m| drop(d.app.update(m)));
    assert!(d.app.asks_for_link());
    d.app.save_prefs();
    assert!(App::start(None, d.app.prefs_dir.clone()).0.asks_for_link());
    let _ = d.app.update(Message::Cloud(Say::State(State::On)));
    assert!(!d.app.asks_for_link());
}

#[test]
fn names_say_who_did_it() {
    let d = desk();
    let words = |app: &App, by, who| app.who(by, who).words();
    use Author::{Claude as Ai, User};
    let all = [(User, Some("robin")), (Ai, Some("robin")), (User, Some("sam")), (Ai, Some("sam")), (User, Some("x")), (User, None)];
    assert_eq!(all.map(|(by, who)| words(&d.app, by, who)), ["You", "AI", "Sam", "Sam's AI", "Someone", "Someone"]);
    assert_eq!((d.app.who(User, Some("robin")).letter, d.app.who(User, Some("sam")).color), ("R".into(), crate::theme::resolve("green")));
    let (_d, local) = crate::app::tests::test_app();
    assert_eq!([User, Ai].map(|by| words(&local, by, None)), ["You", "AI"]);
}

#[test]
fn the_big_undo_is_my_own() {
    use crate::app::activity_panel::{self, Msg};
    let mut d = desk();
    let mine = d.app.run_op(named("a", "mine")).unwrap();
    d.sam(named("b", "Sam's"));
    d.see();
    assert!(activity_panel::rows(&d.app)[0].text.contains("Sam's") || activity_panel::rows(&d.app)[1].text.contains("Sam's"));
    assert_eq!(activity_panel::last_undoable(&d.app).unwrap().id, mine.id);
    let _ = d.app.update(Message::Activity(Msg::UndoLast));
    assert_eq!(d.cards(), ["a", "Sam's", "c"]);
    assert!(activity_panel::last_undoable(&d.app).is_none_or(|e| e.who.as_deref() == Some("robin")));
}

#[test]
fn others_changes_can_be_put_back() {
    use crate::app::activity_panel::{self, Msg};
    let mut d = desk();
    crate::app::anim::set_on(false);
    d.sam(named("a", "Sam's"));
    d.see();
    let _ = d.app.update(Message::Activity(Msg::Toggle));
    d.app.size = iced::Size::new(1300.0, 800.0);
    let theirs = activity_panel::rows(&d.app)[0].id.clone();
    {
        let mut ui = ui(&d.app);
        assert_eq!(["Put back", "Sam", "Undo"].map(|w| ui.find(w).is_ok()), [true, true, false]);
    }
    let _ = d.app.update(Message::Activity(Msg::Undo(theirs)));
    d.send();
    d.see();
    assert_eq!(d.cards(), ["a", "b", "c"]);
    assert_eq!(activity_panel::rows(&d.app)[0].who.as_deref(), Some("robin"));
    let _ = d.app.update(Message::Key(keys::Action::Undo));
    d.send();
    assert_eq!(d.cards(), ["Sam's", "b", "c"]);
    let _ = d.app.update(Message::Key(keys::Action::Undo));
    assert_eq!(d.cards(), ["Sam's", "b", "c"], "there's nothing else of mine");
    let _ = d.app.update(Message::Key(keys::Action::Redo));
    assert_eq!(d.cards(), ["a", "b", "c"]);
    crate::app::anim::set_on(true);
}

#[test]
fn the_team_is_read_again_when_it_changes() {
    let mut d = desk();
    let mut team = d.app.account.as_ref().unwrap().team.clone();
    team.people[1].name = "Samantha".into();
    d.session.hear(vec![FromServer::Team { team }]).unwrap();
    let file = d.app.store.data_dir().join("cloud.json");
    let event = crate::app::watch::classify_path(d.app.store.data_dir(), &file).unwrap();
    let _ = d.app.update(Message::Disk(vec![event]));
    assert_eq!(d.app.who(Author::User, Some("sam")).words(), "Samantha");
}

/// What the whole window looks like and answers.
pub fn ui(app: &App) -> iced_test::Simulator<'_, Message> {
    iced_test::Simulator::with_size(iced::Settings { default_font: iced::Font::with_name("Segoe UI"), ..Default::default() }, app.size, app.view())
}
