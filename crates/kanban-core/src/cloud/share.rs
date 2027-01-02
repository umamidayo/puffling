//! Copies of boards: for the team's server, and back onto this computer.
use crate::ids::new_id;
use crate::ops::docs::{doc_path, list_docs};
use crate::ops::BoardCtx;
use crate::presets::{Template, columns};
use crate::model::{Board, Card};
use crate::storage::{StorageError, save_json};
use crate::store::{Store, StoreError};
use crate::sync::change::{Named, Shelved};
use crate::sync::wire::{Ask, MAX_CHANGE, MAX_PAGE};

/// The requests that make the copy, in this order. The board and its pages get new ids, as the local ones stay. Cards
/// keep theirs, so links to them go on working. People and history stay behind; files come with a later part.
pub fn share(from: &Store, board: &str) -> Result<Vec<Ask>, String> {
    let mut ctx = from.load_board(board).map_err(|e| e.to_string())?;
    let docs = std::mem::take(&mut ctx.docs_dir);
    let id = new_id();
    ctx.board.id = id.clone();
    let mut pages = Vec::new();
    let mut texts = Vec::new();
    for name in list_docs(&docs).map_err(|e| e.to_string())? {
        let text = std::fs::read_to_string(doc_path(&docs, &name)).map_err(|e| format!("The page “{name}” can't be read: {e}"))?;
        if text.len() > MAX_PAGE {
            return Err(format!("The page “{name}” is over 5 MB. Split it in two, then try again"));
        }
        let page = Named { kind: Shelved::Page, name, id: new_id() };
        texts.push(Ask::Page { board: id.clone(), id: page.id.clone(), text });
        pages.push(page);
    }
    let start = Ask::StartBoard { board: Box::new(ctx), pages, files: Vec::new() };
    if serde_json::to_vec(&start).map_or(0, |v| v.len()) > MAX_CHANGE {
        return Err("This board's cards are over 20 MB, which is too much".into());
    }
    Ok(std::iter::once(start).chain(texts).chain([Ask::FinishBoard { id }]).collect())
}

/// The requests that make a new board.
pub fn blank(name: &str, t: Template) -> Vec<Ask> {
    let id = new_id();
    let board = Board { id: id.clone(), name: name.into(), icon: None, color: None, settings: t.preset().settings(), layout: Default::default(), looks: Default::default(), columns: columns(t) };
    let ctx = BoardCtx { board, archive: Vec::new(), docs_dir: Default::default() };
    vec![Ask::StartBoard { board: Box::new(ctx), pages: Vec::new(), files: Vec::new() }, Ask::FinishBoard { id }]
}

/// Copies a shared board into the local folder `to`, where it's only one's own: nobody is on its cards, and others'
/// comments begin with their names. Gives its new id.
pub fn keep(cloud: &Store, board: &str, to: &Store) -> Result<String, StoreError> {
    let mut ctx = cloud.load_board(board)?;
    let account = cloud.account()?;
    let mine = |card: &mut Card| {
        card.people.clear();
        card.last_moved_who = None;
        for c in &mut card.comments {
            if let (Some(who), Some(a)) = (c.who.take(), &account)
                && who != a.me
            {
                c.text = format!("{}: {}", a.name(Some(&who)), c.text);
            }
        }
    };
    ctx.board.columns.iter_mut().flat_map(|c| &mut c.cards).chain(ctx.archive.iter_mut().map(|a| &mut a.card)).for_each(mine);
    ctx.board.id = new_id();
    let dir = to.board_dir(&ctx.board.id);
    // The board is in the list last, so a copy that was cut off never shows.
    let write = || -> Result<(), StoreError> {
        let docs = dir.join("docs");
        std::fs::create_dir_all(&docs).map_err(StorageError::from)?;
        for name in list_docs(&ctx.docs_dir)? {
            std::fs::copy(doc_path(&ctx.docs_dir, &name), doc_path(&docs, &name)).map_err(StorageError::from)?;
        }
        save_json(&dir.join("archive.json"), &ctx.archive)?;
        to.add(&ctx.board)
    };
    if let Err(e) = write() {
        let _ = std::fs::remove_dir_all(&dir);
        return Err(e);
    }
    Ok(ctx.board.id)
}
