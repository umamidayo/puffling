use super::*;
use crate::app::cloud::tests::{Desk, desk, ui};
use crate::app::menus::Msg as M;
use crate::app::{filter_bar, top_bar};
use crate::cloud::line::Say;
use jiff::ToSpan;
use kanban_core::ops::{CardPatch, Op};

const PAGE: &str = "one\n\ntwo\n\nthree\n";

fn patch(id: &str, patch: CardPatch) -> Op {
    Op::UpdateCard { card_id: id.into(), patch }
}
fn named(id: &str, title: &str) -> Op {
    patch(id, CardPatch { title: Some(title.into()), ..Default::default() })
}
fn write(text: &str) -> Op {
    Op::WriteDoc { title: "Guide".into(), text: Some(text.into()) }
}

/// Newest first: Sam gave me "a"; deleted "c", which I renamed; renamed "b" before me; changed the same block.
fn four() -> Desk {
    let mut d = desk();
    for (mine, theirs) in [
        (write(&PAGE.replace("two", "MINE")), write(&PAGE.replace("two", "SAM"))),
        (named("b", "my b"), named("b", "sam's b")),
        (named("c", "my c"), Op::RemoveCard { card_id: "c".into() }),
    ] {
        d.app.store.execute("b", mine).unwrap();
        d.sam(theirs);
        d.send();
    }
    d.sam(patch("a", CardPatch { people: Some(vec!["robin".into()]), ..Default::default() }));
    d.see();
    d
}

fn press(d: &mut Desk, button: &str) {
    let m = d.app.said().iter().flat_map(|s| s.buttons(&d.app)).find(|b| b.0 == button).unwrap_or_else(|| panic!("no {button}")).1;
    let _ = d.app.update(Message::Messages(m));
}

fn toggle(d: &mut Desk) {
    let _ = d.app.update(Message::Menu(M::Toggle(MenuId::Messages)));
}

fn title(d: &Desk, id: &str) -> Option<String> {
    d.app.card(id).map(|c| c.title.clone())
}

#[test]
fn every_message_has_its_buttons() {
    let d = four();
    let words: Vec<Vec<String>> = d.app.said().iter().map(|s| s.buttons(&d.app).into_iter().map(|b| b.0).collect()).collect();
    assert_eq!(words, [vec!["Open it"], vec!["Bring it back"], vec!["Use Sam's", "Keep mine"], vec!["See both"]]);
    assert_eq!(d.app.said()[1].text, "Sam deleted “c”. Your change wasn't saved.");
    assert!(d.app.said().iter().all(|s| glyph(look(&s.notice).0).is_some()));
}

#[test]
fn the_number_is_on_the_dots() {
    let mut d = four();
    let bell = |d: &Desk| ui(&d.app).find(iced_test::selector::id("tool-messages")).is_ok();
    assert_eq!(top_bar::mark(&d.app), (4, amber()));
    let _ = d.app.update(Message::Bar(top_bar::Msg::Pin));
    assert_eq!(top_bar::mark(&d.app).0, 0);
    assert!(bell(&d));
    let _ = d.app.update(Message::Bar(top_bar::Msg::Pin));
    // This computer's boards have none.
    let _ = d.app.update(Message::Profile(crate::app::profile::Msg::Show(false)));
    assert_eq!(top_bar::mark(&d.app).0, 0);
    let _ = d.app.update(Message::Bar(top_bar::Msg::Pin));
    assert!(!bell(&d));

    let mut d = desk();
    let _ = d.app.update(Message::Filter(filter_bar::Msg::Person("sam".into())));
    assert_eq!(top_bar::mark(&d.app), (1, tok().accent));
}

#[test]
fn a_message_goes_once_it_is_dealt_with() {
    let mut d = four();
    toggle(&mut d);
    assert!(ui(&d.app).find("See both").is_ok());
    press(&mut d, "Bring it back");
    assert_eq!((title(&d, "c").as_deref(), d.app.said().len()), (Some("my c"), 3));
    press(&mut d, "Use Sam's");
    assert_eq!((title(&d, "b").as_deref(), d.app.said().len()), (Some("sam's b"), 2));
    assert!(d.app.menu_open(&MenuId::Messages), "more to look at");
    assert!(d.app.said().iter().any(|s| s.page.as_deref() == Some("Guide")));
    press(&mut d, "See both");
    assert!(d.app.menu.is_none());
    for words in ["Guide: which one stays?", "Sam's, there now", "Yours", "Keep both"] {
        assert!(ui(&d.app).find(words).is_ok(), "{words}");
    }
    let Modal::Versions(v) = &d.app.modal else { panic!() };
    let id = v.notice.clone();
    let _ = d.app.update(Message::Messages(Msg::Settle(id, Settle::Both)));
    assert!(matches!(d.app.modal, Modal::None));
    d.send();
    assert_eq!(d.page("Guide"), "one\n\nSAM\n\nMINE\n\nthree\n");
    assert_eq!(d.app.said().len(), 1);
}

