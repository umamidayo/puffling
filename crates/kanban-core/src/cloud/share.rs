//! A copy of a board for the team's server.
use crate::ids::new_id;
use crate::ops::docs::{doc_path, list_docs};
use crate::store::Store;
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
