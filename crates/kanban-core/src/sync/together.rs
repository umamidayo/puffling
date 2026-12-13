//! What people get when they change one board at the same time.
use super::Dice;
use super::change::{Change, Named, Shelved, Stage};
use super::fit::{Refusal, Replaced, Thing};
use super::mirror::{Lost, Mirror, Seen};
use super::referee::{Answer, Numbered, Referee};
use super::space::Space;
use super::text::Clash;
use super::wire::{MAX_PAGE, MAX_PARTS};
use crate::model::{Author, Card, ChecklistItem, Comment, Entry, EntryKind};
use crate::ops::test_util::{ctx, now};
use crate::ops::{CardPatch, ColumnPatch, Op, Stamp};
use crate::shelf::{Memory, Shelf};

struct Server {
    referee: Referee<Memory>,
    records: std::collections::HashMap<String, (String, Option<Answer>)>,
}

impl Server {
    fn new(space: Space) -> Server {
        Server { referee: Referee::new(space, 0), records: Default::default() }
    }
    fn take(&mut self, change: Change, who: &str, now: jiff::Timestamp) -> Answer {
        let id = change.id.clone();
        let answer = self.referee.take(change, who, now, &self.records);
        self.records.entry(id).or_insert_with(|| (who.into(), Some(answer.clone())));
        answer
    }
}

impl std::ops::Deref for Server {
    type Target = Referee<Memory>;
    fn deref(&self) -> &Referee<Memory> {
        &self.referee
    }
}

struct Room {
    server: Server,
    people: Vec<Mirror>,
}

const WHO: [&str; 3] = ["robin", "sam", "mika"];
const ROBIN: usize = 0;
const SAM: usize = 1;

/// A board with cards `a` and `b` in To do, pages Guide and Plan, and three people who have all of it.
fn room() -> Room {
    let mut start = Space::new(ctx(), Memory::default());
    for (title, text) in [("Guide", "one\n\ntwo\n\nthree\n"), ("Plan", "see [[Guide]]\n")] {
        let names = [Named { kind: Shelved::Page, name: title.into(), id: format!("id-{}", title.to_lowercase().replace(' ', "-")) }];
        start.play(&write(title, text), &Stamp { by: Author::User, who: None, now: now() }, &names).unwrap();
    }
    let people = WHO.iter().map(|w| Mirror::open(w, start.clone(), 0, Vec::new())).collect();
    Room { server: Server::new(start), people }
}

fn patch(id: &str, p: CardPatch) -> Op {
    Op::UpdateCard { card_id: id.into(), patch: p }
}
fn title(id: &str, t: &str) -> Op {
    patch(id, CardPatch { title: Some(t.into()), ..Default::default() })
}
fn tags(id: &str, t: &[&str]) -> Op {
    patch(id, CardPatch { tags: Some(t.iter().map(|t| t.to_string()).collect()), ..Default::default() })
}
fn write(title: &str, text: &str) -> Op {
    Op::WriteDoc { title: title.into(), text: Some(text.into()) }
}
fn unwrite(title: &str) -> Op {
    Op::WriteDoc { title: title.into(), text: None }
}
fn rename(from: &str, to: &str) -> Op {
    Op::RenameDoc { from: from.into(), to: to.into() }
}
fn file(name: &str) -> Op {
    Op::AddFile { name: name.into(), size: 3, hash: "00".into() }
}
fn unfile(name: &str) -> Op {
    Op::RemoveFile { name: name.into() }
}
fn archive(id: &str) -> Op {
    Op::ArchiveCard { card_id: id.into() }
}
fn restore(id: &str) -> Op {
    Op::RestoreCard { card_id: id.into(), to_column: None, to_index: None }
}
fn to(id: &str, column: &str, to_index: usize) -> Op {
    Op::MoveCard { card_id: id.into(), to_column: column.into(), to_index }
}
fn new_card(id: &str) -> Card {
    Card { id: id.into(), ..Card::new(id, now()) }
}
fn add(column: &str, index: usize, id: &str) -> Op {
    Op::AddCard { column_id: column.into(), index, card: new_card(id) }
}

impl Room {
    fn make(&mut self, who: usize, op: Op) -> Change {
        self.people[who].make(op, Author::User, now()).unwrap()
    }
    fn undo(&mut self, who: usize, c: &Change) -> Change {
        self.people[who].undo(&c.id, Author::User, now()).unwrap()
    }
    /// The server decides about everything `who` has waiting, and everyone hears of it.
    fn send(&mut self, who: usize) -> Vec<Answer> {
        let waiting = self.people[who].pending.clone();
        waiting.into_iter().map(|c| self.take(who, c)).collect()
    }
    fn take(&mut self, who: usize, c: Change) -> Answer {
        let id = c.id.clone();
        let answer = self.server.take(c, WHO[who], now());
        if let Answer::Done { numbered, .. } = &answer {
            for p in &mut self.people {
                p.hear(numbered).unwrap();
            }
        }
        self.people[who].answered(&id, &answer);
        answer
    }
    /// Both make a change without knowing of the other's. Sam's comes first; Robin gets the answer.
    fn clash(&mut self, sam: Op, robin: Op) -> Answer {
        self.make(SAM, sam);
        self.make(ROBIN, robin);
        self.send(SAM);
        self.send(ROBIN).pop().unwrap()
    }
    fn column(&self, i: usize) -> Vec<&str> {
        self.server.space.ctx.board.columns[i].cards.iter().map(|c| c.id.as_str()).collect()
    }
    fn col(&self, i: usize) -> String {
        self.server.space.ctx.board.columns[i].id.clone()
    }
    fn card(&self, id: &str) -> &Card {
        self.server.space.ctx.board.columns.iter().flat_map(|c| &c.cards).find(|c| c.id == id).unwrap()
    }
    fn page(&self, title: &str) -> String {
        self.server.space.shelf.page(title).unwrap()
    }
    /// Everyone sees what the server has.
    fn alike(&self) {
        for p in &self.people {
            assert!(p.pending.is_empty());
            assert_eq!(p.shown.checksum(), self.server.space.checksum(), "{:?}\n{:?}", p.shown, self.server.space);
        }
    }
}

type Gain = (Vec<Replaced>, Vec<(Thing, Clash)>, Vec<(Shelved, String, String)>);

fn done(a: Answer) -> Gain {
    match a {
        Answer::Done { replaced, clashes, renamed, .. } => (replaced, clashes, renamed),
        a => panic!("{a:?}"),
    }
}
fn smooth(a: Answer) {
    assert_eq!(done(a), Default::default());
}
fn refused(a: Answer) -> Refusal {
    match a {
        Answer::Refused(r) => r,
        a => panic!("{a:?}"),
    }
}
fn since(what: &str) -> Refusal {
    Refusal::ChangedSince { what: what.into(), who: Some("sam".into()) }
}
fn gone(what: &str) -> Refusal {
    Refusal::Gone { what: what.into(), who: Some("sam".into()) }
}

#[test]
fn different_fields_both_count() {
    let mut r = room();
    smooth(r.clash(title("a", "Sam's"), patch("a", CardPatch { priority: Some(Some("p".into())), ..Default::default() })));
    assert_eq!((r.card("a").title.as_str(), r.card("a").priority.as_deref()), ("Sam's", Some("p")));
    r.alike();
}

