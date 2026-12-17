//! The connection to the team's server. It carries messages between the server and the cloud folder, and comes back by
//! itself. The window isn't involved: it sees the folder change, as with any other program.
//! Only uses the core, so that the server's tests can take this file in.
use futures_util::{FutureExt, SinkExt, StreamExt};
use kanban_core::cloud::{End, Notice, Session, Stopped, address};
use kanban_core::storage::{Lock, LockGuard};
use kanban_core::store::StoreError;
use kanban_core::sync::wire::{Ask, FromServer, Spot, ToServer};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::hash::{BuildHasher, RandomState};
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio::net::TcpStream;
use tokio::sync::{mpsc, oneshot, watch};
use tokio::time::{Instant, sleep_until, timeout};
use tokio_tungstenite::tungstenite::{Message, protocol::WebSocketConfig};
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, connect_async_with_config};

/// After a lost connection; it doubles each time up to `MOST`.
const SOON: Duration = Duration::from_secs(1);
/// A connection that lasted this long was a good one.
const STEADY: Duration = Duration::from_secs(10);
const MOST: Duration = Duration::from_secs(60);
/// When the server refuses this app, only an update or the owner changes that.
const REFUSED: Duration = Duration::from_secs(600);
/// The server pings every 30 seconds.
const SILENT: Duration = Duration::from_secs(if cfg!(test) { 6 } else { 90 });
const CONNECT: Duration = Duration::from_secs(20);
/// A server that says it moved is believed once in this time, so that two can't send the app in a circle.
const MOVES: Duration = Duration::from_secs(3600);
/// A whole board comes in one message, without its pages.
const MAX_MESSAGE: usize = 256 << 20;
/// Between two messages about where one is.
const STEPS: Duration = Duration::from_millis(200);
/// So many messages are taken together.
const AT_ONCE: usize = 200;
/// A line that was told to end is gone by then.
const LINGERS: Duration = Duration::from_secs(3);
pub const OFFLINE: &str = "You're offline";

#[derive(Debug, Clone)]
pub enum Say {
    /// How to ask it for things. This comes first.
    Line(Handle),
    State(State),
    /// New ones.
    Notices(Vec<Notice>),
    /// Where everyone is who's at a shared board, one place for each person.
    Here(Vec<(String, Spot)>),
    /// This computer isn't in the team any more, and the folder is gone. What wasn't sent is in this file.
    Gone(Option<PathBuf>),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum State {
    /// Another Puffling on this computer is connected.
    Off,
    Connecting,
    On,
    Waiting { until: Instant },
    Stopped(Stopped),
}

/// Where the key is kept.
pub trait Keys: Send + Sync + 'static {
    fn get(&self) -> Option<String>;
    /// `None` removes it.
    fn put(&self, key: Option<&str>) -> Result<(), String>;
}

pub enum Order {
    Ask(Ask, oneshot::Sender<Result<Value, String>>),
    Now,
    /// Tries the team's server at another address, and stays there if it's the same one.
    To(String),
}

/// Talks to a running line.
#[derive(Debug, Clone)]
pub struct Handle(mpsc::UnboundedSender<Order>, watch::Sender<Option<Spot>>);

pub struct Orders {
    pub all: mpsc::UnboundedReceiver<Order>,
    /// Where one is. Only the newest counts.
    pub spot: watch::Receiver<Option<Spot>>,
}

pub fn handle() -> (Handle, Orders) {
    let ((to, all), (here, spot)) = (mpsc::unbounded_channel(), watch::channel(None));
    (Handle(to, here), Orders { all, spot })
}

impl Handle {
    /// Sent at once; the answer comes later.
    pub fn ask(&self, what: Ask) -> impl Future<Output = Result<Value, String>> + Send + use<> {
        let (to, answer) = oneshot::channel();
        let _ = self.0.send(Order::Ask(what, to));
        async { answer.await.unwrap_or_else(|_| Err(OFFLINE.into())) }
    }

    /// One after the other; the first refusal ends it. Gives the last answer.
    pub async fn ask_all(self, all: Vec<Ask>) -> Result<Value, String> {
        let mut last = Value::Null;
        for what in all {
            last = self.ask(what).await?;
        }
        Ok(last)
    }

    /// Where one is. It's told again after a lost connection.
    pub fn here(&self, spot: Option<Spot>) {
        self.1.send_replace(spot);
    }

    /// `to` went through `address`.
    pub fn go_to(&self, to: String) {
        let _ = self.0.send(Order::To(to));
    }

    /// The network is back: doesn't wait any longer.
    pub fn try_now(&self) {
        let _ = self.0.send(Order::Now);
    }
}

type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;

