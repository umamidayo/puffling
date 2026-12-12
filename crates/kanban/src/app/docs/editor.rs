//! The page editor.
use crate::app::Message;
use crate::theme::{tok, ts};
use iced::Element;
use iced::widget::{column, text};
use kanban_core::markdown::{self, Page};

pub struct Editor {
    pub title: String,
    pub page: Page,
}

impl Editor {
    pub fn load(title: &str, text: &str) -> Editor {
        Editor { title: title.into(), page: markdown::parse(text) }
    }
}

pub fn view(e: &Editor) -> Element<'_, Message> {
    let mut col = column![text(&e.title).size(ts(24.0))].spacing(8);
    for b in &e.page.blocks {
        col = col.push(text(&b.text).size(ts(14.0)).color(tok().text));
    }
    col.into()
}