#[test]
fn the_last_title_wins_and_the_other_is_reported() {
    let mut r = room();
    let (replaced, ..) = done(r.clash(title("a", "Sam's"), title("a", "Robin's")));
    assert_eq!(r.card("a").title, "Robin's");
    let value = CardPatch { title: Some("Sam's".into()), ..Default::default() };
    assert_eq!(replaced, [Replaced { card: "a".into(), value, who: Some("sam".into()) }]);
    // The same change by both is no clash.
    smooth(r.clash(title("a", "Same"), title("a", "Same")));
    r.alike();
}

#[test]
fn several_changes_in_a_row_are_no_clash() {
    let mut r = room();
    for t in ["1", "2", "3"] {
        r.make(ROBIN, title("a", t));
    }
    r.send(ROBIN).into_iter().for_each(smooth);
    assert_eq!(r.card("a").title, "3");
    r.alike();
}

#[test]
fn tags_people_and_descriptions_are_merged() {
    let mut r = room();
    r.make(SAM, tags("a", &["x"]));
    r.send(SAM);
    smooth(r.clash(tags("a", &["x", "s"]), tags("a", &["r"])));
    assert_eq!(r.card("a").tags, ["s", "r"]);
    let people = |v: &[&str]| patch("a", CardPatch { people: Some(v.iter().map(|s| s.to_string()).collect()), ..Default::default() });
    smooth(r.clash(people(&["sam"]), people(&["robin"])));
    assert_eq!(r.card("a").people, ["sam", "robin"]);
    let says = |s: &str| patch("a", CardPatch { description: Some(s.into()), ..Default::default() });
    r.make(SAM, says("one\n\ntwo"));
    r.send(SAM);
    smooth(r.clash(says("ONE\n\ntwo"), says("one\n\nTWO")));
    assert_eq!(r.card("a").description, "ONE\n\nTWO");
    let (_, clashes, _) = done(r.clash(says("sam\n\nTWO"), says("robin\n\nTWO")));
    assert_eq!(clashes, [(Thing::Card("a".into()), Clash { block: 0, mine: "robin".into(), theirs: "sam".into() })]);
    r.alike();
}

#[test]
fn ticks_are_merged_also_when_an_ai_rewrites_the_list() {
    let mut r = room();
    let list = |v: Vec<ChecklistItem>| patch("a", CardPatch { checklist: Some(v), ..Default::default() });
    let item = |t: &str, d| ChecklistItem::new(t.into(), d);
    r.make(SAM, list(vec![item("one", false), item("two", false)]));
    r.send(SAM);
    let ids: Vec<_> = r.card("a").checklist.iter().map(|i| i.id.clone()).collect();
    assert!(ids.iter().all(Option::is_some));
    let mut ticked = r.card("a").checklist.clone();
    ticked[1].done = true;
    smooth(r.clash(list(ticked), list(vec![item("one", true), item("two", false), item("three", false)])));
    let now: Vec<_> = r.card("a").checklist.iter().map(|i| (i.text.as_str(), i.done)).collect();
    assert_eq!(now, [("one", true), ("two", true), ("three", false)]);
    assert_eq!(r.card("a").checklist[0].id, ids[0]);
    r.alike();
}

#[test]
fn a_card_lands_after_its_neighbour() {
    let mut r = room();
    let (todo, doing) = (r.col(0), r.col(1));
    for (i, id) in ["c", "d"].into_iter().enumerate() {
        r.make(SAM, add(&todo, 2 + i, id));
    }
    r.send(SAM);
    // Robin puts d after a, while Sam puts c first.
    smooth(r.clash(to("c", &todo, 0), to("d", &todo, 1)));
    assert_eq!(r.column(0), ["c", "a", "d", "b"]);
    // Robin puts b after d, which Sam takes elsewhere: the place by number counts.
    smooth(r.clash(to("d", &doing, 0), to("b", &todo, 3)));
    assert_eq!((r.column(0), r.column(1)), (vec!["c", "a", "b"], vec!["d"]));
    // First stays first.
    smooth(r.clash(to("a", &todo, 0), to("b", &todo, 0)));
    assert_eq!(r.column(0), ["b", "a", "c"]);
    // A new card goes after its neighbour too.
    smooth(r.clash(to("c", &todo, 0), add(&todo, 1, "e")));
    assert_eq!(r.column(0), ["c", "b", "e", "a"]);
    r.alike();
}

#[test]
fn columns_land_after_their_neighbour() {
    let mut r = room();
    let ids: Vec<String> = (0..3).map(|i| r.col(i)).collect();
    let to = |i: usize, to_index| Op::MoveColumn { column_id: ids[i].clone(), to_index };
    smooth(r.clash(to(2, 0), to(0, 1)));
    let now: Vec<String> = (0..3).map(|i| r.col(i)).collect();
    assert_eq!(now, [&*ids[2], &ids[1], &ids[0]]);
    r.alike();
}

#[test]
fn a_change_to_an_archived_or_deleted_card_is_refused() {
    let mut r = room();
    assert_eq!(refused(r.clash(archive("a"), title("a", "x"))), gone("a"));
    let doing = r.col(1);
    assert_eq!(refused(r.clash(Op::RemoveCard { card_id: "b".into() }, to("b", &doing, 0))), gone("b"));
    r.alike();
}

#[test]
fn a_card_for_a_lost_column_goes_to_the_first() {
    let mut r = room();
    let (doing, last) = (r.col(1), r.col(2));
    smooth(r.clash(Op::RemoveColumn { column_id: last.clone() }, add(&last, 0, "n")));
    assert_eq!(r.column(0), ["n", "a", "b"]);
    // And a column that got a card meanwhile can't go.
    assert!(matches!(refused(r.clash(add(&doing, 0, "m"), Op::RemoveColumn { column_id: doing.clone() })), Refusal::Invalid(_)));
    r.alike();
}

#[test]
fn my_layout_is_not_shared() {
    let mut r = room();
    let op = Op::SetLayout { layout: Default::default() };
    assert!(r.people[ROBIN].make(op.clone(), Author::User, now()).is_err());
    assert!(r.people[ROBIN].pending.is_empty());
    for (id, op) in [("x", op.clone()), ("y", Op::Batch { ops: vec![op] })] {
        let c = Change { id: id.into(), op, ..r.make(ROBIN, title("a", "x")) };
        assert_eq!(refused(r.take(ROBIN, c)), Refusal::NotShared);
    }
}

#[test]
fn undo_takes_back_only_what_is_mine() {
    let mut r = room();
    let mine = r.make(ROBIN, tags("a", &["r"]));
    r.send(ROBIN);
    r.make(SAM, tags("a", &["r", "s"]));
    r.undo(ROBIN, &mine);
    r.send(SAM);
    r.send(ROBIN).into_iter().for_each(smooth);
    assert_eq!(r.card("a").tags, ["s"]);
    // A page: only my block, also when I have seen the other's by then.
    let mine = r.make(ROBIN, write("Guide", "ONE\n\ntwo\n\nthree\n"));
    r.send(ROBIN);
    r.make(SAM, write("Guide", "ONE\n\ntwo\n\nTHREE\n"));
    r.send(SAM);
    r.undo(ROBIN, &mine);
    assert_eq!(r.people[ROBIN].shown.shelf.page("Guide").unwrap(), "one\n\ntwo\n\nTHREE\n");
    r.send(ROBIN).into_iter().for_each(smooth);
    assert_eq!(r.page("Guide"), "one\n\ntwo\n\nTHREE\n");
    r.alike();
}

