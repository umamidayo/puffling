//! What has to be said to the person, kept until it's dealt with.
use super::files::{lines, to_lines};
use super::{Account, Cloud, NOTICES, io};
use crate::ids::new_id;
use crate::storage::Lock;
use crate::store::StoreError;
use crate::sync::change::Change;
use crate::sync::fit::{Refusal, Replaced, Thing};
use crate::sync::text::Clash;
use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Notice {
    pub id: String,
    pub at: Timestamp,
    pub board: Option<String>,
    pub what: What,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "what", rename_all = "snake_case")]
pub enum What {
    /// `text`: its line in Activity.
    Refused { change: Box<Change>, why: Refusal, text: String },
    /// One's own value took the place of one that someone else had set meanwhile.
    Replaced { replaced: Box<Replaced>, title: String },
    /// Theirs is on the board; one's own version is in here.
    Clash { change: Box<Change>, parts: Vec<(Thing, Clash)> },
    Renamed { from: String, to: String },
    MovedAside { name: String, to: PathBuf },
    /// `unsent`: what still waited was written to this file.
    Removed { unsent: Option<PathBuf> },
    /// What waited for a deleted board is in this file now.
    Unsent { name: String, to: PathBuf },
    /// Someone else put this person on a card. `ai`: their AI did.
    Given { card: String, title: String, by: Option<String>, ai: bool },
    /// The server doesn't have this board any more.
    NotShared { name: String },
}

impl Account {
    pub fn name(&self, who: Option<&str>) -> String {
        who.and_then(|w| self.team.people.iter().find(|p| p.id == w)).map_or_else(|| "Someone".into(), |p| p.name.clone())
    }

    /// Why a change doesn't count.
    pub fn reason(&self, r: &Refusal) -> String {
        match r {
            Refusal::Gone { what, who } => format!("{} deleted “{what}”", self.name(who.as_deref())),
            Refusal::ChangedSince { what, who } => format!("{} changed “{what}” since", self.name(who.as_deref())),
            Refusal::Invalid(why) => why.clone(),
            Refusal::NotShared => "that's only for this computer".into(),
        }
    }
}

impl Cloud {
    pub fn tell(&self, board: Option<&str>, what: What) -> Result<(), StoreError> {
        self.note(&Notice { id: new_id(), at: Timestamp::now(), board: board.map(String::from), what })
    }

    /// Also puts one back that was dealt with.
    pub fn note(&self, notice: &Notice) -> Result<(), StoreError> {
        let _lock = Lock::acquire(&self.dir.join("notices.lock"))?;
        // Mends a line that was cut off, which would spoil this one.
        lines::<serde::de::IgnoredAny>(&self.dir.join(NOTICES))?;
        let mut file = std::fs::OpenOptions::new().create(true).append(true).open(self.dir.join(NOTICES)).map_err(io)?;
        file.write_all(&to_lines([notice])?).map_err(io)
    }

    pub fn notices(&self) -> Result<Vec<Notice>, StoreError> {
        let _lock = Lock::acquire(&self.dir.join("notices.lock"))?;
        lines(&self.dir.join(NOTICES))
    }
}
