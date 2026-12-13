//! [`App`](crate::test_app::App) on a real connection, for tests.
#![allow(dead_code, clippy::result_large_err)]
use crate::test_app::App;
use futures_util::{FutureExt, SinkExt, StreamExt};
use kanban_core::sync::wire::{Ask, FORMAT, FromServer, ToServer};
use serde_json::Value;
use std::time::Duration;
use tokio::net::TcpStream;
use tokio::time::timeout;
use tokio_tungstenite::tungstenite::{Error, Message};
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, connect_async};

pub type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;

pub struct Pal {
    pub app: App,
    pub ws: Socket,
    asked: u64,
}

pub async fn socket(port: u16) -> Option<Socket> {
    Some(connect_async(format!("ws://127.0.0.1:{port}/live")).await.ok()?.0)
}

pub fn text(m: &ToServer) -> Message {
    Message::text(serde_json::to_string(m).unwrap())
}

impl Pal {
    pub async fn join(port: u16, code: &str, name: &str) -> Pal {
        Pal::join_as(port, code, name, App::default()).await
    }

    /// With a computer that may have been in a team before.
    pub async fn join_as(port: u16, code: &str, name: &str, mut app: App) -> Pal {
        (app.joining, app.ready) = (true, false);
        let mut pal = Pal { app, ws: socket(port).await.unwrap(), asked: 0 };
        let first = ToServer::Join { format: FORMAT, code: code.into(), name: name.into(), computer: "PC".into() };
        pal.send(&first).await;
        pal.until(|a| a.ready || a.ended.is_some()).await;
        pal
    }

    /// Connects again. `None`: nobody is there, or the line broke on the way.
    pub async fn again(port: u16, mut app: App) -> Result<Pal, App> {
        let Some(ws) = socket(port).await else { return Err(app) };
        app.ready = false;
        let mut pal = Pal { app, ws, asked: 0 };
        let hello = pal.app.hello();
        if pal.send(&hello).await && pal.until(|a| a.ready || a.ended.is_some()).await { Ok(pal) } else { Err(pal.app) }
    }

    pub async fn send(&mut self, m: &ToServer) -> bool {
        self.ws.send(text(m)).await.is_ok()
    }

    /// Takes one message, and answers it. `false`: the line is broken.
    pub async fn step(&mut self) -> bool {
        let message = self.ws.next().await;
        self.take(message).await
    }

    pub async fn take(&mut self, message: Option<Result<Message, Error>>) -> bool {
        match message {
            Some(Ok(Message::Text(t))) => {
                // What's already there comes along.
                let mut all = vec![serde_json::from_str::<FromServer>(&t).unwrap()];
                let mut whole = true;
                while let Some(next) = self.ws.next().now_or_never() {
                    match next {
                        Some(Ok(Message::Text(t))) => all.push(serde_json::from_str(&t).unwrap()),
                        Some(Ok(Message::Close(_)) | Err(_)) | None => {
                            whole = false;
                            break;
                        }
                        Some(Ok(_)) => {}
                    }
                }
                for m in self.app.hear(all) {
                    if !self.send(&m).await {
                        return false;
                    }
                }
                whole
            }
            Some(Ok(Message::Close(_)) | Err(_)) | None => false,
            Some(Ok(_)) => true,
        }
    }

    /// Reads until `done`. `false`: the line broke before that.
    pub async fn until(&mut self, done: impl Fn(&App) -> bool) -> bool {
        let wait = async {
            while !done(&self.app) {
                if !self.step().await {
                    // What came last may have been it.
                    return done(&self.app);
                }
            }
            true
        };
        timeout(Duration::from_secs(30), wait).await.expect("waited for 30 seconds")
    }

    pub async fn ask(&mut self, what: Ask) -> Result<Value, String> {
        self.asked += 1;
        let number = self.asked;
        assert!(self.send(&ToServer::Ask { number, what }).await);
        assert!(self.until(|a| a.replies.contains_key(&number)).await);
        self.app.replies.remove(&number).unwrap()
    }

    pub async fn invite(&mut self) -> String {
        self.ask(Ask::Invite).await.unwrap()["code"].as_str().unwrap().into()
    }

    pub async fn share(&mut self, ctx: kanban_core::ops::BoardCtx) {
        let id = ctx.board.id.clone();
        self.ask(Ask::StartBoard { board: Box::new(ctx), pages: vec![], files: vec![] }).await.unwrap();
        self.ask(Ask::FinishBoard { id: id.clone() }).await.unwrap();
        assert!(self.until(|a| a.boards.contains_key(&id)).await);
    }
}