#[test]
fn undo_refuses_what_was_changed_since() {
    let mut r = room();
    let board = |n: &str| Op::RenameBoard { name: n.into() };
    for (mine, theirs, what) in [
        (title("a", "Robin's"), title("a", "Sam's"), "Sam's"),
        (write("Guide", "ONE\n\ntwo\n\nthree\n"), write("Guide", "1\n\ntwo\n\nthree\n"), "Guide"),
        (rename("Plan", "Ideas"), rename("Ideas", "Dreams"), "Dreams"),
    ] {
        let c = r.make(ROBIN, mine);
        r.send(ROBIN);
        r.make(SAM, theirs.clone());
        r.undo(ROBIN, &c);
        r.send(SAM);
        assert_eq!(refused(r.send(ROBIN).pop().unwrap()), since(what), "{theirs:?}");
    }
    let c = r.make(ROBIN, board("R"));
    r.send(ROBIN);
    r.make(SAM, board("S"));
    r.undo(ROBIN, &c);
    r.send(SAM);
    assert!(matches!(refused(r.send(ROBIN).pop().unwrap()), Refusal::ChangedSince { .. }));
    assert_eq!(r.server.space.ctx.board.name, "S");
    r.alike();
}

#[test]
fn a_change_is_taken_back_once() {
    let mut r = room();
    let (todo, doing, done) = (r.col(0), r.col(1), r.col(2));
    let c = r.make(ROBIN, to("a", &doing, 0));
    r.send(ROBIN);
    // Robin's other computer undoes it too, not knowing of the first.
    let again = r.people[ROBIN].undo(&c.id, Author::User, now()).unwrap();
    r.people[ROBIN].pending.clear();
    let first = r.undo(ROBIN, &c);
    r.send(ROBIN).into_iter().for_each(smooth);
    assert_eq!(r.column(0), ["a", "b"]);
    r.make(SAM, to("a", &done, 0));
    r.send(SAM);
    assert!(matches!(r.take(ROBIN, again), Answer::Refused(Refusal::Invalid(_))));
    assert_eq!(r.column(2), ["a"]);
    assert!(r.people[ROBIN].undo(&c.id, Author::User, now()).is_err());
    // Taking back the undo is something else.
    r.make(SAM, to("a", &todo, 0));
    r.send(SAM);
    r.undo(ROBIN, &first);
    r.send(ROBIN).into_iter().for_each(smooth);
    assert_eq!(r.column(1), ["a"]);
    r.alike();
}

#[test]
fn bringing_back_a_card_keeps_the_names_under_its_comments() {
    let mut r = room();
    let comment = |who: Option<&str>| Comment { id: "hi".into(), author: Author::User, text: "hi".into(), at: now(), who: who.map(Into::into) };
    r.make(SAM, Op::AddComment { card_id: "a".into(), comment: comment(None) });
    r.send(SAM);
    assert_eq!(r.card("a").comments[0].who.as_deref(), Some("sam"));
    let gone = r.make(ROBIN, Op::RemoveCard { card_id: "a".into() });
    r.send(ROBIN);
    r.undo(ROBIN, &gone);
    r.send(ROBIN).into_iter().for_each(smooth);
    assert_eq!(r.card("a").comments[0].who.as_deref(), Some("sam"));
    // But nobody can make up someone else's words, not even by calling it an undo.
    let made_up = |id: &str| Card { comments: vec![comment(Some("sam"))], ..new_card(id) };
    let mut c = r.make(ROBIN, add("", 0, "n"));
    c.op = Op::AddCard { column_id: r.col(0), index: 0, card: made_up("n") };
    let mut undo = r.make(ROBIN, add("", 0, "m"));
    (undo.op, undo.undoes) = (Op::AddCard { column_id: r.col(0), index: 0, card: made_up("m") }, Some(gone.id.clone()));
    r.take(ROBIN, c);
    refused(r.take(ROBIN, undo));
    assert_eq!(r.card("n").comments[0].who.as_deref(), Some("robin"));
    r.alike();
}

#[test]
fn a_batch_is_all_or_nothing() {
    let mut r = room();
    let both = Op::Batch { ops: vec![archive("a"), archive("b")] };
    assert_eq!(refused(r.clash(Op::RemoveCard { card_id: "b".into() }, both)), gone("b"));
    assert_eq!(r.column(0), ["a"]);
    let mixed = Op::Batch { ops: vec![title("a", "x"), write("Guide", "x")] };
    assert!(r.people[ROBIN].make(mixed, Author::User, now()).is_err());
    r.alike();
}

#[test]
fn a_batch_is_fitted_part_by_part() {
    let mut r = room();
    let (todo, doing) = (r.col(0), r.col(1));
    let both = Op::Batch { ops: vec![to("a", &doing, 0), to("b", &doing, 1), tags("a", &["r"])] };
    let c = r.make(ROBIN, both);
    r.make(SAM, add(&doing, 0, "s"));
    r.make(SAM, tags("a", &["s"]));
    r.send(SAM);
    r.send(ROBIN).into_iter().for_each(smooth);
    assert_eq!(r.column(1), ["a", "b", "s"]);
    assert_eq!(r.card("a").tags, ["s", "r"]);
    r.undo(ROBIN, &c);
    r.send(ROBIN).into_iter().for_each(smooth);
    assert_eq!((r.column(0), r.column(1)), (vec!["a", "b"], vec!["s"]));
    assert_eq!((r.card("a").tags.as_slice(), todo), (&["s".to_string()][..], r.col(0)));
    r.alike();
}

#[test]
fn two_paragraphs_of_a_page_both_count() {
    let mut r = room();
    smooth(r.clash(write("Guide", "ONE\n\ntwo\n\nthree\n"), write("Guide", "one\n\ntwo\n\nTHREE\n")));
    assert_eq!(r.page("Guide"), "ONE\n\ntwo\n\nTHREE\n");
    let (_, clashes, _) = done(r.clash(write("Guide", "ONE\n\nsam\n\nTHREE\n"), write("Guide", "ONE\n\nrobin\n\nTHREE\n\nmore\n")));
    assert_eq!(clashes, [(Thing::Page("id-guide".into()), Clash { block: 1, mine: "robin".into(), theirs: "sam".into() })]);
    assert_eq!(r.page("Guide"), "ONE\n\nsam\n\nTHREE\n\nmore\n");
    r.alike();
}

#[test]
fn writing_follows_a_rename() {
    let mut r = room();
    // Sam renames the page and gives its old name to a new one.
    r.make(SAM, rename("Guide", "Manual"));
    r.make(SAM, write("Guide", "new\n"));
    r.make(ROBIN, write("Guide", "one\n\ntwo\n\nthree\n\nmore\n"));
    r.make(ROBIN, write("Plan", "see [[Guide]] and [[Guide|this]], not [[Guide 2]]\n"));
    r.make(ROBIN, patch("a", CardPatch { links: Some(vec!["Guide".into()]), ..Default::default() }));
    r.send(SAM);
    r.send(ROBIN).into_iter().for_each(smooth);
    assert_eq!(r.page("Manual"), "one\n\ntwo\n\nthree\n\nmore\n");
    assert_eq!(r.page("Guide"), "new\n");
    assert_eq!(r.page("Plan"), "see [[Manual]] and [[Manual|this]], not [[Guide 2]]\n");
    assert_eq!(r.card("a").links, ["Manual"]);
    r.alike();
}

