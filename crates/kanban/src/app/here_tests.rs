use super::*;
use crate::app::cloud::tests::{Desk, desk, ui};
use crate::app::docs::Msg as D;
use crate::app::docs::editor::Msg as E;
use crate::cloud::line::{Orders, Say, handle};
use iced::widget::text_editor::{Action, Edit, Motion};
use kanban_core::markdown::{self, Kind};
use kanban_core::ops::Op;

fn blocks(all: &[&str]) -> Vec<Block> {
    all.iter().map(|t| Block::new(Kind::Text, *t)).collect()
}

fn caret(block: usize, before: &str) -> Caret {
    let n = before.chars().count();
    Caret { block, at: n, near: before.chars().skip(n.saturating_sub(NEAR)).collect(), typing: false }
}

#[test]
fn a_cursor_finds_its_words() {
    let page = ["first words here", "the second one"];
    let at = |c: &Caret, all: &[&str]| find(c, &blocks(all));
    let c = caret(1, "the second");
    assert_eq!(at(&c, &page), Some((1, 10)));
    assert_eq!(at(&c, &["first words here", "Oh the second one"]), Some((1, 13)), "letters typed before it here");
    assert_eq!(at(&c, &["first", "a new block", "the second one"]), Some((2, 10)), "a block came above");
    assert_eq!(at(&c, &["the second one"]), None, "that block isn't here");
    assert_eq!(at(&caret(0, "añ🎉"), &["añ🎉b"]), Some((0, 7)));
    assert_eq!(at(&c, &["first", "short"]), Some((1, 5)), "its words are gone");
    assert_eq!(at(&c, &["first", "🎉🎉"]), Some((1, 8)));
    assert_eq!(at(&c, &["first", ""]), Some((1, 0)));
    // What they just typed isn't here yet.
    assert_eq!(at(&caret(1, "the second, new"), &["first", "Oh the second one"]), Some((1, 13)));
    assert_eq!(at(&caret(0, ""), &["abc"]), Some((0, 0)));
    // Of the same words, those nearest to it.
    assert_eq!(at(&caret(0, "one two one"), &["Oh one two one two one"]), Some((0, 14)));
}

/// The desk with a line that keeps what it's told.
fn lined() -> (Desk, Orders) {
    let mut d = desk();
    let (line, orders) = handle();
    let _ = d.app.update(Message::Cloud(Say::Line(line)));
    (d, orders)
}

fn doc(d: &mut Desk, m: D) {
    let _ = d.app.update(Message::Docs(m));
}

fn guide(d: &mut Desk) -> String {
    let _ = d.app.update(Message::Tab(BoardTab::Docs));
    doc(d, D::Open("Guide".into()));
    d.app.docs.open.as_ref().unwrap().id.clone().unwrap()
}

#[test]
fn i_am_where_i_look() {
    let (mut d, orders) = lined();
    let on = |o: &Orders| o.spot.borrow().clone().map(|s| s.on);
    assert_eq!(on(&orders), Some(On::Board));
    let _ = d.app.update(Message::OpenCard("a".into()));
    assert_eq!(on(&orders), Some(On::Card { id: "a".into() }));
    let _ = d.app.update(Message::CloseModal);
    let id = guide(&mut d);
    assert_eq!(on(&orders), Some(On::Page { id: id.clone(), caret: None }));
    for a in [Action::Move(Motion::DocumentEnd), Action::Edit(Edit::Insert('ñ'))] {
        doc(&mut d, D::Editor(E::Edit(1, a)));
    }
    let typed = |typing| Some(On::Page { id: id.clone(), caret: Some(Caret { block: 1, at: 4, near: "twoñ".into(), typing }) });
    assert_eq!(on(&orders), typed(true));
    let now = Instant::now();
    let _ = d.app.update(Message::Tick(now + Duration::from_millis(1000)));
    assert_eq!(on(&orders), typed(true));
    let _ = d.app.update(Message::Tick(now + Duration::from_millis(2100)));
    assert_eq!(on(&orders), typed(false));
    // Looking at something else on this computer is nobody's business.
    let _ = d.app.update(Message::Profile(crate::app::profile::Msg::Show(false)));
    assert_eq!(on(&orders), None);
    let _ = d.app.update(Message::Profile(crate::app::profile::Msg::Show(true)));
    assert!(on(&orders).is_some());
    d.app.tray.hidden = true;
    let _ = d.app.update(Message::Ctrl(false));
    assert_eq!(on(&orders), None);
}

