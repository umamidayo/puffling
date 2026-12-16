use super::*;
use crate::db::open;
use std::path::Path;

fn now() -> Timestamp {
    Timestamp::now()
}

fn later(hours: i64) -> Timestamp {
    now() + SignedDuration::from_hours(hours)
}

/// A server with an owner and a member, and both their keys.
fn two(folder: &Path) -> (Connection, (Me, String), (Me, String)) {
    let mut db = open(folder).unwrap();
    let code = owner_link(&mut db, now()).unwrap();
    let robin = join(&mut db, &code, "Robin", "PC", now()).unwrap();
    let (_, code) = invite(&db, &robin.0, None, now()).unwrap();
    let sam = join(&mut db, &code, "Sam", "Laptop", now()).unwrap();
    (db, robin, sam)
}

fn refused<T>(r: Result<T, Error>) -> bool {
    matches!(r, Err(Error::No(_)))
}

#[test]
fn a_link_works_once_and_for_seven_days() {
    let d = tempfile::tempdir().unwrap();
    let (mut db, robin, sam) = two(d.path());
    assert!(robin.0.owner && !sam.0.owner);
    let (_, code) = invite(&db, &robin.0, None, now()).unwrap();
    assert!(refused(join(&mut db, &code, "Kim", "PC", later(24 * 7 + 1))));
    // A name that can't be doesn't use it up.
    assert!(refused(join(&mut db, &code, " ", "PC", now())));
    let kim = join(&mut db, &code, " Kim ", "", later(24 * 7 - 1)).unwrap();
    assert!(refused(join(&mut db, &code, "Kim", "PC", now())));
    let team = team(&db, &robin.0, now()).unwrap();
    assert_eq!((team.people[2].name.as_str(), team.computers[2].name.as_str()), ("Kim", "Computer"));
    assert_eq!(key(&db, &kim.1).unwrap(), Key::Of(kim.0));
    assert!(refused(join(&mut db, "made up", "Kim", "PC", now())));
}

#[test]
fn my_other_computer_is_still_me() {
    let d = tempfile::tempdir().unwrap();
    let (mut db, robin, sam) = two(d.path());
    let (_, code) = invite(&db, &sam.0, Some(&sam.0.person), now()).unwrap();
    assert!(refused(join(&mut db, &code, "", "Tablet", later(25))));
    let other = join(&mut db, &code, "ignored", "Tablet", now()).unwrap();
    assert_eq!(other.0.person, sam.0.person);
    assert_ne!(other.0.computer, sam.0.computer);
    // Without the old computer it goes on, also after a restart.
    remove_computer(&db, &other.0, &sam.0.computer, now()).unwrap();
    let mut db = open(d.path()).unwrap();
    assert_eq!((key(&db, &sam.1).unwrap(), key(&db, &other.1).unwrap()), (Key::Removed, Key::Of(other.0.clone())));
    assert_eq!(team(&db, &other.0, now()).unwrap().people[1].name, "Sam");
    // Whoever runs the server can get the owner back in.
    let code = owner_link(&mut db, now()).unwrap();
    assert_eq!(join(&mut db, &code, "", "New PC", now()).unwrap().0.person, robin.0.person);
}

#[test]
fn a_member_decides_only_about_themself() {
    let d = tempfile::tempdir().unwrap();
    let (mut db, robin, sam) = two(d.path());
    let (me, boss) = (sam.0, robin.0);
    let (theirs, _) = invite(&db, &boss, None, now()).unwrap();
    assert!(refused(invite(&db, &me, None, now())));
    assert!(refused(invite(&db, &me, Some(&boss.person), now())));
    assert!(refused(drop_invite(&db, &me, &theirs)));
    assert!(refused(remove_person(&mut db, &me, &boss.person, now())));
    assert!(refused(remove_computer(&db, &me, &boss.computer, now())));
    assert!(refused(hand_over(&mut db, &me, &me.person)));
    let seen = team(&db, &me, now()).unwrap();
    assert_eq!((seen.people.len(), seen.computers.len(), seen.invites.len()), (2, 1, 0));
    let seen = team(&db, &boss, now()).unwrap();
    assert_eq!((seen.people.len(), seen.computers.len(), seen.invites.len()), (2, 2, 1));
}