#[test]
fn pages_that_swapped_names_stay_themselves() {
    let mut r = room();
    for (from, to) in [("Guide", "x"), ("Plan", "Guide"), ("x", "Plan")] {
        r.make(SAM, rename(from, to));
    }
    r.make(ROBIN, write("Guide", "one\n\ntwo\n\nthree\n\n[[Plan]] [[Guide]]\n"));
    r.send(SAM);
    r.send(ROBIN).into_iter().for_each(smooth);
    assert_eq!(r.page("Plan"), "one\n\ntwo\n\nthree\n\n[[Guide]] [[Plan]]\n");
    r.alike();
}

#[test]
fn a_deleted_page_comes_back_with_my_text() {
    let mut r = room();
    smooth(r.clash(unwrite("Guide"), write("Guide", "one\n\ntwo\n\nmine\n")));
    assert_eq!(r.page("Guide"), "one\n\ntwo\n\nmine\n");
    // Its name was taken meanwhile.
    r.make(SAM, unwrite("Guide"));
    r.make(SAM, write("Guide", "new\n"));
    r.make(ROBIN, write("Guide", "one\n\ntwo\n\nagain\n"));
    r.send(SAM);
    let (.., renamed) = done(r.send(ROBIN).pop().unwrap());
    assert_eq!(renamed, [(Shelved::Page, "Guide".into(), "Guide (2)".into())]);
    assert_eq!((r.page("Guide"), r.page("Guide (2)")), ("new\n".into(), "one\n\ntwo\n\nagain\n".into()));
    r.alike();
}

#[test]
fn two_new_pages_with_one_name() {
    let mut r = room();
    r.make(SAM, write("Notes", "sam\n"));
    r.make(ROBIN, write("notes", "robin\n"));
    r.make(ROBIN, write("notes", "robin\n\nmore\n"));
    r.send(SAM);
    let answers = r.send(ROBIN);
    assert_eq!(done(answers[0].clone()).2, [(Shelved::Page, "notes".into(), "notes (2)".into())]);
    smooth(answers[1].clone());
    assert_eq!((r.page("Notes"), r.page("notes (2)")), ("sam\n".into(), "robin\n\nmore\n".into()));
    // Also when there was such a page before.
    r.make(SAM, unwrite("Notes"));
    r.send(SAM);
    r.clash(write("Notes", "sam\n"), write("Notes", "robin\n"));
    assert_eq!(r.page("Notes"), "sam\n");
    assert_eq!(r.server.space.shelf.titles().unwrap(), ["Guide", "Notes", "notes (2)", "Notes (3)", "Plan"]);
    r.alike();
}

#[test]
fn two_new_photos_keep_their_own_picture() {
    let mut r = room();
    r.make(SAM, file("cat.png"));
    r.make(ROBIN, file("cat.png"));
    r.make(ROBIN, write("Guide", "one\n\ntwo\n\nthree\n\n![[cat.png|300]]\n"));
    r.make(ROBIN, write("Guide", "one\n\ntwo\n\nthree\n\n![[cat.png|300]]\n\nend\n"));
    r.send(SAM);
    let answers = r.send(ROBIN);
    assert_eq!(done(answers[0].clone()).2, [(Shelved::File, "cat.png".into(), "cat (2).png".into())]);
    smooth(answers[2].clone());
    assert_eq!(r.page("Guide"), "one\n\ntwo\n\nthree\n\n![[cat (2).png|300]]\n\nend\n");
    assert_eq!(r.server.space.shelf.files(), ["cat (2).png", "cat.png"]);
    r.alike();
}

#[test]
fn a_late_delete_is_refused() {
    let mut r = room();
    r.make(SAM, file("cat.png"));
    r.send(SAM);
    let remove = || Op::RemoveCard { card_id: "a".into() };
    assert_eq!(refused(r.clash(title("a", "Fix login"), remove())), since("Fix login"));
    assert_eq!(refused(r.clash(write("Guide", "x\n"), unwrite("Guide"))), since("Guide"));
    // Deleting it again, having seen the change, counts.
    for op in [remove(), unwrite("Guide"), unfile("cat.png")] {
        r.make(ROBIN, op);
        r.send(ROBIN).into_iter().for_each(smooth);
    }
    // Delete forever, after someone had it back on the board and archived it again.
    r.make(SAM, archive("b"));
    r.send(SAM);
    r.make(ROBIN, Op::PurgeArchived { card_id: "b".into() });
    for op in [restore("b"), title("b", "B"), archive("b")] {
        r.make(SAM, op);
    }
    r.send(SAM);
    assert_eq!(refused(r.send(ROBIN).pop().unwrap()), since("B"));
    // A file that was removed and brought back.
    r.make(SAM, file("dog.png"));
    r.send(SAM);
    r.make(ROBIN, unfile("dog.png"));
    let c = r.make(SAM, unfile("dog.png"));
    r.undo(SAM, &c);
    r.send(SAM);
    assert_eq!(refused(r.send(ROBIN).pop().unwrap()), since("dog.png"));
    r.alike();
}

#[test]
fn my_own_changes_dont_stop_my_delete() {
    let mut r = room();
    r.make(ROBIN, title("a", "x"));
    r.people[ROBIN].make(title("a", "by my AI"), Author::Claude, now()).unwrap();
    r.make(ROBIN, Op::RemoveCard { card_id: "a".into() });
    r.send(ROBIN).into_iter().for_each(smooth);
    r.alike();
}

#[test]
fn the_history_says_who_and_what() {
    let mut r = room();
    let c = r.make(ROBIN, title("a", "x"));
    r.undo(ROBIN, &c);
    let entries: Vec<_> = r.send(ROBIN).into_iter().map(|a| match a { Answer::Done { numbered, .. } => numbered.entry, a => panic!("{a:?}") }).collect();
    assert_eq!((entries[0].text.as_str(), entries[0].who.as_deref(), &entries[0].id), ("Renamed “a” to “x”", Some("robin"), &c.id));
    assert_eq!((entries[1].text.as_str(), entries[1].kind.as_str(), entries[1].undoes.as_ref()), ("Undid: Renamed “a” to “x”", "undo", Some(&c.id)));
}

#[test]
fn a_repeated_change_counts_once() {
    let mut r = room();
    let c = r.make(ROBIN, tags("a", &["r"]));
    let first = r.take(ROBIN, c.clone());
    r.make(SAM, tags("a", &["s"]));
    r.send(SAM);
    assert_eq!(r.take(ROBIN, c.clone()), first);
    assert_eq!((r.server.seq, r.card("a").tags.as_slice()), (2, &["s".to_string()][..]));
    // Someone else's id is not a way to their answer.
    assert!(matches!(r.server.take(c, "sam", now()), Answer::Refused(Refusal::Invalid(_))));
    r.alike();
}

#[test]
fn a_waiting_change_hides_and_comes_back() {
    let mut r = room();
    r.make(ROBIN, tags("a", &["r"]));
    r.make(SAM, archive("a"));
    r.send(SAM);
    assert!(r.people[ROBIN].shown.ctx.board.find_card("a").is_none());
    assert_eq!(r.people[ROBIN].pending.len(), 1);
    r.make(SAM, restore("a"));
    r.send(SAM);
    let (c, k) = r.people[ROBIN].shown.ctx.board.find_card("a").unwrap();
    assert_eq!(r.people[ROBIN].shown.ctx.board.columns[c].cards[k].tags, ["r"]);
    r.send(ROBIN).into_iter().for_each(smooth);
    r.alike();
}

