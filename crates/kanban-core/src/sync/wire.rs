//! What the app and the server say to each other, one JSON text for each message.
use super::change::{Change, Named};
use super::referee::{Answer, Numbered};
use super::space::Space;
use crate::ops::BoardCtx;
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

/// Goes up whenever an older program could misread or drop something in a message or in stored data.
pub const FORMAT: u32 = 1;
/// In bytes, as JSON.
pub const MAX_CHANGE: usize = 20 << 20;
pub const MAX_PAGE: usize = 5 << 20;
/// Counting those in batches within a batch.
pub const MAX_PARTS: usize = 1000;
/// Batches within batches. What's stored couldn't be read back if it went much deeper.
pub const MAX_DEPTH: usize = 8;

/// How far a computer is with a board.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Have {
    pub board: String,
    pub seq: u64,
    /// The id of change `seq`. After a server was restored, the same number can be another change.
    pub last: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Person {
    pub id: String,
    pub name: String,
    /// One of `model::PALETTE`.
    pub color: String,
    pub owner: bool,
    /// Removed or left; kept for their name in the history.
    pub gone: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Computer {
    pub id: String,
    pub person: String,
    pub name: String,
    pub seen: Option<Timestamp>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Invite {
    pub id: String,
    pub by: Option<String>,
    pub until: Timestamp,
    /// Whose other computer it's for; `None` for a new member.
    pub person: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DeletedBoard {
    pub id: String,
    pub name: String,
    pub at: Timestamp,
}

/// A member sees their own computers and invites, the owner all of them.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Team {
    pub people: Vec<Person>,
    pub computers: Vec<Computer>,
    pub invites: Vec<Invite>,
    pub deleted: Vec<DeletedBoard>,
}

/// Where someone is right now. It's passed on and never stored.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Spot {
    pub board: String,
    pub on: On,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "is", rename_all = "snake_case")]
pub enum On {
    Board,
    Card { id: String },
    Page { id: String, caret: Option<Caret> },
}

/// A cursor in a page. The other side's text may be a little different, so it also says what's in front of it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Caret {
    pub block: usize,
    /// In characters.
    pub at: usize,
    /// Up to `NEAR` characters before it.
    pub near: String,
    pub typing: bool,
}

pub const NEAR: usize = 24;
/// In bytes, as JSON.
pub const MAX_SPOT: usize = 4 << 10;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "is", rename_all = "snake_case")]
pub enum ToServer {
    /// The first message is this or `Join`. Their shape never changes, so that any two versions can say hello.
    Hello { format: u32, key: String, boards: Vec<Have> },
    Join { format: u32, code: String, name: String, computer: String },
    Change { board: String, change: Box<Change> },
    /// Send the whole board again.
    Fetch { board: String },
    Ask { number: u64, what: Ask },
    /// Where one is, or that one isn't at a shared board.
    Here { spot: Option<Spot> },
}

/// Requests that need a connection, each answered by a `Reply`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "ask", rename_all = "snake_case")]
pub enum Ask {
    /// A new board, or a copy of one's own. The reply lists the ids of pages it already has from an earlier try.
    StartBoard { board: Box<BoardCtx>, pages: Vec<Named>, files: Vec<Named> },
    Page { board: String, id: String, text: String },
    /// Now everyone gets it.
    FinishBoard { id: String },
    DeleteBoard { id: String },
    RestoreBoard { id: String },
    /// The reply is the code.
    Invite,
    InviteFor { person: String },
    DropInvite { id: String },
    RemovePerson { id: String },
    RemoveComputer { id: String },
    HandOver { to: String },
    /// One's own name and color.
    Look { name: String, color: String },
    Leave,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "is", rename_all = "snake_case")]
