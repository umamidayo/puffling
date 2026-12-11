//! The application: state, messages, update and view.
use crate::paths::data_dir;
use crate::theme;
use iced::widget::{container, text};
use iced::{Element, Fill, Task};
use kanban_core::model::Author;
use kanban_core::ops::BoardCtx;
use kanban_core::presets::Preset;
use kanban_core::store::Store;

pub struct App {
    pub store: Store,
    pub ctx: Option<BoardCtx>,
}

#[derive(Debug, Clone)]
pub enum Message {}

impl App {
    pub fn boot() -> (App, Task<Message>) {
        let store = Store::open(data_dir(), Author::User).expect("open data folder");
        if store.list_boards().map(|b| b.is_empty()).unwrap_or(true) {
            store.create_board("My board", Preset::Software).expect("create first board");
        }
        let first = store.list_boards().ok().and_then(|b| b.into_iter().next()).map(|b| b.0);
        let ctx = first.and_then(|id| store.load_board(&id).ok());
        (App { store, ctx }, Task::none())
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {}
    }

    pub fn view(&self) -> Element<'_, Message> {
        let name = self.ctx.as_ref().map_or("", |c| c.board.name.as_str());
        container(text(name).size(20)).padding(24).width(Fill).height(Fill).style(theme::main_area).into()
    }
}