#[test]
fn an_answer_before_the_news_doesnt_make_it_blink() {
    let mut r = room();
    let c = r.make(ROBIN, title("a", "x"));
    let answer = r.server.take(c.clone(), "robin", now());
    let robin = &mut r.people[ROBIN];
    assert!(robin.answered(&c.id, &answer).is_some());
    assert!(robin.answered(&c.id, &answer).is_none());
    assert_eq!(robin.shown.card_title("a").as_deref(), Some("x"));
    let Answer::Done { numbered, .. } = answer else { panic!() };
    robin.hear(&numbered).unwrap();
    assert!(robin.pending.is_empty());
    assert_eq!(robin.shown.card_title("a").as_deref(), Some("x"));
}

#[test]
fn a_clash_is_told_even_when_the_first_answer_is_lost() {
    let mut r = room();
    let mine = r.make(ROBIN, write("Guide", "robin\n\ntwo\n\nthree\n"));
    r.make(SAM, write("Guide", "sam\n\ntwo\n\nthree\n"));
    r.send(SAM);
    // The server counts it, the news arrives, and the answer doesn't.
    let Answer::Done { numbered, .. } = r.server.take(mine.clone(), "robin", now()) else { panic!() };
    let robin = &mut r.people[ROBIN];
    robin.hear(&numbered).unwrap();
    assert_eq!(robin.shown.checksum(), robin.confirmed.checksum());
    // So it still waits, is sent again, and its answer has the lost paragraph.
    let again = robin.pending[0].clone();
    let answer = r.server.take(again, "robin", now());
    assert!(matches!(&answer, Answer::Done { clashes, .. } if clashes[0].1.mine == "robin"));
    let robin = &mut r.people[ROBIN];
    assert!(robin.answered(&mine.id, &answer).is_some());
    assert!(robin.answered(&mine.id, &answer).is_none());
    assert!(robin.pending.is_empty());
}

#[test]
fn an_old_checklist_keeps_both_peoples_ticks() {
    let mut board = ctx();
    board.board.columns[0].cards[0].checklist = ["milk", "eggs", "eggs", "bread"].map(|t| ChecklistItem::new(t.into(), false)).to_vec();
    let start = Space::new(board, Memory::default());
    let people = WHO.iter().map(|w| Mirror::open(w, start.clone(), 0, Vec::new())).collect();
    let mut r = Room { server: Server::new(start), people };
    let tick = |r: &mut Room, who: usize, i: usize| {
        let mut l = r.people[who].shown.ctx.board.columns[0].cards[0].checklist.clone();
        l[i].done = true;
        r.make(who, patch("a", CardPatch { checklist: Some(l), ..Default::default() }));
    };
    tick(&mut r, SAM, 0);
    tick(&mut r, ROBIN, 2);
    tick(&mut r, ROBIN, 3);
    r.send(SAM);
    r.send(ROBIN).into_iter().for_each(smooth);
    let now: Vec<_> = r.card("a").checklist.iter().map(|i| (i.text.as_str(), i.done)).collect();
    assert_eq!(now, [("milk", true), ("eggs", false), ("eggs", true), ("bread", true)]);
    r.alike();
}

#[test]
fn undoing_a_delete_leaves_a_page_that_is_back_alone() {
    let mut r = room();
    let c = r.make(ROBIN, unwrite("Guide"));
    r.make(SAM, write("Guide", "one\n\ntwo\n\nsam\n"));
    r.send(ROBIN);
    r.send(SAM);
    assert_eq!(r.people[ROBIN].undo(&c.id, Author::User, now()), Err(since("Guide")));
    assert_eq!(r.page("Guide"), "one\n\ntwo\n\nsam\n");
}

#[test]
fn the_notice_names_who_set_the_field() {
    const MIKA: usize = 2;
    let mut r = room();
    let due = |d: &str| CardPatch { due: Some(Some(d.parse().unwrap())), ..Default::default() };
    r.make(ROBIN, patch("a", CardPatch { title: Some("Robin's".into()), ..due("2026-12-01") }));
    r.make(MIKA, title("a", "Mika's"));
    r.send(MIKA);
    r.make(SAM, patch("a", due("2026-12-02")));
    let doing = r.col(1);
    r.make(SAM, to("a", &doing, 0));
    r.send(SAM);
    let (replaced, ..) = done(r.send(ROBIN).pop().unwrap());
    let by = |who: &str, value| Replaced { card: "a".into(), value, who: Some(who.into()) };
    assert_eq!(replaced, [by("mika", CardPatch { title: Some("Mika's".into()), ..Default::default() }), by("sam", due("2026-12-02"))]);
}

#[test]
fn a_checklist_item_reworded_by_both_is_reported() {
    let mut r = room();
    let list = |v: Vec<ChecklistItem>| patch("a", CardPatch { checklist: Some(v), ..Default::default() });
    r.make(SAM, list(["call", "tidy"].map(|t| ChecklistItem::new(t.into(), false)).to_vec()));
    r.send(SAM);
    let reword = |i: usize, t: &str, r: &Room| {
        let mut l = r.card("a").checklist.clone();
        l[i].text = t.into();
        l
    };
    let (sams, robins) = (reword(0, "call Dana", &r), reword(0, "phone", &r));
    let (replaced, ..) = done(r.clash(list(sams.clone()), list(robins)));
    let value = CardPatch { checklist: Some(vec![sams[0].clone()]), ..Default::default() };
    assert_eq!(replaced, [Replaced { card: "a".into(), value, who: Some("sam".into()) }]);
    let (sams, robins) = (reword(0, "call Dana", &r), reword(1, "tidy up", &r));
    smooth(r.clash(list(sams), list(robins)));
    r.alike();
}

#[test]
fn a_change_made_to_be_slow_is_not() {
    let mut r = room();
    let t = std::time::Instant::now();
    r.make(ROBIN, write("Guide", &"[[".repeat(50_000)));
    r.make(ROBIN, write("Guide", &"*a".repeat(50_000)));
    let items = |n: usize| (0..n).map(|i| ChecklistItem::new(format!("{i}"), false)).collect::<Vec<_>>();
    r.make(ROBIN, patch("a", CardPatch { checklist: Some(items(20_000)), tags: Some((0..20_000).map(|i| i.to_string()).collect()), ..Default::default() }));
    r.make(ROBIN, patch("a", CardPatch { checklist: Some(items(20_000).into_iter().rev().collect()), ..Default::default() }));
    r.send(ROBIN);
    assert!(t.elapsed().as_secs() < 10, "{:?}", t.elapsed());
    r.alike();
}

#[test]
fn an_old_answer_lets_go_of_the_change() {
    let mut r = room();
    let c = r.make(ROBIN, title("a", "x"));
    assert!(r.people[ROBIN].answered(&c.id, &Answer::Old).is_some());
    assert!(r.people[ROBIN].pending.is_empty());
    // The server gives that answer for a change whose own answer it has thrown away.
    r.server.records.insert(c.id.clone(), ("robin".into(), None));
    assert_eq!(r.server.take(c, "robin", now()), Answer::Old);
    assert_eq!(r.server.seq, 0);
}

#[test]
fn a_comment_from_the_future_gets_todays_time() {
    let mut r = room();
    let later = now() + jiff::SignedDuration::from_hours(9000);
    let comment = Comment { id: "x".into(), author: Author::User, text: "hi".into(), at: later, who: None };
    let c = r.people[ROBIN].make(Op::AddComment { card_id: "a".into(), comment }, Author::User, later).unwrap();
    smooth(r.take(ROBIN, c));
    assert!(r.card("a").comments[0].at <= now());
    r.alike();
}

