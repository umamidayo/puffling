//! The web address: a page for people, and the live connection for the app.
use crate::desk::{Desk, Letter, Sent, Waiting, outbox};
use axum::Router;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{ConnectInfo, State};
use axum::http::{HeaderMap, header};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::get;
use futures_util::stream::{SplitSink, SplitStream};
use futures_util::{SinkExt, StreamExt};
use kanban_core::sync::wire::{FromServer, ToServer};
use std::collections::{HashMap, VecDeque};
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;
use tokio::net::TcpListener;
use tokio::sync::{Semaphore, mpsc, oneshot};
use tokio::time::{Instant, interval, sleep_until, timeout};

/// A change may have 20 MB; a little more is read, so that a larger one gets a reason instead of a broken line.
const MAX_MESSAGE: usize = 24 << 20;
/// From someone who hasn't shown a key yet. It names every board they have.
const MAX_FIRST: usize = 1 << 20;
const FIRST_WITHIN: Duration = Duration::from_secs(10);
const PING_EVERY: Duration = Duration::from_secs(30);
/// Without a whole message from them, or while one can't be handed over. In tests, enough for 21 MB on a busy computer.
const PATIENCE: Duration = if cfg!(test) { Duration::from_secs(10) } else { Duration::from_secs(300) };
const TICK: Duration = Duration::from_secs(5);
const A_SECOND: u32 = 50;
const JOINS_A_MINUTE: usize = 10;

/// What one address is doing, before it has shown a key.
struct Gate {
    joins: VecDeque<Instant>,
    /// Each may make the server read up to 24 MB.
    greeting: Arc<Semaphore>,
}

#[derive(Clone)]
struct Net {
    desk: Desk,
    gates: Arc<Mutex<HashMap<IpAddr, Gate>>>,
    /// The same for all addresses together.
    greeting: Arc<Semaphore>,
}

impl Net {
    fn gate<T>(&self, ip: IpAddr, f: impl FnOnce(&mut Gate) -> T) -> T {
        let mut gates = self.gates.lock().unwrap_or_else(PoisonError::into_inner);
        if gates.len() > 1000 {
            gates.retain(|_, g| g.greeting.available_permits() < 4 || g.joins.back().is_some_and(|t| t.elapsed().as_secs() < 60));
        }
        f(gates.entry(ip).or_insert_with(|| Gate { joins: VecDeque::new(), greeting: Arc::new(Semaphore::new(4)) }))
    }

    fn may_join(&self, ip: IpAddr) -> bool {
        self.gate(ip, |g| {
            g.joins.retain(|t| t.elapsed().as_secs() < 60);
            g.joins.push_back(Instant::now());
            // Trying on doesn't make the wait longer than it has to be.
            g.joins.truncate(JOINS_A_MINUTE + 1);
            g.joins.len() <= JOINS_A_MINUTE
        })
    }
}

pub async fn serve(listener: TcpListener, desk: Desk) -> std::io::Result<()> {
    let app = Router::new()
        .route("/", get("Puffling server"))
        .route("/join/{code}", get(join_page))
        .route("/live", get(live))
        .with_state(Net { desk: desk.clone(), gates: Arc::default(), greeting: Arc::new(Semaphore::new(16)) });
    let tick = async {
        let mut every = interval(TICK);
        loop {
            every.tick().await;
            if !desk.send(Letter::Tick).await {
                return Ok(());
            }
        }
    };
    tokio::select! {
        end = axum::serve(listener, app.into_make_service_with_connect_info::<SocketAddr>()).into_future() => end,
        end = tick => end,
    }
}

async fn join_page() -> impl IntoResponse {
    let page = "<!doctype html><html lang=en><meta charset=utf-8><meta name=viewport content=\"width=device-width\"><title>Puffling</title>\
        <body style=\"font:18px/1.5 system-ui;max-width:32em;margin:15vh auto;padding:0 1em\"><h1>You're invited to a Puffling team</h1>\
        <p>Copy the address of this page. In Puffling, choose <b>Join a team</b> and paste it there.</p>\
        <p>The link works once, so don't pass it on.</p>";
    ([(header::REFERRER_POLICY, "no-referrer"), (header::CACHE_CONTROL, "no-store")], Html(page))
}

/// Behind a web server on the same machine or network, it says whose connection it passes on.
fn address(peer: IpAddr, headers: &HeaderMap) -> IpAddr {
    let near = match peer.to_canonical() {
        IpAddr::V4(a) => a.is_loopback() || a.is_private(),
        IpAddr::V6(a) => a.is_loopback() || a.is_unique_local(),
    };
    let told = || headers.get_all("x-forwarded-for").iter().next_back()?.to_str().ok()?.rsplit(',').next()?.trim().parse().ok();
    if near { told().unwrap_or(peer) } else { peer }
}