pub(super) async fn connect(address: &str) -> Result<Socket, String> {
    // `https` becomes `wss`, and `http` `ws`.
    let url = format!("{}/live", address.replacen("http", "ws", 1));
    let config = WebSocketConfig::default().max_message_size(Some(MAX_MESSAGE)).max_frame_size(Some(MAX_MESSAGE));
    match timeout(CONNECT, connect_async_with_config(url, Some(config), true)).await {
        Ok(Ok((ws, _))) => Ok(ws),
        Ok(Err(e)) => Err(e.to_string()),
        Err(_) => Err("it took too long".into()),
    }
}

fn text(m: &ToServer) -> Message {
    Message::text(serde_json::to_string(m).expect("messages are plain data"))
}

/// Uses an invite. From then on `run` does the rest. A line on the same folder has to be ending.
pub async fn join(dir: PathBuf, aside: PathBuf, link: &str, name: &str, computer: &str, keys: &impl Keys) -> Result<(), String> {
    let (address, first) = Session::join(link, name, computer)?;
    let was_there = dir.exists();
    let result = join_at(&dir, aside, &address, first, keys).await;
    if result.is_err() && !was_there {
        // Only the lock is in it.
        let _ = std::fs::remove_dir_all(&dir);
    }
    result
}

async fn join_at(dir: &Path, aside: PathBuf, address: &str, first: ToServer, keys: &impl Keys) -> Result<(), String> {
    let begun = Instant::now();
    let _lock = loop {
        match Lock::try_acquire(&dir.join("line.lock")).map_err(|e| e.to_string())? {
            Some(lock) => break lock,
            None if begun.elapsed() > LINGERS => return Err("Puffling is connected already. Close it, then try again".into()),
            None => tokio::time::sleep(Duration::from_millis(50)).await,
        }
    };
    let mut ws = connect(address).await.map_err(|e| format!("Couldn't reach your team's server: {e}"))?;
    ws.send(text(&first)).await.map_err(|e| e.to_string())?;
    let first = loop {
        match timeout(CONNECT, ws.next()).await {
            Ok(Some(Ok(Message::Text(t)))) => break serde_json::from_str::<FromServer>(&t).map_err(|_| "That server answered with something odd")?,
            Ok(Some(Ok(Message::Ping(_) | Message::Pong(_)))) => {}
            _ => return Err("The server didn't answer".into()),
        }
    };
    if let FromServer::Welcome { key: Some(key), .. } = &first {
        keys.put(Some(key))?;
    }
    let (dir, at) = (dir.to_path_buf(), address.to_string());
    let heard = tokio::task::spawn_blocking(move || Session::welcomed(dir, aside, &at, first)).await;
    let (session, heard) = heard.map_err(|e| e.to_string())?.map_err(|e| e.to_string())?;
    let _ = ws.close(None).await;
    match heard.end {
        _ if session.is_some() => Ok(()),
        Some(End::CantJoin(why)) => Err(why),
        Some(End::Moved(to)) => Err(format!("Your team's server has moved to {to}. Ask for a new link")),
        Some(End::Stopped(s)) => Err(s.words().into()),
        _ => Err("That server answered with something odd".into()),
    }
}

/// Tells whenever a change waits or there's something to say, whichever program wrote it.
fn watch(dir: &Path) -> (mpsc::Receiver<()>, Option<impl Sized>) {
    let (to, from) = mpsc::channel(1);
    let news = |p: &Path| p.file_name().is_some_and(|n| n == "pending.jsonl" || n == "notices.jsonl");
    let watcher = notify_debouncer_mini::new_debouncer(Duration::from_millis(50), move |found| {
        // Missed events are like any.
        let any = match found {
            Ok(notify_debouncer_mini::DebouncedEventBatch::Events(events)) => events.iter().any(|e| news(&e.path)),
            _ => true,
        };
        if any {
            let _ = to.try_send(());
        }
    });
    let watcher = watcher.and_then(|mut w| w.watcher().watch(dir, notify::RecursiveMode::Recursive).map(|()| w));
    (from, watcher.ok())
}

/// What a connection works with. It goes to another thread and back, as disks can be slow.
struct Work {
    session: Session,
    /// Notices that aren't news.
    said: HashSet<String>,
}

async fn with<T: Send + 'static>(work: &mut Option<Work>, f: impl FnOnce(&mut Work) -> Result<T, StoreError> + Send + 'static) -> Option<T> {
    let mut w = work.take()?;
    let done = tokio::task::spawn_blocking(move || {
        let done = f(&mut w);
        (w, done)
    });
    let (w, done) = done.await.ok()?;
    *work = Some(w);
    done.inspect_err(|e| eprintln!("cloud boards: {e}")).ok()
}