#[test]
fn a_change_too_large_for_the_cloud_is_refused() {
    let mut r = room();
    let parts = |n: usize| Op::Batch { ops: vec![Op::Batch { ops: vec![title("a", "x"); n] }] };
    assert!(matches!(r.people[ROBIN].make(parts(MAX_PARTS), Author::User, now()), Err(Refusal::Invalid(_))));
    assert!(r.people[ROBIN].make(parts(MAX_PARTS - 1), Author::User, now()).is_ok());
    // Too deep to be read back from what's stored.
    let deep = (0..61).fold(title("a", "x"), |op, _| Op::Batch { ops: vec![op] });
    assert!(matches!(r.people[ROBIN].make(deep, Author::User, now()), Err(Refusal::Invalid(_))));
    let long = write("Guide", &"x".repeat(MAX_PAGE + 1));
    assert!(matches!(r.people[ROBIN].make(long, Author::User, now()), Err(Refusal::Invalid(_))));
}

/// Boards and pages become folders and files on everyone's computer.
#[test]
fn ids_that_could_harm_a_computer_are_refused() {
    for id in ["../x", "..", "A", "a b", "", "con", "c:x", &"x".repeat(65)] {
        let mut board = ctx();
        board.board.id = id.into();
        assert!(Space::received(board, vec![], vec![]).is_err(), "{id}");
        let page = Named { kind: Shelved::Page, name: "Plan".into(), id: id.into() };
        assert!(Space::received(ctx(), vec![(page.clone(), String::new())], vec![]).is_err(), "{id}");
        let mut r = room();
        let c = r.people[ROBIN].make(write("Plan", "x"), Author::User, now()).unwrap();
        assert!(matches!(r.server.take(Change { id: id.into(), ..c.clone() }, "robin", now()), Answer::Refused(_)), "{id}");
        assert!(matches!(r.server.take(Change { names: vec![page], ..c }, "robin", now()), Answer::Refused(_)), "{id}");
    }
}

#[test]
fn a_board_to_share_is_checked() {
    let page = |name: &str, id: &str| (Named { kind: Shelved::Page, name: name.into(), id: id.into() }, "text".to_string());
    let bad = |board: crate::ops::BoardCtx, pages| assert!(matches!(Space::received(board, pages, vec![]), Err(Refusal::Invalid(_))));
    bad(ctx(), vec![page("Guide", "1"), page("guide", "2")]);
    bad(ctx(), vec![page("Guide", "1"), page("Plan", "1")]);
    bad(ctx(), vec![page("../Guide", "1")]);
    bad(ctx(), vec![(page("Guide", "1").0, "x".repeat(MAX_PAGE + 1))]);
    let mut twice = ctx();
    twice.board.columns[1].cards = vec![new_card("a")];
    bad(twice, vec![]);
    // Names in it would be made up by the sender.
    let mut named = ctx();
    let card = &mut named.board.columns[0].cards[0];
    card.comments = vec![Comment { id: "x".into(), author: Author::User, text: "hi".into(), at: now(), who: Some("sam".into()) }];
    (card.people, card.last_moved_who) = (vec!["sam".into()], Some("sam".into()));
    let s = Space::received(named, vec![page("Guide", "1")], vec![]).unwrap();
    let card = &s.ctx.board.columns[0].cards[0];
    assert_eq!((&card.comments[0].who, card.people.len(), &card.last_moved_who), (&None, 0, &None));
    assert_eq!((s.id(Shelved::Page, "guide"), s.shelf.page("Guide").unwrap().as_str()), (Some("1"), "text"));
}

#[test]
fn what_others_do_shows_beside_what_waits() {
    let mut r = room();
    r.make(ROBIN, write("Guide", "one\n\ntwo\n\nROBIN\n"));
    r.make(ROBIN, tags("a", &["r"]));
    r.make(SAM, write("Guide", "SAM\n\ntwo\n\nthree\n"));
    r.make(SAM, tags("a", &["s"]));
    r.send(SAM);
    let shown = &r.people[ROBIN].shown;
    assert_eq!(shown.shelf.page("Guide").unwrap(), "SAM\n\ntwo\n\nROBIN\n");
    assert_eq!(shown.ctx.board.columns[0].cards[0].tags, ["s", "r"]);
}

#[test]
fn a_missing_number_is_noticed() {
    let mut r = room();
    let mut all = Vec::new();
    for t in ["1", "2", "3"] {
        let c = r.make(SAM, title("a", t));
        let Answer::Done { numbered, .. } = r.server.take(c, "sam", now()) else { panic!() };
        all.push(numbered);
    }
    let robin = &mut r.people[ROBIN];
    robin.hear(&all[0]).unwrap();
    let before = robin.confirmed.checksum();
    assert_eq!(robin.hear(&all[2]), Err(Lost));
    assert_eq!((robin.seq, robin.confirmed.checksum()), (1, before));
    // One that comes again is nothing new.
    robin.hear(&all[0]).unwrap();
    robin.replace(r.server.space.clone(), r.server.seq);
    assert_eq!((robin.seq, robin.shown.checksum()), (3, r.server.space.checksum()));
}

fn one<'a, T>(d: &mut Dice, v: &'a [T]) -> Option<&'a T> {
    v.get(d.roll(v.len()))
}

/// A change this person could make on the board they see, or `None` to take one back.
fn any(d: &mut Dice, p: &Mirror, n: usize) -> Option<Op> {
    let s = &p.shown;
    let cols = &s.ctx.board.columns;
    let on: Vec<&Card> = cols.iter().flat_map(|c| &c.cards).collect();
    let (titles, files) = (s.shelf.titles().unwrap(), s.shelf.files());
    let new = |d: &mut Dice| format!("n{}", d.roll(6));
    let op = match d.roll(26) {
        0..=2 => one(d, cols).map(|c| add(&c.id, d.roll(c.cards.len() + 1), &format!("card{n}"))),
        3..=6 => one(d, &on).zip(one(d, cols)).map(|(k, c)| to(&k.id, &c.id, d.roll(c.cards.len() + 1))),
        7 | 8 => one(d, &on).map(|k| title(&k.id, &new(d))),
        9 | 10 => one(d, &on).map(|k| {
            let mut t = k.tags.clone();
            if d.roll(2) == 0 {
                t.pop();
            } else {
                t.insert(d.roll(t.len() + 1), format!("tag{n}"));
            }
            patch(&k.id, CardPatch { tags: Some(t.clone()), people: Some(t), description: Some(format!("{}\n\n{}", k.description, new(d))), ..Default::default() })
        }),
        11 | 12 => one(d, &on).map(|k| {
            let mut l = k.checklist.clone();
            let i = d.roll(l.len());
            match d.roll(4) {
                0 if !l.is_empty() => l[i].done ^= true,
                1 if !l.is_empty() => drop(l.remove(i)),
                2 => l.iter_mut().for_each(|i| i.id = None),
                _ => l.insert(i, ChecklistItem::new(new(d), false)),
            }
            patch(&k.id, CardPatch { checklist: Some(l), ..Default::default() })
        }),
        13 => one(d, &on).map(|k| archive(&k.id)),
        14 => one(d, &s.ctx.archive).map(|a| restore(&a.card.id)),
        15 => one(d, &on).map(|k| Op::RemoveCard { card_id: k.id.clone() }),
        16 | 17 => one(d, &titles).map(|t| {
            let mut v: Vec<String> = s.shelf.page(t).unwrap().split("\n\n").map(String::from).collect();
            let i = d.roll(v.len());
            let link = one(d, &titles).map_or(String::new(), |t| format!(" [[{t}]]"));
            match d.roll(3) {
                0 => v[i] = format!("{}{link}", new(d)),
                1 => v.insert(i, format!("{}{link}", new(d))),
                _ => drop(v.remove(i)),
            }
            write(t, &v.join("\n\n"))
        }),
        18 => Some(write(&new(d), "fresh\n")),
        19 => one(d, &titles).map(|t| rename(t, &new(d))),
        20 => one(d, &titles).map(|t| unwrite(t)),
        21 => (files.len() < 4).then(|| file(&format!("f{}.png", d.roll(3)))),
        22 => one(d, &files).map(|f| unfile(f)),
        23 => match d.roll(3) {
            0 => one(d, cols).map(|c| Op::MoveColumn { column_id: c.id.clone(), to_index: d.roll(cols.len()) }),
            1 => one(d, cols).filter(|_| cols.len() > 2).map(|c| Op::RemoveColumn { column_id: c.id.clone() }),
            _ => one(d, cols).map(|c| Op::UpdateColumn { column_id: c.id.clone(), patch: ColumnPatch { name: Some(new(d)), ..Default::default() } }),
        },
        24 => Some(Op::AddEntry { kind: EntryKind::Tag, entry: Entry { id: format!("e{n}"), name: "t".into(), color: "red".into(), icon: None }, index: 0, restore_on: vec![] }),
        _ => return None,
    };
    Some(op.unwrap_or_else(|| Op::RenameBoard { name: new(d) }))
}

