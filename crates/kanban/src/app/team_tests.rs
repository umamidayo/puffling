use super::*;
use crate::app::cloud::tests::{Desk, desk, ui};
use crate::cloud::line::{Order, Orders, Say, handle};

/// The window with a line that only notes what's asked.
pub fn online(app: &mut App) -> Orders {
    let (line, orders) = handle();
    for say in [Say::Line(line), Say::State(Line::On)] {
        let _ = app.update(Message::Cloud(say));
    }
    orders
}

pub fn asked(o: &mut Orders) -> Option<Ask> {
    match o.all.try_recv() {
        Ok(Order::Ask(what, _)) => Some(what),
        _ => None,
    }
}

pub fn make_owner(app: &mut App, id: &str) {
    app.account.as_mut().unwrap().team.people.iter_mut().for_each(|p| p.owner = p.id == id);
}

fn open(app: &mut App) -> Orders {
    let orders = online(app);
    send(app, Msg::Open);
    orders
}

fn send(app: &mut App, m: Msg) {
    let _ = app.update(msg(m));
}

fn list(app: &App) -> &State {
    let Modal::Team(s) = &app.modal else { panic!("the list is closed") };
    s
}

fn sees(app: &App, words: &str) -> bool {
    ui(app).find(words).is_ok()
}

#[test]
fn the_owner_sees_more() {
    let mut d = desk();
    let team = |d: &Desk| d.app.account.as_ref().unwrap().team.clone();
    let sam = || "sam".to_string();
    assert_eq!(acts(&team(&d), "robin", "sam"), []);
    assert_eq!(acts(&team(&d), "robin", "robin"), [Act::Look, Act::Computers("robin".into()), Act::Leave]);
    let _orders = open(&mut d.app);
    assert!(!sees(&d.app, "Invite") && sees(&d.app, "Owner"));
    make_owner(&mut d.app, "robin");
    assert!(sees(&d.app, "Invite"));
    assert_eq!(acts(&team(&d), "robin", "sam"), [Act::Computers(sam()), Act::NewLink(sam()), Act::MakeOwner(sam()), Act::Remove(sam())]);
    assert_eq!(acts(&team(&d), "robin", "robin"), [Act::Look, Act::Computers("robin".into())]);
}

#[test]
fn a_link_is_made_and_copied() {
    let mut d = desk();
    let mut orders = open(&mut d.app);
    make_owner(&mut d.app, "robin");
    d.app.account.as_mut().unwrap().address = "https://boards.example.com".into();
    send(&mut d.app, Msg::Invite);
    assert_eq!(asked(&mut orders), Some(Ask::Invite));
    assert!(list(&d.app).busy);
    send(&mut d.app, Msg::Invite);
    assert_eq!(asked(&mut orders), None, "one is on its way");
    send(&mut d.app, Msg::Linked(Ok(serde_json::json!({ "code": "abc" }))));
    assert!(sees(&d.app, "https://boards.example.com/join/abc") && sees(&d.app, "Works once, for 7 days. Send it to one person."));
    send(&mut d.app, Msg::Copy);
    assert!(d.toasts()[0].starts_with("Copied"));
    send(&mut d.app, Msg::Do(Act::NewLink("sam".into())));
    assert_eq!(asked(&mut orders), Some(Ask::InviteFor { person: "sam".into() }));
    send(&mut d.app, Msg::Linked(Err("no".into())));
    assert!(list(&d.app).link.is_none() && d.toasts() == ["no"]);
}

#[test]
fn removing_asks_once() {
    let mut d = desk();
    let mut orders = open(&mut d.app);
    make_owner(&mut d.app, "robin");
    send(&mut d.app, Msg::Person("sam".into()));
    let all = [
        (Act::Remove("sam".into()), Ask::RemovePerson { id: "sam".into() }),
        (Act::Leave, Ask::Leave),
        (Act::MakeOwner("sam".into()), Ask::HandOver { to: "sam".into() }),
        (Act::DropComputer("pc".into()), Ask::RemoveComputer { id: "pc".into() }),
    ];
    for (act, what) in all {
        send(&mut d.app, Msg::Do(act.clone()));
        assert_eq!(asked(&mut orders), None);
        if act == Act::Remove("sam".into()) {
            assert!(sees(&d.app, "Remove Sam?") && sees(&d.app, "Their boards go from their computer"));
        }
        send(&mut d.app, Msg::Do(act));
        assert_eq!(asked(&mut orders), Some(what));
        send(&mut d.app, Msg::Done(Ok(Value::Null)));
        send(&mut d.app, Msg::Person("sam".into()));
    }
}

