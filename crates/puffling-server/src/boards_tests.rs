use super::*;
use crate::db::open;
use kanban_core::model::{Author, Board, Card, Column, Layout, Settings};
use kanban_core::ops::{CardPatch, Op};
use kanban_core::sync::change::Shelved;
use kanban_core::sync::mirror::Mirror;
use std::path::Path;

pub fn now() -> Timestamp {
    Timestamp::now()
}

pub fn board(id: &str) -> BoardCtx {
    let card = Card { id: "a".into(), ..Card::new("a", now()) };
    let column = |id: &str, cards| Column { id: id.into(), name: id.into(), color: "blue".into(), icon: None, wip_limit: None, cards };
    let columns = vec![column("todo", vec![card]), column("done", vec![])];
    let (settings, layout) = (Settings::default(), Layout::default());
    let board = Board { id: id.into(), name: "Plans".into(), icon: None, color: None, settings, layout, looks: Default::default(), columns };
    BoardCtx { board, archive: vec![], docs_dir: Default::default() }
}

pub fn guide() -> Named {
    Named { kind: Shelved::Page, name: "Guide".into(), id: "guide".into() }
}

pub fn title(t: &str) -> Op {
    Op::UpdateCard { card_id: "a".into(), patch: CardPatch { title: Some(t.into()), ..Default::default() } }
}

struct Server {
    db: Connection,
    boards: Boards,
}

fn again(folder: &Path) -> Server {
    Server { db: open(folder).unwrap(), boards: Boards::default() }
}

/// A server with board `b`, and Robin's copy of it.
fn start(folder: &Path) -> (Server, Mirror) {
    let mut s = again(folder);
    s.boards.start(&s.db, board("b"), vec![guide()], vec![], "robin", now()).unwrap();
    s.boards.page(&s.db, "b", "guide", "one\n", "robin").unwrap();
    assert!(s.boards.finish(&mut s.db, "b", "robin").unwrap());
    let w = s.boards.whole(&s.db, "b").unwrap();
    (s, Mirror::open("robin", w.space, w.seq, vec![]))
}

impl Server {
    fn take(&mut self, c: &Change) -> (Answer, bool) {
        self.boards.take(&mut self.db, "b", c.clone(), "robin", now()).unwrap().unwrap()
    }
    /// Robin makes and sends it, and hears the news.
    fn send(&mut self, m: &mut Mirror, op: Op) -> Numbered {
        let c = m.make(op, Author::User, now()).unwrap();
        let (answer, new) = self.take(&c);
        assert!(new);
        let Answer::Done { numbered, .. } = &answer else { panic!("{answer:?}") };
        assert!(m.hear(numbered).is_ok());
        m.answered(&c.id, &answer);
        (**numbered).clone()
    }
}

fn have(seq: u64, last: Option<&str>) -> Have {
    Have { board: "b".into(), seq, last: last.map(Into::into) }
}

#[test]
fn a_change_survives_a_restart_and_counts_once() {
    let d = tempfile::tempdir().unwrap();
    let (mut s, mut m) = start(d.path());
    let c = m.make(title("x"), Author::User, now()).unwrap();
    let first = s.take(&c).0;
    let sum = s.boards.checksum(&s.db, "b").unwrap();
    drop(s);
    let mut s = again(d.path());
    assert_eq!(s.boards.checksum(&s.db, "b").unwrap(), sum);
    assert_eq!(s.take(&c), (first.clone(), false));
    assert_eq!(s.boards.checksum(&s.db, "b").unwrap(), sum);
    // Undoing it works from what is stored.
    let Answer::Done { numbered, .. } = &first else { panic!() };
    assert!(m.hear(numbered).is_ok());
    m.answered(&c.id, &first);
    let u = m.undo(&c.id, Author::User, now()).unwrap();
    assert!(matches!(s.take(&u), (Answer::Done { .. }, true)));
    let twice = Change { id: "twice".into(), ..u };
    assert!(matches!(s.take(&twice), (Answer::Refused(_), false)));
}