/// Every page and file that is there has one id, and the other way round.
fn names_fit(s: &Space) {
    for (kind, there) in [(Shelved::Page, s.shelf.titles().unwrap()), (Shelved::File, s.shelf.files())] {
        assert_eq!(s.names(kind), there, "{s:?}");
    }
}

/// Without anyone else, the server's answers change nothing on the board.
#[test]
fn working_alone_shows_the_same_before_and_after() {
    for seed in 0..200 {
        let mut d = Dice(seed);
        let mut r = room();
        let mut made = Vec::new();
        for n in 0..60 {
            let change = match any(&mut d, &r.people[ROBIN], n) {
                Some(op) => r.people[ROBIN].make(op, Author::User, now()),
                None => one(&mut d, &made).map_or(Err(Refusal::NotShared), |c: &Change| r.people[ROBIN].undo(&c.id, Author::User, now())),
            };
            made.extend(change);
            names_fit(&r.people[ROBIN].shown);
            if d.roll(12) == 0 {
                let before = r.people[ROBIN].shown.clone();
                for a in r.send(ROBIN) {
                    assert!(matches!(&a, Answer::Done { replaced, clashes, renamed, .. } if replaced.is_empty() && clashes.is_empty() && renamed.is_empty()), "seed {seed}: {a:?}");
                }
                let after = &r.people[ROBIN].shown;
                assert_eq!(before.checksum(), after.checksum(), "seed {seed}:\n{before:?}\n{after:?}");
            }
        }
    }
}

#[test]
fn three_people_end_up_alike() {
    let t = std::time::Instant::now();
    let (mut counted, mut refusals) = (0, 0);
    // More rounds by hand: TOGETHER=3000 cargo test --release.
    let rounds = std::env::var("TOGETHER").ok().and_then(|n| n.parse().ok()).unwrap_or(100);
    for seed in 0..rounds {
        let mut d = Dice(seed);
        let mut r = room();
        // What the server has sent to each person and they haven't got yet.
        let mut post: Vec<Vec<(String, Answer)>> = vec![Vec::new(); 3];
        let mut news: Vec<Vec<Numbered>> = vec![Vec::new(); 3];
        let mut made: Vec<Vec<Change>> = vec![Vec::new(); 3];
        let mut settled = std::collections::HashMap::new();
        let mut told: Vec<String> = Vec::new();
        // What each person's screen shows, which can lag behind.
        let mut screens: Vec<_> = r.people.iter().map(|p| p.shown.ctx.clone()).collect();
        for n in 0..20_000 {
            let w = d.roll(3);
            let over = n >= 200;
            if over && r.people.iter().all(|p| p.pending.is_empty()) && news.iter().all(Vec::is_empty) && post.iter().all(Vec::is_empty) {
                break;
            }
            match d.roll(10) {
                0..=3 if !over => {
                    let op = any(&mut d, &r.people[w], n);
                    let by = if d.roll(4) == 0 { Author::Claude } else { Author::User };
                    let whose = d.roll(3);
                    let change = match op {
                        Some(op) => {
                            if d.roll(2) == 0 {
                                screens[w] = r.people[w].shown.ctx.clone();
                            }
                            r.people[w].make_seen(op, seen(&screens[w], None), by, now()).map(|m| m.change)
                        }
                        None => one(&mut d, &made[whose]).map_or(Err(Refusal::NotShared), |c| r.people[w].undo(&c.id, by, now())),
                    };
                    if let Ok(c) = change {
                        made[w].push(c);
                    }
                }
                0..=5 if post[w].is_empty() => {
                    let Some(c) = r.people[w].pending.iter().find(|c| !matches!(c.stage, Stage::Answered(_))).cloned() else { continue };
                    // It may never arrive, or its answer may be lost: either way it's sent again later.
                    if d.roll(5) == 0 {
                        continue;
                    }
                    let (id, before) = (c.id.clone(), r.server.seq);
                    let answer = r.server.take(c, WHO[w], now());
                    if let Answer::Done { numbered, .. } = &answer
                        && r.server.seq > before
                    {
                        news.iter_mut().for_each(|v| v.push(*numbered.clone()));
                    }
                    settled.insert(id.clone(), matches!(answer, Answer::Done { .. }));
                    if d.roll(5) > 0 {
                        post[w].push((id, answer));
                    }
                }
                6 | 7 if !news[w].is_empty() => {
                    let item = news[w].remove(0);
                    r.people[w].hear(&item).unwrap_or_else(|_| panic!("seed {seed}: {item:?}"));
                }
                8 if !post[w].is_empty() => {
                    let (id, answer) = post[w].remove(0);
                    told.extend(r.people[w].answered(&id, &answer).map(|c| c.id));
                }
                9 if d.roll(8) == 0 => {
                    // Restarted from what was saved, or everything fetched again.
                    let p = &r.people[w];
                    let text = serde_json::to_string(&(&p.confirmed, p.seq, &p.pending)).unwrap();
                    let (confirmed, seq, pending) = serde_json::from_str(&text).unwrap();
                    let mut again = Mirror::open(WHO[w], confirmed, seq, pending);
                    again.log = p.log.clone();
                    assert_eq!(again.confirmed.checksum(), p.confirmed.checksum(), "seed {seed}");
                    r.people[w] = again;
                    if d.roll(2) == 0 {
                        news[w].clear();
                        r.people[w].replace(r.server.space.clone(), r.server.seq);
                    }
                }
                _ => {}
            }
        }
        for (w, p) in r.people.iter().enumerate() {
            assert!(p.pending.is_empty(), "seed {seed}: {w} still waits");
            assert_eq!(p.confirmed.checksum(), r.server.space.checksum(), "seed {seed}: {w} has\n{:?}\nnot\n{:?}", p.confirmed, r.server.space);
            assert_eq!(p.shown.checksum(), p.confirmed.checksum(), "seed {seed}");
        }
        names_fit(&r.server.space);
        // Everyone was told once how each of their changes fared.
        let mut all: Vec<String> = made.iter().flatten().map(|c| c.id.clone()).collect();
        told.sort();
        all.sort();
        assert_eq!(told, all, "seed {seed}");
        for c in made.iter().flatten() {
            let ok = *settled.get(&c.id).unwrap_or_else(|| panic!("seed {seed}: nobody answered {c:?}"));
            *(if ok { &mut counted } else { &mut refusals }) += 1;
        }
    }
    assert!(counted > 5_000 && refusals > 100, "{counted} counted, {refusals} refused");
    assert!(rounds > 100 || t.elapsed().as_secs() < 30, "{:?}", t.elapsed());
}