#[test]
fn choosing_theirs_can_be_undone() {
    let mut d = four();
    let id = d.app.said().iter().find(|s| s.page.is_some()).unwrap().notice.id.clone();
    d.toasts();
    let _ = d.app.update(Message::Messages(Msg::Both(id.clone())));
    let _ = d.app.update(Message::Messages(Msg::Settle(id.clone(), Settle::Theirs)));
    let t = d.app.toasts.items.last().unwrap().clone();
    assert_eq!((t.text.as_str(), d.app.said().len()), ("Sam's stays", 3));
    let _ = d.app.update(Message::UndoToast(t.id));
    assert!(matches!(&d.app.modal, Modal::Versions(v) if v.notice == id) && d.app.said().len() == 4);
    let _ = d.app.update(Message::Messages(Msg::Settle(id, Settle::Mine)));
    d.send();
    assert_eq!(d.page("Guide"), "one\n\nMINE\n\nthree\n");
}

#[test]
fn messages_are_there_without_a_board() {
    let mut d = desk();
    d.session_hears(kanban_core::sync::wire::FromServer::BoardGone { board: "b".into(), by: Some("sam".into()) });
    d.see();
    d.app.store.ask_again(&kanban_core::cloud::Notice { id: "n".into(), at: jiff::Timestamp::now(), board: None, what: What::Removed { unsent: None } }).unwrap();
    let _ = d.app.show_profile(false);
    let _ = d.app.show_profile(true);
    assert!(d.app.current.is_none() && d.app.said().iter().any(|s| s.notice.id == "n"));
}

#[test]
fn versions_dealt_with_elsewhere_close() {
    let mut d = four();
    let id = d.app.said().iter().find(|s| s.page.is_some()).unwrap().notice.id.clone();
    let _ = d.app.update(Message::Messages(Msg::Both(id.clone())));
    d.app.read_messages();
    assert!(matches!(d.app.modal, Modal::Versions(_)));
    d.app.store.settle(&id, Settle::Both).unwrap();
    d.app.read_messages();
    assert!(matches!(d.app.modal, Modal::None));
}

#[test]
fn the_last_one_closes_the_list() {
    let mut d = four();
    toggle(&mut d);
    for left in (0..4).rev() {
        assert!(d.app.menu_open(&MenuId::Messages));
        let n = &d.app.said()[0].notice;
        let (id, how) = (n.id.clone(), n.ways().last().copied().unwrap());
        let _ = d.app.update(Message::Messages(Msg::Settle(id, how)));
        assert_eq!(d.app.said().len(), left);
    }
    assert!(d.app.menu.is_none());
    toggle(&mut d);
    assert!(ui(&d.app).find("Nothing to look at").is_ok());
}

#[test]
fn open_it_opens_the_card() {
    let mut d = four();
    toggle(&mut d);
    press(&mut d, "Open it");
    assert!(matches!(&d.app.modal, Modal::CardEditor(s) if s.card.id == "a"));
    assert!(d.app.menu.is_none() && d.app.said().len() == 3);
}

#[test]
fn only_what_lasts_is_shown() {
    let now = Timestamp::now();
    let wait = |s: i64| Waits { board: "b".into(), text: "x".into(), at: now.checked_sub(s.seconds()).unwrap() };
    let off = State::Waiting { until: std::time::Instant::now().into() };
    assert_eq!(sending(&State::On, &[], now), None);
    assert_eq!(sending(&State::On, &[wait(1), wait(0)], now), None);
    assert_eq!(sending(&State::On, &[wait(3), wait(1), wait(0)], now).as_deref(), Some("3 waiting"));
    assert_eq!(sending(&off, &[], now).as_deref(), Some("Offline"));
    assert_eq!(sending(&State::Stopped(Stopped::AppTooOld), &[], now).as_deref(), Some("Update needed"));
    assert_eq!(sending(&State::Stopped(Stopped::UnknownKey), &[], now).as_deref(), Some("New link needed"));
}

#[test]
fn what_waits_is_listed() {
    let mut d = desk();
    let until = std::time::Instant::now();
    let _ = d.app.update(Message::Cloud(Say::State(State::Waiting { until: until.into() })));
    let _ = d.app.run_op(named("a", "new"));
    assert_eq!(d.app.waits().len(), 1);
    // A new try every few seconds doesn't make the row come and go.
    let _ = d.app.update(Message::Cloud(Say::State(State::Connecting)));
    assert!(ui(&d.app).find("Offline").is_ok());
    let _ = d.app.update(Message::Menu(M::Toggle(MenuId::Waits)));
    for words in ["1 change waits", "Try now"] {
        assert!(ui(&d.app).find(words).is_ok(), "{words}");
    }
    let _ = d.app.update(Message::Cloud(Say::State(State::On)));
    assert!(d.app.on_its_way());
    d.send();
    let _ = d.app.update(Message::Tick(until));
    assert!(d.app.waits().is_empty() && !d.app.on_its_way());
    assert!(ui(&d.app).find("Offline").is_err());
}

#[test]
fn what_differs_is_lit() {
    let (a, b) = ("Plant it in May, when warm.", "Plant it in October, when warm.");
    let same = alike(a, b);
    let of = |t: &'static str| { let (x, y) = between(t, same); &t[x..y] };
    assert_eq!((same, of(a), of(b)), ((3, 2), "May,", "October,"));
    assert_eq!(alike("a a a", "a a"), (2, 0));
    assert_eq!(alike("", "x"), (0, 0));
    assert_eq!(between("a b", (2, 0)), (3, 3));
}