#[test]
fn a_board_loads_the_same_from_any_snapshot() {
    let d = tempfile::tempdir().unwrap();
    let (mut s, mut m) = start(d.path());
    for i in 1..=203 {
        let op = match i % 4 {
            0 => title(&format!("t{i}")),
            1 => Op::AddCard { column_id: "done".into(), index: 0, card: Card::new(&format!("c{i}"), now()) },
            2 => Op::WriteDoc { title: "Guide".into(), text: Some(format!("{i}\n\n[[Guide]]\n")) },
            _ => Op::WriteDoc { title: format!("Page {i}"), text: Some("x".into()) },
        };
        s.send(&mut m, op);
        if [99, 100, 101, 203].contains(&i) {
            s = again(d.path());
            assert_eq!(s.boards.checksum(&s.db, "b").unwrap(), (i, m.confirmed.checksum()));
            // Also who touched what, which the checksum leaves out.
            assert_eq!(s.boards.whole(&s.db, "b").unwrap().space, m.confirmed);
        }
    }
    let stored = |s: &Server| s.db.query_row("SELECT space_seq FROM boards", [], |r| r.get::<_, u64>(0)).unwrap();
    assert_eq!(stored(&s), 200);
    s.boards.save_all(&s.db);
    let mut s = again(d.path());
    assert_eq!((stored(&s), s.boards.checksum(&s.db, "b").unwrap()), (203, (203, m.confirmed.checksum())));
}

#[test]
fn a_failed_write_leaves_the_board_as_stored() {
    let d = tempfile::tempdir().unwrap();
    let (mut s, mut m) = start(d.path());
    let before = s.boards.checksum(&s.db, "b").unwrap();
    s.db.execute_batch("CREATE TRIGGER full BEFORE UPDATE OF seq ON boards BEGIN SELECT RAISE(FAIL, 'disk full'); END").unwrap();
    let c = m.make(title("x"), Author::User, now()).unwrap();
    assert!(s.boards.take(&mut s.db, "b", c.clone(), "robin", now()).is_err());
    assert_eq!(s.boards.checksum(&s.db, "b").unwrap(), before);
    s.db.execute_batch("DROP TRIGGER full").unwrap();
    assert!(matches!(s.take(&c), (Answer::Done { numbered, .. }, true) if numbered.seq == 1));
}

#[test]
fn a_change_isnt_decided_twice_when_the_first_answer_cant_be_read() {
    let d = tempfile::tempdir().unwrap();
    let (mut s, mut m) = start(d.path());
    let c = m.make(title("x"), Author::User, now()).unwrap();
    s.take(&c);
    let sum = s.boards.checksum(&s.db, "b").unwrap();
    s.db.execute("UPDATE changes SET who = x'ff'", []).unwrap();
    assert!(s.boards.take(&mut s.db, "b", c, "robin", now()).is_err());
    assert_eq!(s.boards.checksum(&s.db, "b").unwrap(), sum);
}

#[test]
fn a_computer_gets_what_it_missed() {
    let d = tempfile::tempdir().unwrap();
    let (mut s, mut m) = start(d.path());
    let all: Vec<Numbered> = ["1", "2", "3"].map(|t| s.send(&mut m, title(t))).to_vec();
    assert_eq!(since(&s.db, &have(0, None)).unwrap(), Missed::News(all.clone()));
    assert_eq!(since(&s.db, &have(2, Some(&all[1].entry.id))).unwrap(), Missed::News(vec![all[2].clone()]));
    assert_eq!(since(&s.db, &have(3, Some(&all[2].entry.id))).unwrap(), Missed::News(vec![]));
    // Another change under the same number, or more than there are: an older copy of the server was put back.
    assert_eq!(since(&s.db, &have(2, Some("other"))).unwrap(), Missed::Whole { parted: true });
    assert_eq!(since(&s.db, &have(9, Some("other"))).unwrap(), Missed::Whole { parted: true });
    assert_eq!(since(&s.db, &Have { board: "nope".into(), seq: 0, last: None }).unwrap(), Missed::Unknown);
}

