use super::*;
use crate::boards::tests::{board, title};
use crate::test_net::{Pal, socket, text};
use crate::{db, desk, people};
use jiff::Timestamp;
use kanban_core::ops::Op;
use kanban_core::sync::fit::Refusal;
use kanban_core::sync::referee::Answer;
use std::path::Path;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio_tungstenite::tungstenite::Message as Raw;

/// A running server, and the code of the first link.
async fn start(folder: &Path) -> (u16, String) {
    let code = people::owner_link(&mut db::open(folder).unwrap(), Timestamp::now()).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(serve(listener, desk::start(folder).unwrap()));
    (port, code)
}

async fn ended(ws: &mut crate::test_net::Socket) -> bool {
    let all = async { while let Some(Ok(m)) = ws.next().await && !m.is_close() {} };
    timeout(Duration::from_secs(8), all).await.is_ok()
}

async fn get_page(port: u16, path: &str) -> String {
    let mut s = tokio::net::TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    s.write_all(format!("GET {path} HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n").as_bytes()).await.unwrap();
    let mut all = String::new();
    s.read_to_string(&mut all).await.unwrap();
    all
}

#[tokio::test(flavor = "multi_thread")]
async fn a_person_joins_and_makes_a_board() {
    let d = tempfile::tempdir().unwrap();
    let (port, code) = start(d.path()).await;
    // Looking at the link in a browser doesn't use it up, and doesn't repeat it.
    let page = get_page(port, &format!("/join/{code}")).await;
    assert!(page.contains("200 OK") && page.contains("invited") && !page.contains(&code));
    let mut robin = Pal::join(port, &code, "Robin").await;
    robin.share(board("b")).await;
    let code = robin.invite().await;
    let mut sam = Pal::join(port, &code, "Sam").await;
    let m = sam.app.make("b", title("hello")).unwrap();
    sam.send(&m).await;
    let shows = |a: &crate::test_app::App| a.boards["b"].mirror.confirmed.ctx.board.columns[0].cards[0].title == "hello";
    assert!(robin.until(shows).await && sam.until(|a| a.waiting() == 0).await);
}

#[tokio::test(flavor = "multi_thread")]
async fn after_ten_tries_one_has_to_wait() {
    let d = tempfile::tempdir().unwrap();
    let (port, code) = start(d.path()).await;
    let why = |p: Pal| if let Some(FromServer::CantJoin { why }) = p.app.ended { why } else { String::new() };
    for _ in 0..10 {
        assert!(why(Pal::join(port, "wrong", "Kim").await).contains("ask for a new one"));
    }
    // Also with the right one.
    assert!(why(Pal::join(port, &code, "Kim").await).contains("wait a minute"));
}

#[test]
fn whose_address_counts() {
    let mut h = HeaderMap::new();
    h.append("x-forwarded-for", "6.6.6.6, 1.2.3.4".parse().unwrap());
    let ip = |s: &str| s.parse::<IpAddr>().unwrap();
    for near in ["127.0.0.1", "172.18.0.2", "::1", "::ffff:172.18.0.2"] {
        assert_eq!(address(ip(near), &h), ip("1.2.3.4"));
        assert_eq!(address(ip(near), &HeaderMap::new()), ip(near));
    }
    // Someone from outside could write anything there.
    assert_eq!(address(ip("5.5.5.5"), &h), ip("5.5.5.5"));
}

#[tokio::test(flavor = "multi_thread")]
async fn rubbish_ends_only_its_own_connection() {
    let d = tempfile::tempdir().unwrap();
    let (port, code) = start(d.path()).await;
    let mut robin = Pal::join(port, &code, "Robin").await;
    robin.share(board("b")).await;
    let long = ToServer::Hello { format: 1, key: "x".repeat(MAX_FIRST), boards: vec![] };
    let deep = "[".repeat(200_000);
    for first in [Raw::text("rubbish"), Raw::text("{}"), Raw::binary(vec![1, 2]), text(&long), Raw::text(deep), text(&ToServer::Fetch { board: "b".into() })] {
        let mut ws = socket(port).await.unwrap();
        let _ = ws.send(first).await;
        assert!(ended(&mut ws).await);
    }
    // Nobody waits for someone who says nothing, and others can connect meanwhile.
    let mut silent = Vec::new();
    for _ in 0..3 {
        silent.push(socket(port).await.unwrap());
    }
    let other = Pal::again(port, robin.app).await.ok().unwrap();
    assert!(other.app.ready);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_change_over_20_mb_is_refused_with_a_reason() {
    let d = tempfile::tempdir().unwrap();
    let (port, code) = start(d.path()).await;
    let mut robin = Pal::join(port, &code, "Robin").await;
    robin.share(board("b")).await;
    let ToServer::Change { board, mut change } = robin.app.make("b", title("x")).unwrap() else { panic!() };
    change.op = Op::WriteDoc { title: "x".into(), text: Some("x".repeat(21 << 20)) };
    robin.send(&ToServer::Change { board, change }).await;
    assert!(robin.until(|a| !a.answered.is_empty()).await);
    assert!(matches!(&robin.app.answered[0].1, Answer::Refused(Refusal::Invalid(why)) if why.contains("20 MB")));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_reader_that_stops_reading_holds_nobody_up() {
    let d = tempfile::tempdir().unwrap();
    let (port, code) = start(d.path()).await;
    let mut robin = Pal::join(port, &code, "Robin").await;
    robin.share(board("b")).await;
    let code = robin.invite().await;
    let sam = Pal::join(port, &code, "Sam").await;
    for i in 0..35 {
        let m = robin.app.make("b", Op::WriteDoc { title: "Long".into(), text: Some(format!("{i}{}", "x".repeat(200_000))) }).unwrap();
        robin.send(&m).await;
        assert!(robin.until(|a| a.waiting() == 0).await);
    }
    // Once Sam reads on, the line is found broken; connecting again brings everything.
    let mut sam = sam;
    while sam.step().await {}
    let sam = Pal::again(port, sam.app).await.ok().unwrap();
    assert_eq!(sam.app.boards["b"].mirror.confirmed.checksum(), robin.app.boards["b"].mirror.confirmed.checksum());
}

#[tokio::test(flavor = "multi_thread")]
async fn fast_changes_all_count() {
    let d = tempfile::tempdir().unwrap();
    let (port, code) = start(d.path()).await;
    let mut robin = Pal::join(port, &code, "Robin").await;
    robin.share(board("b")).await;
    let begun = Instant::now();
    for i in 0..200 {
        let m = robin.app.make("b", title(&format!("{i}"))).unwrap();
        robin.send(&m).await;
    }
    assert!(robin.until(|a| a.waiting() == 0).await);
    assert!(begun.elapsed() >= Duration::from_millis(2900), "{:?}", begun.elapsed());
    assert_eq!(robin.app.boards["b"].mirror.seq, 200);
}