fn sam_is(d: &mut Desk, on: On) {
    let all = vec![("robin".into(), Spot { board: "b".into(), on: On::Board }), ("sam".into(), Spot { board: "b".into(), on })];
    let _ = d.app.update(Message::Cloud(Say::Here(all)));
}

#[test]
fn everyone_is_shown_where_they_are() {
    let mut d = desk();
    assert!(ui(&d.app).find(iced_test::selector::id("faces")).is_err());
    sam_is(&mut d, On::Card { id: "a".into() });
    assert!(ui(&d.app).find(iced_test::selector::id("faces")).is_ok());
    assert!(ui(&d.app).find("Sam has this open").is_ok());
    let said = |d: &Desk| d.app.here_groups()[0].strips.iter().map(|s| format!("{}: {}", s.label, s.note)).collect::<Vec<_>>();
    assert_eq!(said(&d), ["Sam: Has “a” open"], "not oneself");
    let id = guide(&mut d);
    sam_is(&mut d, On::Page { id: id.clone(), caret: Some(Caret { typing: true, ..caret(1, "tw") }) });
    assert_eq!(said(&d), ["Sam: Typing in Guide"]);
    assert_eq!(d.app.at_page("Guide").len(), 1);
    let mark = |typing| Mark::Caret { at: 2, name: "Sam".into(), color: crate::theme::resolve("green"), typing };
    assert_eq!(d.app.marks(d.app.docs.open.as_ref().unwrap()), HashMap::from([(1, vec![mark(true)])]));
    // It's the same page under another name.
    d.sam(Op::RenameDoc { from: "Guide".into(), to: "Handbook".into() });
    d.see();
    assert_eq!(said(&d), ["Sam: Typing in Handbook"]);
    sam_is(&mut d, On::Card { id: "gone".into() });
    assert_eq!(said(&d), ["Sam: Looking at the board"]);
    // Nobody's there any more: the open list closes.
    let _ = d.app.update(Message::Menu(MenuMsg::Toggle(MenuId::Here)));
    assert!(ui(&d.app).find("Looking at the board").is_ok());
    let _ = d.app.update(Message::Cloud(Say::Here(vec![])));
    assert!(d.app.menu.is_none() && ui(&d.app).find(iced_test::selector::id("faces")).is_err());
    // On this computer's boards nobody is ever shown.
    sam_is(&mut d, On::Board);
    let _ = d.app.update(Message::Profile(crate::app::profile::Msg::Show(false)));
    assert_eq!(d.app.others().count(), 0);
}

#[test]
fn who_is_in_the_page_sees_the_words_soon() {
    let mut d = desk();
    let id = guide(&mut d);
    let saved_within = |d: &mut Desk, ms: u64| {
        doc(d, D::Editor(E::Edit(0, Action::Edit(Edit::Insert('x')))));
        let _ = d.app.update(Message::Tick(Instant::now() + Duration::from_millis(ms)));
        let saved = d.app.docs.open.as_ref().unwrap().dirty_at.is_none();
        let _ = d.app.update(Message::Tick(Instant::now() + Duration::from_secs(1)));
        assert!(d.app.docs_step().is_none(), "nothing is looked at once it's saved");
        saved
    };
    assert!(!saved_within(&mut d, 300));
    sam_is(&mut d, On::Board);
    assert!(!saved_within(&mut d, 300), "Sam is elsewhere");
    sam_is(&mut d, On::Page { id, caret: None });
    assert!(saved_within(&mut d, 300));
}