pub enum FromServer {
    /// The first five end the connection.
    WrongFormat { format: u32 },
    UnknownKey,
    /// Only this says that someone was removed: the app then takes its cloud boards away.
    Removed,
    Moved { address: String },
    CantJoin { why: String },
    /// `key` only after `Join`: the app keeps it and the server forgets it.
    Welcome { me: String, key: Option<String>, team: Team },
    Team { team: Team },
    /// The whole board, without its pages' texts; that many `Page`s follow. `parted`: the server has forgotten changes
    /// this computer has (it was restored), so one's own of the last 30 days are sent again, with `seen: 0`.
    Board { seq: u64, last: Option<String>, space: Box<Space>, pages: usize, parted: bool },
    Page { board: String, id: String, text: String },
    News { board: String, numbered: Box<Numbered> },
    Answer { board: String, id: String, answer: Answer },
    Checksum { board: String, seq: u64, sum: String },
    /// Someone deleted it.
    BoardGone { board: String, by: Option<String> },
    /// The server never heard of it, as after going back to a backup from before it was made. One's own copy stays.
    UnknownBoard { board: String },
    Reply { number: u64, said: Result<serde_json::Value, String> },
    /// Where someone is at one of their computers.
    Here { computer: String, person: String, spot: Option<Spot> },
    /// All that was missed has been sent.
    Ready,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Author;
    use crate::ops::test_util::{ctx, now};
    use crate::ops::{CardPatch, Op};
    use crate::shelf::Memory;
    use crate::sync::change::{Shelved, Stage};
    use crate::sync::fit::Refusal;

    /// Old and new programs must understand these two, whatever else changes.
    #[test]
    fn the_first_message_keeps_its_shape() {
        let have = Have { board: "b".into(), seq: 3, last: Some("x".into()) };
        let hello = ToServer::Hello { format: 1, key: "k".into(), boards: vec![have] };
        assert_eq!(serde_json::to_string(&hello).unwrap(), r#"{"is":"hello","format":1,"key":"k","boards":[{"board":"b","seq":3,"last":"x"}]}"#);
        let join = ToServer::Join { format: 1, code: "c".into(), name: "Sam".into(), computer: "PC".into() };
        assert_eq!(serde_json::to_string(&join).unwrap(), r#"{"is":"join","format":1,"code":"c","name":"Sam","computer":"PC"}"#);
        assert_eq!(serde_json::to_string(&FromServer::WrongFormat { format: 2 }).unwrap(), r#"{"is":"wrong_format","format":2}"#);
    }

    #[test]
    fn messages_read_back_as_written() {
        let page = Named { kind: Shelved::Page, name: "Guide".into(), id: "g".into() };
        // `Some(None)` clears a field, which plain JSON reading would lose.
        let patch = CardPatch { due: Some(None), title: Some("t".into()), ..Default::default() };
        let change = Change {
            id: "c".into(), op: Op::Batch { ops: vec![Op::UpdateCard { card_id: "a".into(), patch }] }, was: None, seen: 2,
            after: vec![None, Some("b".into())], names: vec![page.clone()], at: now(), by: Author::Claude, undoes: None, stage: Stage::Waiting,
        };
        let caret = Caret { block: 1, at: 2, near: "añ".into(), typing: true };
        let spot = Spot { board: "b1".into(), on: On::Page { id: "g".into(), caret: Some(caret) } };
        let there = [
            ToServer::Change { board: "b1".into(), change: Box::new(change) },
            ToServer::Fetch { board: "b1".into() },
            ToServer::Ask { number: 1, what: Ask::StartBoard { board: Box::new(BoardCtx { docs_dir: Default::default(), ..ctx() }), pages: vec![page], files: vec![] } },
            ToServer::Ask { number: 2, what: Ask::Invite },
            ToServer::Here { spot: Some(spot.clone()) },
            ToServer::Here { spot: None },
        ];
        for m in there {
            assert_eq!(serde_json::from_str::<ToServer>(&serde_json::to_string(&m).unwrap()).unwrap(), m);
        }
        let space = Space::new(BoardCtx { docs_dir: Default::default(), ..ctx() }, Memory::default());
        let back = [
            FromServer::UnknownKey,
            FromServer::Board { seq: 4, last: None, space: Box::new(space), pages: 0, parted: true },
            FromServer::Answer { board: "b1".into(), id: "c".into(), answer: Answer::Refused(Refusal::NotShared) },
            FromServer::Answer { board: "b1".into(), id: "c".into(), answer: Answer::Old },
            FromServer::Reply { number: 2, said: Err("no".into()) },
            FromServer::Reply { number: 2, said: Ok(serde_json::json!({"code": "x"})) },
            FromServer::Welcome { me: "p".into(), key: None, team: Team::default() },
            FromServer::Here { computer: "c".into(), person: "p".into(), spot: Some(spot) },
            FromServer::Ready,
        ];
        for m in back {
            assert_eq!(serde_json::from_str::<FromServer>(&serde_json::to_string(&m).unwrap()).unwrap(), m);
        }
    }
}