async fn live(State(net): State<Net>, ConnectInfo(peer): ConnectInfo<SocketAddr>, headers: HeaderMap, up: WebSocketUpgrade) -> Response {
    let ip = address(peer.ip(), &headers);
    up.max_message_size(MAX_MESSAGE).max_frame_size(MAX_MESSAGE).on_upgrade(move |socket| talk(net, ip, socket))
}

async fn talk(net: Net, ip: IpAddr, socket: WebSocket) {
    let (sink, mut stream) = socket.split();
    let greeting = net.gate(ip, |g| g.greeting.clone());
    let (Ok(a), Ok(b)) = (greeting.acquire_owned().await, net.greeting.clone().acquire_owned().await) else { return };
    let Ok(Some((first, _))) = timeout(FIRST_WITHIN, next(&mut stream, MAX_FIRST)).await else { return };
    drop((a, b));
    let (to, from, waiting) = outbox();
    if matches!(first, ToServer::Join { .. }) && !net.may_join(ip) {
        to.send(&FromServer::CantJoin { why: "too many tries; wait a minute".into() });
        drop(to);
        if let Ok(true) = timeout(FIRST_WITHIN, write(sink, from, &waiting)).await {
            hang_up(stream).await;
        }
        return;
    }
    let (done, conn) = oneshot::channel();
    if !net.desk.send(Letter::Open { first, to, done }).await {
        return;
    }
    let Ok(conn) = conn.await else {
        // They're told why not, and that's all.
        if let Ok(true) = timeout(FIRST_WITHIN, write(sink, from, &waiting)).await {
            hang_up(stream).await;
        }
        return;
    };
    let read = async {
        let mut free = Instant::now();
        while let Ok(Some((what, size))) = timeout(PATIENCE, next(&mut stream, MAX_MESSAGE)).await {
            // Too fast: the rest waits on their side.
            let cost = if matches!(what, ToServer::Fetch { .. }) { A_SECOND } else { 1 };
            let now = Instant::now();
            free = free.max(now.checked_sub(Duration::from_secs(1)).unwrap_or(now)) + Duration::from_secs(1) * cost / A_SECOND;
            sleep_until(free).await;
            if !net.desk.send(Letter::Said { conn, what, size }).await {
                break;
            }
        }
    };
    let said = tokio::select! {
        () = read => false,
        said = write(sink, from, &waiting) => said,
    };
    net.desk.send(Letter::Closed { conn }).await;
    if said {
        hang_up(stream).await;
    }
}

/// Waits until they've hung up too. If they were still sending to a closed line, their computer would throw away the
/// last message, which says why it's over.
async fn hang_up(mut stream: SplitStream<WebSocket>) {
    let _ = timeout(FIRST_WITHIN, async { while let Some(Ok(_)) = stream.next().await {} }).await;
}

/// `None`: it's over, or they sent something that makes no sense.
/// Too long is refused before it's parsed, which can take many times its size in memory.
async fn next(stream: &mut SplitStream<WebSocket>, max: usize) -> Option<(ToServer, usize)> {
    loop {
        match stream.next().await?.ok()? {
            Message::Text(t) if t.len() > max => return None,
            Message::Text(t) => return Some((serde_json::from_str(&t).ok()?, t.len())),
            Message::Ping(_) | Message::Pong(_) => {}
            Message::Binary(_) | Message::Close(_) => return None,
        }
    }
}

/// Until the desk lets go of the line and all has been sent, or it can't be (`false`).
async fn write(mut sink: SplitSink<WebSocket, Message>, mut from: mpsc::UnboundedReceiver<Sent>, waiting: &Waiting) -> bool {
    let all = async {
        let mut ping = interval(PING_EVERY);
        loop {
            let message = tokio::select! {
                sent = from.recv() => match sent {
                    Some(s) => {
                        let sent = timeout(PATIENCE, sink.send(Message::Text((&*s.text).into()))).await;
                        waiting.done(&s);
                        if !matches!(sent, Ok(Ok(()))) {
                            return false;
                        }
                        continue;
                    }
                    None => Message::Close(None),
                },
                _ = ping.tick() => Message::Ping(Default::default()),
            };
            let last = matches!(message, Message::Close(_));
            let sent = matches!(timeout(PATIENCE, sink.send(message)).await, Ok(Ok(())));
            if !sent || last {
                return sent;
            }
        }
    };
    tokio::select! {
        said = all => said,
        () = waiting.cut.notified() => false,
    }
}

#[cfg(test)]
#[path = "net_tests.rs"]
mod tests;