#[test]
fn a_click_goes_where_they_are() {
    let mut d = desk();
    sam_is(&mut d, On::Card { id: "b".into() });
    let go = |d: &mut Desk| drop(d.app.update(Message::Here(Msg::Go("sam".into()))));
    go(&mut d);
    assert!(matches!(&d.app.modal, Modal::CardEditor(s) if s.card.id == "b"));
    let _ = d.app.update(Message::CloseModal);
    let id = guide(&mut d);
    doc(&mut d, D::Open("Plan".into()));
    sam_is(&mut d, On::Page { id, caret: None });
    go(&mut d);
    assert_eq!(d.app.docs.open.as_ref().unwrap().title, "Guide");
    sam_is(&mut d, On::Board);
    go(&mut d);
    assert!(d.app.tab == BoardTab::Board);
}

#[test]
fn new_words_shine_in_their_writers_color() {
    let mut d = desk();
    guide(&mut d);
    let write = |text: &str| Op::WriteDoc { title: "Guide".into(), text: Some(text.into()) };
    d.sam(write("one\n\ntwo ñandu\n\nthree\n\nfour\n"));
    d.see();
    let green = crate::theme::resolve("green");
    let shining = |d: &Desk| {
        let mut all: Vec<_> = d.app.marks(d.app.docs.open.as_ref().unwrap()).into_iter().flat_map(|(i, m)| m.into_iter().map(move |m| (i, m))).collect();
        all.sort_by_key(|m| m.0);
        all.into_iter().map(|(i, m)| if let Mark::Wash { range, color, .. } = m { assert_eq!(color, green); (i, range) } else { panic!() }).collect::<Vec<_>>()
    };
    assert_eq!(shining(&d), [(1, 3..10), (3, 0..4)]);
    // My own words don't, also when an undo brings them back.
    doc(&mut d, D::Open("Plan".into()));
    guide(&mut d);
    assert_eq!(shining(&d), []);
    for a in [Action::Move(Motion::DocumentEnd), Action::Edit(Edit::Insert('!'))] {
        doc(&mut d, D::Editor(E::Edit(0, a)));
    }
    let _ = d.app.update(Message::Tick(Instant::now() + Duration::from_millis(600)));
    d.send();
    d.see();
    doc(&mut d, D::Undo(false));
    assert_eq!(markdown::serialize(&d.app.docs.open.as_ref().unwrap().page), "one\n\ntwo ñandu\n\nthree\n\nfour\n");
    assert_eq!(shining(&d), []);
    // Nor does what another program of mine wrote.
    d.app.store.execute("b", write("one\n\nMINE\n\nthree\n\nfour\n")).unwrap();
    d.see();
    assert_eq!(d.app.docs.open.as_ref().unwrap().page.blocks[1].text, "MINE");
    assert_eq!(shining(&d), []);
}

#[test]
fn a_lost_connection_stops_typing() {
    let mut d = desk();
    let id = guide(&mut d);
    let typing = On::Page { id, caret: Some(Caret { typing: true, ..caret(0, "o") }) };
    sam_is(&mut d, typing.clone());
    assert!(d.app.here.others_type());
    let later = Instant::now() + STILL;
    let _ = d.app.update(Message::Tick(later));
    assert!(!d.app.here.others_type() && d.app.others().count() == 1);
    // Somebody else moving says theirs again, too.
    sam_is(&mut d, typing);
    assert!(!d.app.here.others_type());
}