#[test]
fn old_answers_are_trimmed_but_never_count_again() {
    let d = tempfile::tempdir().unwrap();
    let (mut s, mut m) = start(d.path());
    let first = m.make(title("0"), Author::User, now()).unwrap();
    let Answer::Done { numbered, .. } = s.take(&first).0 else { panic!() };
    assert!(m.hear(&numbered).is_ok());
    let rest: Vec<Numbered> = (0..4).map(|i| s.send(&mut m, title(&format!("t{i}")))).collect();
    let later = now() + SignedDuration::from_hours(24 * 100);
    // Young, or among the newest: kept.
    s.boards.trim_to(&mut s.db, now(), 2).unwrap();
    s.boards.trim(&mut s.db, later).unwrap();
    assert!(matches!(since(&s.db, &have(0, None)).unwrap(), Missed::News(n) if n.len() == 5));
    s.boards.trim_to(&mut s.db, later, 2).unwrap();
    assert_eq!(since(&s.db, &have(0, None)).unwrap(), Missed::Whole { parted: false });
    assert_eq!(since(&s.db, &have(3, Some(&rest[1].entry.id))).unwrap(), Missed::News(rest[2..].to_vec()));
    let mut s = again(d.path());
    assert_eq!(s.boards.checksum(&s.db, "b").unwrap(), (5, m.confirmed.checksum()));
    assert_eq!(s.take(&first), (Answer::Old, false));
}

#[test]
fn a_deleted_board_comes_back_for_30_days() {
    let d = tempfile::tempdir().unwrap();
    let (mut s, mut m) = start(d.path());
    s.send(&mut m, title("x"));
    s.boards.delete(&s.db, "b", "sam", now()).unwrap();
    assert_eq!(since(&s.db, &have(0, None)).unwrap(), Missed::Gone { by: Some("sam".into()) });
    assert_eq!((list(&s.db).unwrap().len(), deleted(&s.db).unwrap()[0].name.as_str()), (0, "Plans"));
    // A change for it waits until it's back.
    let c = m.make(title("y"), Author::User, now()).unwrap();
    assert!(s.boards.take(&mut s.db, "b", c.clone(), "robin", now()).unwrap().is_none());
    s.boards.trim(&mut s.db, now() + SignedDuration::from_hours(24 * 29)).unwrap();
    s.boards.restore(&s.db, "b").unwrap();
    assert!(s.take(&c).1);
    s.boards.delete(&s.db, "b", "sam", now()).unwrap();
    s.boards.trim(&mut s.db, now() + SignedDuration::from_hours(24 * 31)).unwrap();
    assert!(s.boards.restore(&s.db, "b").is_err() && deleted(&s.db).unwrap().is_empty());
    // It's still known to be deleted, not just unknown.
    assert_eq!(since(&s.db, &have(0, None)).unwrap(), Missed::Gone { by: Some("sam".into()) });
    s.boards.trim(&mut s.db, now() + SignedDuration::from_hours(24 * 200)).unwrap();
    let left: u64 = s.db.query_row("SELECT count(*) FROM changes", [], |r| r.get(0)).unwrap();
    assert_eq!(left, 0);
}

#[test]
fn half_a_copy_is_not_a_board() {
    let d = tempfile::tempdir().unwrap();
    let s = again(d.path());
    let pages = vec![guide(), Named { name: "Plan".into(), id: "plan".into(), ..guide() }];
    let start = |s: &Server, who| s.boards.start(&s.db, board("b"), pages.clone(), vec![], who, now());
    assert!(start(&s, "robin").unwrap().is_empty());
    s.boards.page(&s.db, "b", "guide", "one", "robin").unwrap();
    assert!(s.boards.page(&s.db, "b", "plan", "made up", "sam").is_err());
    assert!(s.boards.page(&s.db, "b", "other", "not on it", "robin").is_err());
    let mut s = again(d.path());
    assert!(matches!(s.boards.finish(&mut s.db, "b", "robin"), Err(Error::No(why)) if why.contains("Plan")));
    assert!(list(&s.db).unwrap().is_empty());
    // It goes on where it stopped, for its maker only.
    assert!(start(&s, "sam").is_err());
    assert_eq!(start(&s, "robin").unwrap(), ["guide"]);
    s.boards.page(&s.db, "b", "plan", "two", "robin").unwrap();
    assert!(s.boards.finish(&mut s.db, "b", "robin").unwrap());
    // Its maker may not have heard that.
    assert_eq!(start(&s, "robin").unwrap(), ["guide", "plan"]);
    assert!(!s.boards.finish(&mut s.db, "b", "robin").unwrap());
    assert_eq!(list(&s.db).unwrap(), ["b"]);
    // One that's never finished goes after a day.
    s.boards.start(&s.db, board("c"), pages.clone(), vec![], "robin", now()).unwrap();
    s.boards.trim(&mut s.db, now() + SignedDuration::from_hours(25)).unwrap();
    assert_eq!(s.db.query_row("SELECT count(*) FROM boards", [], |r| r.get::<_, u64>(0)).unwrap(), 1);
}
