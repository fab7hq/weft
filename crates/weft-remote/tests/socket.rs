//! The WebSocket listener (remote.md §5, §6): loopback, `/ws` only, the
//! Origin checked at the upgrade, size and rate limits, and a bounded writer
//! per device (§14 test 2).

use std::net::TcpStream;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use tungstenite::client::IntoClientRequest;
use tungstenite::{Message, WebSocket};
use weft_remote::socket::{self, Outbox, Socket};

fn listening() -> (u16, Receiver<Socket>) {
    let (tx, rx) = channel();
    (socket::listen(tx, Default::default()).unwrap(), rx)
}

fn connect(port: u16, path: &str, origin: &str) -> Result<WebSocket<TcpStream>, String> {
    let mut request = format!("ws://127.0.0.1:{port}{path}").into_client_request().unwrap();
    request.headers_mut().insert("origin", origin.parse().unwrap());
    let stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    match tungstenite::client(request, stream) {
        Ok((ws, _)) => Ok(ws),
        Err(tungstenite::HandshakeError::Failure(tungstenite::Error::Http(r))) => {
            Err(r.status().as_u16().to_string())
        }
        Err(e) => Err(e.to_string()),
    }
}

fn opened(rx: &Receiver<Socket>) -> (u64, Outbox) {
    match rx.recv_timeout(Duration::from_secs(5)).expect("opened") {
        Socket::Opened(id, outbox) => (id, outbox),
        _ => panic!("expected an open"),
    }
}

#[test]
fn only_get_ws_from_the_apps_origin_upgrades() {
    let (port, rx) = listening();
    assert_eq!(connect(port, "/ws", "https://evil.example").err().as_deref(), Some("403"));
    assert_eq!(connect(port, "/ws", "null").err().as_deref(), Some("403"));
    assert_eq!(connect(port, "/other", socket::ORIGIN).err().as_deref(), Some("404"));
    // A plain request is not an upgrade, and finds nothing.
    use std::io::{Read, Write};
    let mut plain = TcpStream::connect(("127.0.0.1", port)).unwrap();
    plain.write_all(b"GET / HTTP/1.1\r\nhost: x\r\n\r\n").unwrap();
    let mut answer = String::new();
    plain.read_to_string(&mut answer).unwrap();
    assert!(answer.starts_with("HTTP/1.1 404"), "{answer}");
    assert!(rx.try_recv().is_err(), "nothing refused reached the loop");
    assert!(connect(port, "/ws", socket::ORIGIN).is_ok());
}

/// A connection that never finishes its upgrade is closed, so one that
/// reaches the tunnel holds nothing open; one that upgraded may then stay
/// quiet as long as it likes.
#[test]
fn a_connection_that_never_upgrades_is_closed_and_one_that_did_is_not() {
    use std::io::Read;
    let (port, rx) = listening();
    let mut silent = TcpStream::connect(("127.0.0.1", port)).unwrap();
    let mut ws = connect(port, "/ws", socket::ORIGIN).unwrap();
    let (id, _) = opened(&rx);
    silent.set_read_timeout(Some(socket::HANDSHAKE + Duration::from_secs(5))).unwrap();
    let asked = Instant::now();
    let mut rest = Vec::new();
    assert!(silent.read_to_end(&mut rest).is_ok(), "closed, not timed out here");
    assert!(asked.elapsed() >= socket::HANDSHAKE - Duration::from_secs(1), "{:?}", asked.elapsed());
    ws.send(Message::text("{}")).unwrap();
    assert!(
        matches!(rx.recv_timeout(Duration::from_secs(2)).unwrap(), Socket::Message(got, _) if got == id),
        "the device that upgraded, quiet as long, is still heard"
    );
}

#[test]
fn a_message_over_64_kib_closes_the_socket() {
    let (port, rx) = listening();
    let mut ws = connect(port, "/ws", socket::ORIGIN).unwrap();
    let (id, _) = opened(&rx);
    ws.send(Message::text("x".repeat(64 * 1024 - 100))).unwrap();
    assert!(
        matches!(rx.recv_timeout(Duration::from_secs(2)).unwrap(), Socket::Message(got, _) if got == id)
    );
    let _ = ws.send(Message::text("x".repeat(65 * 1024)));
    assert!(
        matches!(rx.recv_timeout(Duration::from_secs(2)).unwrap(), Socket::Closed(got) if got == id)
    );
}

#[test]
fn more_than_fifty_messages_in_a_second_closes_the_socket() {
    let (port, rx) = listening();
    let mut ws = connect(port, "/ws", socket::ORIGIN).unwrap();
    let (id, _) = opened(&rx);
    for _ in 0..51 {
        let _ = ws.send(Message::text("{}"));
    }
    let mut heard = 0;
    loop {
        match rx.recv_timeout(Duration::from_secs(2)).unwrap() {
            Socket::Message(..) => heard += 1,
            Socket::Closed(got) => {
                assert_eq!(got, id);
                break;
            }
            _ => {}
        }
    }
    assert_eq!(heard, 50);
}

/// A device that no longer reads leaves its writer waiting on the network.
/// Closed, it is cut off all the same, and nothing it says is heard any more.
#[test]
fn one_that_reads_nothing_is_cut_off_when_it_is_closed() {
    let (port, rx) = listening();
    let mut ws = connect(port, "/ws", socket::ORIGIN).unwrap();
    let (_, outbox) = opened(&rx);
    let much = "x".repeat(1024 * 1024);
    for _ in 0..20 {
        outbox.send(much.clone());
    }
    std::thread::sleep(Duration::from_millis(300));
    assert!(outbox.queued() > 0, "its writer waits");
    outbox.close();
    let said = rx.recv_timeout(Duration::from_secs(2));
    assert!(matches!(said, Ok(Socket::Closed(_))), "still open");
    let _ = ws.send(Message::text("{}"));
    assert!(rx.recv_timeout(Duration::from_millis(300)).is_err(), "still heard");
}
