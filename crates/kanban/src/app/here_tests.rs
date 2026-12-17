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