#[derive(Default)]
struct Over {
    /// Since when all that was missed had come.
    ready: Option<Instant>,
    end: Option<End>,
    /// The person wants to go to this address.
    to: Option<String>,
}

/// Stays connected for as long as it's polled. Ends once this computer is in no team.
pub async fn run(dir: PathBuf, aside: PathBuf, keys: impl Keys, mut orders: Orders, say: mpsc::UnboundedSender<Say>) {
    let tell = |s: State| drop(say.send(Say::State(s)));
    let Some(_lock) = only_one(&dir, &mut orders, &tell).await else { return };
    let (mut changed, _watcher) = watch(&dir);
    let (mut wait, mut said) = (SOON, None);
    let (mut elsewhere, mut moved) = (None::<String>, None::<Instant>);
    loop {
        tell(State::Connecting);
        let (d, a) = (dir.clone(), aside.clone());
        let opened = tokio::task::spawn_blocking(move || {
            let Some(session) = Session::open(d, a)? else { return Ok(None) };
            let notices = session.notices()?.into_iter().map(|n| n.id).collect::<HashSet<_>>();
            Ok::<_, StoreError>(Some((session.account()?.address, session, notices)))
        });
        let mut over = Over::default();
        let mut home = true;
        match opened.await {
            Ok(Ok(None)) => {
                let _ = say.send(Say::Gone(None));
                return;
            }
            Ok(Ok(Some((address, session, notices)))) => {
                home = elsewhere.is_none();
                let at = elsewhere.take().unwrap_or(address);
                let mut work = Some(Work { session, said: said.take().unwrap_or(notices) });
                talk(&at, &mut work, &keys, &mut orders, &mut changed, &say, &mut over).await;
                said = work.map(|w| w.said);
                let _ = say.send(Say::Here(Vec::new()));
            }
            Ok(Err(e)) => eprintln!("cloud boards: {e}"),
            Err(_) => {}
        }
        // Not after a moment: it may go wrong the same way every time.
        if over.ready.is_some_and(|t| t.elapsed() > STEADY) {
            wait = SOON;
        }
        if over.to.is_some() {
            elsewhere = over.to;
            continue;
        }
        let mut stopped = None;
        match over.end {
            Some(End::Removed(unsent)) => {
                let _ = keys.put(None);
                let _ = say.send(Say::Gone(unsent));
                return;
            }
            Some(End::Moved(to)) if moved.is_none_or(|t| t.elapsed() > MOVES) => {
                moved = Some(Instant::now());
                if let Ok(to) = address(&to) {
                    elsewhere = Some(to);
                    continue;
                }
            }
            // What another server than one's own says about the key means nothing.
            Some(End::Stopped(s)) if home => stopped = Some(s),
            _ => {}
        }
        let pause = if stopped.is_some() { REFUSED } else { wait };
        // Not all at the same moment, when a server comes back.
        let more = RandomState::new().hash_one(0) % 1000;
        let until = Instant::now() + pause + pause / 4 * more as u32 / 1000;
        tell(stopped.map_or(State::Waiting { until }, State::Stopped));
        elsewhere = rest(until, &mut orders).await;
        wait = (wait * 2).min(MOST);
    }
}

/// Waits while another program is connected.
async fn only_one(dir: &Path, orders: &mut Orders, tell: &impl Fn(State)) -> Option<LockGuard> {
    let mut off = false;
    loop {
        match Lock::try_acquire(&dir.join("line.lock")) {
            Ok(Some(lock)) => return Some(lock),
            Ok(None) if !std::mem::replace(&mut off, true) => tell(State::Off),
            Ok(None) => {}
            Err(e) => {
                eprintln!("cloud boards: {e}");
                return None;
            }
        }
        rest(Instant::now() + Duration::from_secs(if cfg!(test) { 1 } else { 5 }), orders).await;
    }
}

/// Gives the address the person wants to go to.
async fn rest(until: Instant, orders: &mut Orders) -> Option<String> {
    loop {
        tokio::select! {
            () = sleep_until(until) => return None,
            order = orders.all.recv() => match order {
                Some(Order::Now) => return None,
                Some(Order::To(to)) => return Some(to),
                Some(Order::Ask(_, back)) => drop(back.send(Err(OFFLINE.into()))),
                None => {
                    sleep_until(until).await;
                    return None;
                }
            }
        }
    }
}