#[test]
fn offline_says_so() {
    let mut d = desk();
    let mut orders = open(&mut d.app);
    make_owner(&mut d.app, "robin");
    let until = tokio::time::Instant::now();
    let _ = d.app.update(Message::Cloud(Say::State(Line::Waiting { until })));
    make_owner(&mut d.app, "robin");
    for m in [Msg::Invite, Msg::Do(Act::Remove("sam".into())), Msg::Do(Act::Remove("sam".into())), Msg::Do(Act::DropLink("x".into()))] {
        send(&mut d.app, m);
    }
    assert!(asked(&mut orders).is_none() && sees(&d.app, "You're offline") && !list(&d.app).busy);
    let mut ui = ui(&d.app);
    let at = ui.find("Invite").unwrap().bounds().center();
    ui.point_at(at);
    let _ = ui.simulate(iced_test::simulator::click());
    assert!(!ui.into_messages().any(|m| matches!(m, Message::Team(_))));
}

#[test]
fn my_look_can_be_changed() {
    let mut d = desk();
    let mut orders = open(&mut d.app);
    send(&mut d.app, Msg::Person("robin".into()));
    send(&mut d.app, Msg::Do(Act::Look));
    assert_eq!(list(&d.app).look, Some(("Robin".into(), "pink".into())));
    for m in [Msg::Name(" ".into()), Msg::SaveLook] {
        send(&mut d.app, m);
    }
    assert_eq!(asked(&mut orders), None);
    for m in [Msg::Name("Bob".into()), Msg::Color("blue"), Msg::SaveLook] {
        send(&mut d.app, m);
    }
    assert_eq!(asked(&mut orders), Some(Ask::Look { name: "Bob".into(), color: "blue".into() }));
}

#[test]
fn removed_while_the_list_is_open() {
    let mut d = desk();
    let _orders = open(&mut d.app);
    std::fs::remove_dir_all(d.app.store.data_dir()).unwrap();
    let _ = d.app.update(Message::Cloud(Say::Gone(None)));
    assert!(matches!(d.app.modal, Modal::None) && !d.app.in_cloud() && d.app.account.is_none());
    // An answer that comes after that changes nothing.
    send(&mut d.app, Msg::Done(Ok(Value::Null)));
}

#[test]
fn the_server_can_be_moved_by_hand() {
    let mut d = desk();
    let mut orders = open(&mut d.app);
    send(&mut d.app, Msg::Part(Part::Server));
    for bad in ["", "http://boards.example.com", "a b"] {
        send(&mut d.app, Msg::Address(bad.into()));
        send(&mut d.app, Msg::Go);
        assert!(orders.all.try_recv().is_err() && d.toasts().len() == 1);
    }
    send(&mut d.app, Msg::Address("boards.example.com/".into()));
    send(&mut d.app, Msg::Go);
    assert!(matches!(orders.all.try_recv(), Ok(Order::To(to)) if to == "https://boards.example.com"));
}

#[test]
fn every_part_of_the_list_can_be_shown() {
    let mut d = desk();
    let _orders = open(&mut d.app);
    for part in [Part::Links, Part::Computers("robin".into()), Part::Deleted, Part::Server] {
        send(&mut d.app, Msg::Part(part));
        assert!(sees(&d.app, "Team"));
    }
    for icon in ["users", "user-plus", "pencil", "monitor", "key-round", "crown", "log-out", "copy", "trash-2", "server", "rotate-ccw", "plus"] {
        assert!(crate::icons::builtin(icon).is_some(), "{icon}");
    }
    let now: ZonedDateTime = "2026-12-16T10:00:00[UTC]".parse().unwrap();
    let ago = |h: i64| last_here(now.timestamp() - jiff::SignedDuration::from_hours(h), &now);
    assert_eq!([1, 12, 24 * 3, 24 * 30].map(ago), ["Last here today", "Last here yesterday", "Last here on Sunday", "Last here on Nov 16"]);
}