/// Pictures of what a team sees, in `FIT_DIR`.
#[test]
#[ignore = "writes pictures for a person to look at"]
fn team_pictures() {
    use kanban_core::model::Card;
    let dir = std::path::PathBuf::from(std::env::var_os("FIT_DIR").expect("set FIT_DIR"));
    let mut d = desk();
    let named = |id: &str, title: &str| Op::UpdateCard { card_id: id.into(), patch: kanban_core::ops::CardPatch { title: Some(title.into()), people: Some(vec!["sam".into(), "robin".into()]), ..Default::default() } };
    let add = |id: &str, t: &str| Op::AddCard { column_id: "todo".into(), index: 0, card: Card { id: id.into(), ..Card::new(t, jiff::Timestamp::now()) } };
    for op in [named("a", "Pick a host"), named("b", "Write the guide"), add("x", "Feed the birds"), add("y", "Book the room")] {
        d.sam(op);
    }
    let page = "# The plan\n\nThe server puts everyone's changes in order. Each computer keeps a **full copy**, so a click never waits, and what you do offline is sent later.\n\nPeople join with a link that works once.\n\n> [!tip] Good to know\n> Nothing is lost when two people write at once.\n\n```powershell\nGet-Date\n```\n";
    d.sam(Op::WriteDoc { title: "Guide".into(), text: Some(page.into()) });
    d.see();
    d.app.prefs.animations = false;
    d.app.anims.enabled = false;
    d.app.apply_look();
    d.app.size = iced::Size::new(1100.0, 700.0);
    let shot = |app: &mut App, name: &str| {
        app.toasts.items.clear();
        let mut ui = ui(app);
        for _ in 0..4 {
            let _ = ui.simulate([iced::Event::Window(iced::window::Event::RedrawRequested(Instant::now()))]);
        }
        assert!(ui.snapshot(&crate::theme::app_theme()).unwrap().matches_image(dir.join(format!("{name}.png"))).unwrap());
    };
    sam_is(&mut d, On::Card { id: "a".into() });
    shot(&mut d.app, "board");
    let _ = d.app.update(Message::Menu(MenuMsg::Toggle(MenuId::Here)));
    shot(&mut d.app, "here");
    d.app.menu = None;
    let id = guide(&mut d);
    let at = |block, before: &str, typing| On::Page { id: id.clone(), caret: Some(Caret { typing, ..caret(block, before) }) };
    let text = d.app.docs.open.as_ref().unwrap().page.blocks[1].text.clone();
    for (name, on) in [("typing", at(1, &text[..90], true)), ("resting", at(1, &text, false)), ("first", at(0, "The p", true)), ("callout", at(3, "Nothing is", true)), ("code", at(4, "Get-D", true))] {
        sam_is(&mut d, on);
        shot(&mut d.app, name);
    }
    doc(&mut d, D::List(true));
    shot(&mut d.app, "pages");
    doc(&mut d, D::List(false));
    d.app.prefs.animations = true;
    d.app.apply_look();
    d.sam(Op::WriteDoc { title: "Guide".into(), text: Some(page.replace("full copy", "whole copy").replace("works once", "works once, for seven days")) });
    d.see();
    shot(&mut d.app, "shine");
    d.app.prefs.animations = false;
    d.app.apply_look();
    // Messages, with one of each kind.
    let _ = d.app.update(Message::Tab(BoardTab::Board));
    let write = |t: &str| Op::WriteDoc { title: "Plan".into(), text: Some(t.into()) };
    let of = |id: &str, t: &str| Op::UpdateCard { card_id: id.into(), patch: kanban_core::ops::CardPatch { title: Some(t.into()), ..Default::default() } };
    for (mine, theirs) in [(write("Plant it in May, when it's warm.\n"), write("Plant it in October, when it's warm.\n")), (of("b", "Finish the guide"), of("b", "Write the whole guide")), (of("x", "Feed all birds"), Op::RemoveCard { card_id: "x".into() })] {
        d.app.store.execute("b", mine).unwrap();
        d.sam(theirs);
        d.send();
    }
    d.sam(Op::UpdateCard { card_id: "y".into(), patch: kanban_core::ops::CardPatch { people: Some(vec!["robin".into()]), ..Default::default() } });
    d.see();
    shot(&mut d.app, "number");
    let _ = d.app.update(Message::Menu(MenuMsg::Toggle(MenuId::Messages)));
    shot(&mut d.app, "messages");
    let clash = d.app.said().iter().find(|s| matches!(s.notice.what, kanban_core::cloud::What::Clash { .. })).unwrap().notice.id.clone();
    let _ = d.app.update(Message::Messages(crate::app::messages::Msg::Both(clash)));
    shot(&mut d.app, "versions");
    d.app.modal = Modal::None;
    let _ = d.app.update(Message::Cloud(Say::State(crate::cloud::line::State::Waiting { until: Instant::now().into() })));
    let _ = d.app.run_op(of("a", "Pick the host"));
    let _ = d.app.update(Message::Menu(MenuMsg::Toggle(MenuId::Waits)));
    shot(&mut d.app, "waits");
    d.app.menu = None;
    let _ = crate::app::team::tests::online(&mut d.app);
    crate::app::team::tests::make_owner(&mut d.app, "robin");
    let _ = d.app.update(Message::Team(crate::app::team::Msg::Open));
    shot(&mut d.app, "team");
}