fn seen<'a>(r: &'a crate::ops::BoardCtx, page: Option<&'a str>) -> Seen<'a> {
    Seen { ctx: r, page }
}

#[test]
fn a_drop_goes_after_the_card_it_was_dropped_after() {
    let mut r = room();
    let todo = r.col(0);
    r.make(ROBIN, add(&todo, 2, "c"));
    r.send(ROBIN);
    let screen = r.people[ROBIN].shown.ctx.clone();
    r.make(SAM, add(&todo, 0, "new"));
    r.send(SAM);
    r.people[ROBIN].make_seen(to("c", &todo, 1), seen(&screen, None), Author::User, now()).unwrap();
    r.send(ROBIN).into_iter().for_each(smooth);
    assert_eq!(r.column(0), ["new", "a", "c", "b"]);
    r.alike();
}

#[test]
fn tags_added_since_stay() {
    let mut r = room();
    r.make(ROBIN, tags("a", &["x"]));
    r.send(ROBIN);
    let screen = r.people[ROBIN].shown.ctx.clone();
    r.make(SAM, tags("a", &["x", "y"]));
    r.send(SAM);
    r.people[ROBIN].make_seen(tags("a", &["x", "z"]), seen(&screen, None), Author::User, now()).unwrap();
    r.send(ROBIN);
    assert_eq!(r.card("a").tags, ["x", "y", "z"]);
    r.alike();
}

#[test]
fn a_save_merges_with_what_came_since() {
    let mut r = room();
    let before = "one\n\ntwo\n\nthree\n";
    r.make(SAM, write("Guide", "ONE\n\ntwo\n\nthree\n"));
    r.send(SAM);
    let screen = r.people[ROBIN].shown.ctx.clone();
    let made = r.people[ROBIN].make_seen(write("Guide", "one\n\nTWO\n\nthree\n"), seen(&screen, Some(before)), Author::User, now()).unwrap();
    assert!(made.clashes.is_empty());
    assert_eq!(r.people[ROBIN].shown.shelf.page("Guide").unwrap(), "ONE\n\nTWO\n\nthree\n");
    let made = r.people[ROBIN].make_seen(write("Guide", "mine\n\nTWO\n\nthree\n"), seen(&screen, Some(before)), Author::User, now()).unwrap();
    assert_eq!(made.clashes.iter().map(|c| c.1.mine.trim()).collect::<Vec<_>>(), ["mine"]);
    assert_eq!(r.people[ROBIN].shown.shelf.page("Guide").unwrap(), "ONE\n\nTWO\n\nthree\n");
}

#[test]
fn saves_that_wait_are_joined() {
    let mut r = room();
    let texts = |p: &[Change]| p.iter().map(|c| if let Op::WriteDoc { text: Some(t), .. } = &c.op { t.clone() } else { "-".into() }).collect::<Vec<_>>();
    for t in ["1\n", "2\n", "3\n"] {
        r.make(ROBIN, write("Guide", t));
    }
    let last = r.people[ROBIN].pending[2].id.clone();
    let sent = r.people[ROBIN].to_send(false);
    assert_eq!((texts(&sent), &sent[0].id), (vec!["3\n".into()], &last));
    assert!(matches!(&sent[0].was, Some(Op::WriteDoc { text: Some(t), .. }) if t.starts_with("one")));
    assert_eq!(r.people[ROBIN].pending.len(), 1);
    // It's on its way, so the next one stands by itself.
    r.make(ROBIN, write("Guide", "4\n"));
    assert_eq!(texts(&r.people[ROBIN].to_send(false)), ["4\n"]);
    // Something in between, another page, and an undo keep them apart.
    let a = r.make(ROBIN, write("Guide", "5\n"));
    r.undo(ROBIN, &a);
    r.make(ROBIN, write("Guide", "6\n"));
    r.make(ROBIN, title("a", "x"));
    r.make(ROBIN, write("Guide", "7\n"));
    r.make(ROBIN, write("Plan", "8\n"));
    assert_eq!(texts(&r.people[ROBIN].to_send(false)), ["5\n", "4\n", "6\n", "-", "7\n", "8\n"]);
    r.send(ROBIN).into_iter().for_each(smooth);
    assert_eq!((r.page("Guide"), r.page("Plan")), ("7\n".into(), "8\n".into()));
    r.alike();
}

#[test]
fn a_new_page_saved_twice_is_one_new_page() {
    let mut r = room();
    r.make(ROBIN, write("Notes", "a\n"));
    r.make(ROBIN, write("Notes", "a\n\nb [[Guide]]\n"));
    assert_eq!(r.people[ROBIN].to_send(false).len(), 1);
    r.send(ROBIN).into_iter().for_each(smooth);
    assert_eq!(r.page("Notes"), "a\n\nb [[Guide]]\n");
    r.alike();
}

#[test]
fn sent_again_after_a_cut() {
    let mut r = room();
    let c = r.make(ROBIN, title("a", "x"));
    let robin = &mut r.people[ROBIN];
    assert_eq!(robin.to_send(false).len(), 1);
    assert_eq!(robin.to_send(false).len(), 0);
    assert_eq!(robin.to_send(true).iter().map(|c| &c.id).collect::<Vec<_>>(), [&c.id]);
    // It came back, but not its answer.
    let Answer::Done { numbered, .. } = r.server.take(c.clone(), WHO[ROBIN], now()) else { panic!() };
    let robin = &mut r.people[ROBIN];
    robin.hear(&numbered).unwrap();
    assert_eq!((robin.to_send(false).len(), robin.to_send(true).len()), (0, 1));
}

#[test]
fn heard_together_is_heard_one_by_one() {
    let mut r = room();
    r.make(ROBIN, tags("a", &["r"]));
    let news: Vec<Numbered> = ["1", "2", "3", "4"].iter().map(|t| {
        let c = r.make(SAM, title("a", t));
        let Answer::Done { numbered, .. } = r.server.take(c, WHO[SAM], now()) else { panic!() };
        *numbered
    }).collect();
    let robin = &r.people[ROBIN];
    let again = || Mirror::open("robin", robin.confirmed.clone(), 0, robin.pending.clone());
    let (mut one, mut all) = (again(), again());
    news.iter().for_each(|n| one.hear(n).unwrap());
    all.hear_all(&news).unwrap();
    assert_eq!((one.shown.checksum(), one.seq, one.pending.len()), (all.shown.checksum(), all.seq, all.pending.len()));
    let mut gap = again();
    assert_eq!(gap.hear_all(&[news[0].clone(), news[2].clone()]), Err(Lost));
    assert_eq!((gap.seq, gap.shown.ctx.board.find_card("a").map(|(c, k)| gap.shown.ctx.board.columns[c].cards[k].title.clone())), (1, Some("1".into())));
}