#[test]
fn everyone_gets_a_color_of_their_own() {
    let d = tempfile::tempdir().unwrap();
    let (mut db, robin, sam) = two(d.path());
    let colors = |db: &Connection| team(db, &robin.0, now()).unwrap().people.into_iter().map(|p| p.color).collect::<Vec<_>>();
    let more = |db: &mut Connection| {
        let (_, code) = invite(db, &robin.0, None, now()).unwrap();
        join(db, &code, "Kim", "PC", now()).unwrap();
    };
    (0..7).for_each(|_| more(&mut db));
    let mut all = colors(&db);
    all.sort();
    all.dedup();
    assert_eq!(all.len(), 9);
    more(&mut db);
    assert_eq!(colors(&db)[9], PALETTE[0], "there are no more");
    // Someone who's gone needs none.
    remove_person(&mut db, &robin.0, &sam.0.person, now()).unwrap();
    more(&mut db);
    assert_eq!(colors(&db)[10], colors(&db)[1]);
}

#[test]
fn removing_someone_is_for_good() {
    let d = tempfile::tempdir().unwrap();
    let (mut db, robin, sam) = two(d.path());
    let (_, code) = invite(&db, &sam.0, Some(&sam.0.person), now()).unwrap();
    remove_person(&mut db, &robin.0, &sam.0.person, now()).unwrap();
    let mut db = open(d.path()).unwrap();
    assert_eq!(key(&db, &sam.1).unwrap(), Key::Removed);
    assert!(refused(join(&mut db, &code, "Sam", "PC", now())));
    assert!(refused(invite(&db, &robin.0, Some(&sam.0.person), now())));
    let t = team(&db, &robin.0, now()).unwrap();
    assert!(t.people[1].gone && t.people[1].name == "Sam" && t.computers.len() == 1);
    // A key nobody knows isn't a removed one: nothing may be thrown away because of it.
    assert_eq!(key(&db, "never given").unwrap(), Key::Unknown);
}

#[test]
fn the_owner_hands_over_and_leaves() {
    let d = tempfile::tempdir().unwrap();
    let (mut db, robin, sam) = two(d.path());
    assert!(refused(remove_person(&mut db, &robin.0, &robin.0.person, now())));
    hand_over(&mut db, &robin.0, &sam.0.person).unwrap();
    let Key::Of(robin) = key(&db, &robin.1).unwrap() else { panic!() };
    let Key::Of(sam) = key(&db, &sam.1).unwrap() else { panic!() };
    assert!(!robin.owner && sam.owner);
    assert_eq!(owner(&db).unwrap(), Some(sam.person));
    remove_person(&mut db, &robin, &robin.person, now()).unwrap();
}

#[test]
fn only_one_first_link_makes_an_owner() {
    let d = tempfile::tempdir().unwrap();
    let mut db = open(d.path()).unwrap();
    let old = owner_link(&mut db, now()).unwrap();
    let new = owner_link(&mut db, now()).unwrap();
    assert!(refused(join(&mut db, &old, "Robin", "PC", now())));
    assert!(join(&mut db, &new, "Robin", "PC", now()).unwrap().0.owner);
}

#[test]
fn nothing_secret_is_stored() {
    let d = tempfile::tempdir().unwrap();
    let (mut db, robin, sam) = two(d.path());
    let code = owner_link(&mut db, now()).unwrap();
    assert!(code.len() == 64 && code != robin.1 && robin.1 != sam.1);
    for file in std::fs::read_dir(d.path()).unwrap() {
        let bytes = std::fs::read(file.unwrap().path()).unwrap();
        for secret in [&code, &robin.1, &sam.1] {
            assert!(!bytes.windows(64).any(|w| w == secret.as_bytes()));
        }
    }
}