#[test]
#[ignore = "measures; run by hand in release"]
fn how_long_it_takes() {
    let (mut d, _orders) = lined();
    let long = "Some words that make up a paragraph of the usual length, so that it wraps once or twice.";
    let page = |typed: &str| Op::WriteDoc { title: "Guide".into(), text: Some((0..80).map(|i| format!("{long} {i}{}\n\n", if i == 40 { typed } else { "" })).collect()) };
    d.sam(page(""));
    d.see();
    let id = guide(&mut d);
    let mut typed = String::new();
    let mut all = Vec::new();
    for i in 0..60 {
        typed.push('x');
        d.sam(page(&typed));
        let near: String = format!("{long} 40{typed}").chars().rev().take(NEAR).collect::<Vec<_>>().into_iter().rev().collect();
        let at = long.len() + 3 + i + 1;
        let spot = Spot { board: "b".into(), on: On::Page { id: id.clone(), caret: Some(Caret { block: 40, at, near, typing: true }) } };
        let t = Instant::now();
        let _ = d.app.update(Message::Disk(vec![crate::app::watch::DiskEvent::Board("b".into())]));
        let disk = t.elapsed();
        let t = Instant::now();
        let _ = d.app.update(Message::Cloud(Say::Here(vec![("sam".into(), spot)])));
        drop(d.app.view());
        all.push((disk, t.elapsed()));
    }
    let worst = |f: fn(&(Duration, Duration)) -> Duration| { let mut v: Vec<_> = all.iter().map(f).collect(); v.sort(); (v[30], v[59]) };
    println!("new words (median, worst): {:?}; a cursor and the view: {:?}", worst(|a| a.0), worst(|a| a.1));

    let show = |d: &mut Desk, cloud| {
        let t = Instant::now();
        let _ = d.app.update(Message::Profile(crate::app::profile::Msg::Show(cloud)));
        drop(d.app.view());
        t.elapsed()
    };
    show(&mut d, false);
    for i in 0..10 {
        let id = d.app.store.create_board(&format!("Board {i}"), kanban_core::presets::Preset::Simple).unwrap();
        let column = d.app.store.load_board(&id).unwrap().board.columns[0].id.clone();
        for c in 0..60 {
            d.app.store.execute(&id, Op::AddCard { column_id: column.clone(), index: 0, card: kanban_core::model::Card::new(&format!("Card {c}"), jiff::Timestamp::now()) }).unwrap();
        }
    }
    show(&mut d, true);
    let times: Vec<_> = (0..10).map(|i| show(&mut d, i % 2 == 1)).collect();
    println!("switching, to 10 boards of 60 cards and back: {times:?}");
}
