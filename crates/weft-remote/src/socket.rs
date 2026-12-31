//! The WebSocket a device connects to (remote.md §5, §6): on a loopback port,
//! which `cloudflared` carries; only `GET /ws` with the app's Origin
//! upgrades, and everything else is refused at the upgrade, but for a
//! private link to a file (`/f/…`), which `links` answers. Each connection
//! has a reader thread and a writer thread with a bounded queue, so a slow
//! device never slows the loop or another device.

use std::collections::VecDeque;
use std::io::Write;
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use tungstenite::handshake::server::{ErrorResponse, Request, Response};
use tungstenite::protocol::{Role, WebSocketConfig};
use tungstenite::{Message, WebSocket};

/// The one page a device may connect from.
pub const ORIGIN: &str = "https://weft.getfab7.com";
/// The largest message a device may send.
pub const MAX_MESSAGE: usize = 64 * 1024;
/// The most messages a device may send in a second.
pub const PER_SECOND: u32 = 50;
/// How many messages may wait for a device before what it follows starts over;
/// twice this, and it is closed.
pub const QUEUE: usize = 64;
/// What the system may hold for a device it has not yet taken. Left to the
/// system, Linux grows it to megabytes, so a device that stops reading fills
/// that rather than its queue.
pub const SEND_BUFFER: usize = 64 * 1024;

/// How long a connection has to finish its upgrade. One reaching the tunnel
/// that never does is closed, so it holds no thread or socket open.
pub const HANDSHAKE: Duration = Duration::from_secs(10);

/// How long a write may wait for a device that takes nothing. It has then
/// gone, and its connection ends.
const TAKES_WITHIN: Duration = Duration::from_secs(30);

/// What a connection tells the loop.
pub enum Socket {
    Opened(u64, Outbox),
    Message(u64, String),
    Closed(u64),
}

/// Listen on `127.0.0.1` at a port the system picks; answers the port.
/// `links` are the private links to files it serves beside the WebSocket.
pub fn listen<T: From<Socket> + Send + 'static>(
    tx: Sender<T>,
    links: crate::links::Links,
) -> std::io::Result<u16> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let port = listener.local_addr()?.port();
    std::thread::spawn(move || {
        for (id, stream) in (1u64..).zip(listener.incoming().flatten()) {
            let (tx, links) = (tx.clone(), links.clone());
            std::thread::spawn(move || {
                if !link(&stream, &links) {
                    serve(id, stream, tx);
                }
            });
        }
    });
    Ok(port)
}