/// One connection, from hello to its end.
async fn talk(at: &str, work: &mut Option<Work>, keys: &impl Keys, orders: &mut Orders, changed: &mut mpsc::Receiver<()>, say: &mpsc::UnboundedSender<Say>, over: &mut Over) {
    // Someone who asks for something meanwhile hears that it can't be done now.
    let ws = tokio::select! {
        ws = connect(at) => ws,
        to = async { loop { if let Some(to) = rest(Instant::now() + CONNECT, orders).await { break to } } } => {
            over.to = Some(to);
            return;
        }
    };
    let Ok(ws) = ws else { return };
    let (mut sink, mut from) = ws.split();
    let (key, to) = (keys.get().unwrap_or_default(), at.to_string());
    let Some(hello) = with(work, move |w| w.session.hello(&key, &to)).await else { return };
    let mut asked: HashMap<u64, oneshot::Sender<Result<Value, String>>> = HashMap::new();
    let (mut number, mut alone) = (0, false);
    // Once sending fails it only reads on, as the reason may still be there.
    let mut open = sink.send(text(&hello)).await.is_ok();
    let mut heard_at = Instant::now();
    // The one who moved last is at the end.
    let mut places: Vec<(String, String, Spot)> = Vec::new();
    let mut told_at = None::<Instant>;
    let mut tell_at = orders.spot.borrow_and_update().is_some().then_some(heard_at);
    loop {
        let mut send: Vec<ToServer> = Vec::new();
        let mut look = false;
        tokio::select! {
            message = from.next() => {
                heard_at = Instant::now();
                let mut texts = Vec::new();
                let mut next = Some(message);
                let mut whole = true;
                while let Some(message) = next {
                    match message {
                        Some(Ok(Message::Text(t))) => texts.push(t),
                        Some(Ok(Message::Close(_)) | Err(_)) | None => {
                            whole = false;
                            break;
                        }
                        // A good moment to see whether something was missed.
                        Some(Ok(_)) => look = true,
                    }
                    next = if texts.len() < AT_ONCE { from.next().now_or_never() } else { None };
                }
                if !texts.is_empty() {
                    let heard = with(work, move |w| {
                        let all: Result<Vec<FromServer>, _> = texts.iter().map(|t| serde_json::from_str(t)).collect();
                        let all = all.map_err(|e| StoreError::Refused(format!("the server said something odd: {e}")))?;
                        let heard = w.session.hear(all)?;
                        Ok((heard, w.session.is_ready()))
                    });
                    let Some((heard, ready)) = heard.await else { return };
                    if let Some(key) = heard.key
                        && let Err(e) = keys.put(Some(&key))
                    {
                        eprintln!("cloud boards: {e}");
                    }
                    for (n, said) in heard.replies {
                        if let Some(back) = asked.remove(&n) {
                            let _ = back.send(said);
                        }
                    }
                    if !heard.places.is_empty() {
                        for (computer, person, spot) in heard.places {
                            places.retain(|p| p.0 != computer);
                            places.extend(spot.map(|s| (computer, person, s)));
                        }
                        let last = |i: usize| !places[i + 1..].iter().any(|p| p.1 == places[i].1);
                        let each = (0..places.len()).filter(|i| last(*i)).map(|i| (places[i].1.clone(), places[i].2.clone())).collect();
                        let _ = say.send(Say::Here(each));
                    }
                    if heard.end.is_some() {
                        over.end = heard.end;
                        return;
                    }
                    if ready && over.ready.is_none() {
                        over.ready = Some(Instant::now());
                        let _ = say.send(Say::State(State::On));
                    }
                    send = heard.send;
                }
                if !whole {
                    return;
                }
            }
            Some(()) = changed.recv() => look = true,
            Ok(()) = orders.spot.changed(), if tell_at.is_none() => {
                let now = Instant::now();
                tell_at = Some(told_at.map_or(now, |t| now.max(t + STEPS)));
            }
            () = sleep_until(tell_at.unwrap_or(heard_at)), if tell_at.is_some() => {
                (told_at, tell_at) = (Some(Instant::now()), None);
                send.push(ToServer::Here { spot: orders.spot.borrow_and_update().clone() });
            }
            order = orders.all.recv(), if !alone => match order {
                Some(Order::Ask(what, back)) => {
                    number += 1;
                    asked.insert(number, back);
                    send.push(ToServer::Ask { number, what });
                }
                Some(Order::Now) => {}
                Some(Order::To(to)) => {
                    over.to = Some(to);
                    return;
                }
                // Nobody can ask for anything any more.
                None => alone = true,
            },
            () = sleep_until(heard_at + SILENT) => return,
        }
        if look {
            let found = with(work, |w| {
                let mut new = w.session.notices()?;
                new.retain(|n| w.said.insert(n.id.clone()));
                Ok((w.session.to_send()?, new))
            });
            let Some((more, new)) = found.await else { return };
            send.extend(more);
            if !new.is_empty() {
                let _ = say.send(Say::Notices(new));
            }
        }
        for m in send {
            open = open && sink.send(text(&m)).await.is_ok();
        }
    }
}