/// Answer a connection that asks for a private link; whether it did. Its
/// first bytes are looked at without taking them, so a WebSocket upgrade
/// still reads its request whole.
fn link(stream: &TcpStream, links: &crate::links::Links) -> bool {
    if stream.set_read_timeout(Some(HANDSHAKE)).is_err() {
        return true;
    }
    let mut first = [0u8; 12];
    let deadline = Instant::now() + HANDSHAKE;
    loop {
        let n = match stream.peek(&mut first) {
            Ok(n) => n,
            Err(_) => return true,
        };
        if n == 0 || crate::links::asks_for_link(&first[..n]) || n == first.len() {
            break;
        }
        // Fewer bytes than a method and a path: wait for the rest.
        if Instant::now() > deadline {
            return true;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    if !crate::links::asks_for_link(&first) {
        return false;
    }
    if let Ok(s) = stream.try_clone() {
        crate::links::serve(s, links);
    }
    true
}

fn config() -> WebSocketConfig {
    WebSocketConfig::default().max_message_size(Some(MAX_MESSAGE)).max_frame_size(Some(MAX_MESSAGE))
}

/// Set the socket's send buffer to `size`, which also stops the system from
/// growing it. A socket that refuses keeps the system's.
fn bound_send_buffer(stream: &TcpStream, size: usize) {
    use std::os::fd::AsRawFd as _;
    let size = libc::c_int::try_from(size).unwrap_or(libc::c_int::MAX);
    // SAFETY: the descriptor is the stream's own, open for the call, and the
    // value is a c_int of the length given.
    unsafe {
        libc::setsockopt(
            stream.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_SNDBUF,
            (&raw const size).cast(),
            std::mem::size_of::<libc::c_int>() as libc::socklen_t,
        );
    }
}

/// Upgrade `GET /ws` from the app's Origin; refuse anything else.
// The shape is tungstenite's handshake callback's, error and all.
#[allow(clippy::result_large_err)]
fn check(request: &Request, response: Response) -> Result<Response, ErrorResponse> {
    let refuse = |status: u16| {
        let mut r = ErrorResponse::new(None);
        *r.status_mut() = http::StatusCode::from_u16(status).expect("a status");
        r
    };
    if request.uri().path() != "/ws" {
        return Err(refuse(404));
    }
    let origin = request.headers().get("origin").and_then(|o| o.to_str().ok());
    if origin != Some(ORIGIN) {
        return Err(refuse(403));
    }
    Ok(response)
}

fn serve<T: From<Socket> + Send + 'static>(id: u64, stream: TcpStream, tx: Sender<T>) {
    bound_send_buffer(&stream, SEND_BUFFER);
    let Ok(mut refusal) = stream.try_clone() else { return };
    if stream.set_read_timeout(Some(HANDSHAKE)).is_err() {
        return;
    }
    let mut reading = match tungstenite::accept_hdr_with_config(stream, check, Some(config())) {
        Ok(ws) => ws,
        Err(tungstenite::HandshakeError::Failure(tungstenite::Error::Io(_))) => return,
        Err(_) => {
            // Not an upgrade at all (a plain GET): nothing here but /ws.
            let _ = refusal.write_all(b"HTTP/1.1 404 Not Found\r\ncontent-length: 0\r\n\r\n");
            return;
        }
    };
    // Upgraded: a device may be quiet as long as it likes. The loop ends one
    // that does not say who it is.
    let stream = reading.get_ref();
    if stream.set_read_timeout(None).is_err()
        || stream.set_write_timeout(Some(TAKES_WITHIN)).is_err()
    {
        return;
    }
    let (Ok(raw), Ok(ends)) = (stream.try_clone(), stream.try_clone()) else { return };
    let writing = WebSocket::from_raw_socket(raw, Role::Server, Some(config()));
    let outbox = Outbox::over(ends);
    {
        let outbox = outbox.clone();
        std::thread::spawn(move || outbox.write(writing));
    }
    if tx.send(Socket::Opened(id, outbox.clone()).into()).is_err() {
        return;
    }
    let (mut window, mut count) = (Instant::now(), 0u32);
    loop {
        let text = match reading.read() {
            Ok(Message::Text(text)) => text.as_str().to_string(),
            Ok(Message::Ping(_) | Message::Pong(_)) => continue,
            // Text only; a close, a binary message, an oversized one or a
            // broken socket ends it.
            _ => break,
        };
        if window.elapsed() >= Duration::from_secs(1) {
            (window, count) = (Instant::now(), 0);
        }
        count += 1;
        if count > PER_SECOND || tx.send(Socket::Message(id, text).into()).is_err() {
            break;
        }
    }
    outbox.close();
    let _ = tx.send(Socket::Closed(id).into());
}

#[derive(Default)]
struct Queue {
    items: VecDeque<String>,
    /// Close once what is queued is written.
    finishing: bool,
    closed: bool,
}

/// What waits to be written to one device. Pushing never blocks.
#[derive(Clone)]
pub struct Outbox(Arc<Shared>);

struct Shared {
    queue: Mutex<Queue>,
    ready: Condvar,
    /// The connection, to end it under a write that waits.
    stream: TcpStream,
}

impl Outbox {
    fn over(stream: TcpStream) -> Self {
        Outbox(Arc::new(Shared { queue: Mutex::default(), ready: Condvar::new(), stream }))
    }

    /// A message the device must have: queued, unless the device has stopped
    /// reading altogether, which closes it.
    pub fn send(&self, text: String) {
        let mut q = self.0.queue.lock().expect("outbox");
        if q.items.len() >= 2 * QUEUE {
            drop(q);
            return self.close();
        }
        q.items.push_back(text);
        self.0.ready.notify_one();
    }

    /// How many messages wait to be written.
    pub fn queued(&self) -> usize {
        self.0.queue.lock().expect("outbox").items.len()
    }

    /// Close the connection once what is queued has been written: a refusal,
    /// then the end.
    pub fn finish(&self) {
        self.0.queue.lock().expect("outbox").finishing = true;
        self.0.ready.notify_one();
    }

    /// Close the connection at once: what is queued is dropped, and a write
    /// that waits for the device ends with it.
    pub fn close(&self) {
        self.0.queue.lock().expect("outbox").closed = true;
        self.0.ready.notify_one();
        AsShutdown::shutdown(&self.0.stream);
    }

    /// The writer thread: one message at a time, until closed.
    fn write<S>(self, mut ws: WebSocket<S>)
    where
        S: std::io::Read + Write + AsShutdown,
    {
        let Shared { queue, ready, .. } = &*self.0;
        loop {
            let text = {
                let mut q = queue.lock().expect("outbox");
                while q.items.is_empty() && !q.closed && !q.finishing {
                    q = ready.wait(q).expect("outbox");
                }
                if q.closed || (q.finishing && q.items.is_empty()) {
                    break;
                }
                q.items.pop_front().expect("an item")
            };
            if ws.send(Message::text(text)).is_err() {
                break;
            }
        }
        queue.lock().expect("outbox").closed = true;
        let _ = ws.close(None);
        let _ = ws.flush();
        ws.get_ref().shutdown();
    }
}

/// Ending a connection for both of its threads.
pub trait AsShutdown {
    fn shutdown(&self);
}

impl AsShutdown for TcpStream {
    fn shutdown(&self) {
        let _ = TcpStream::shutdown(self, std::net::Shutdown::Both);
    }
}
