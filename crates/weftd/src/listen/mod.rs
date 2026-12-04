//! Listening to a harness's own event stream: connect to
//! the Unix socket its harness file names, send the table's hello, and hand
//! on each session and state a message gives. The only other thing sent is
//! the table's `stop`, on a connection of its own, for a pane Weft closed.
//!
//! What a harness's stream says is data (its harness file's `[listen]`); how
//! the stream is framed is a transport, an adapter of its own in this folder.
//! A new transport is one file here, one `Transport` variant in weft-core
//! and one arm in [`open`]; nothing here knows a harness.

mod lines;
mod websocket;

use std::os::unix::net::UnixStream;
use std::path::Path;

use weft_core::listen::{Listen, Transport};

/// One transport: how a stream's messages are framed on its connection.
trait Framed {
    fn send(&mut self, message: &str) -> std::io::Result<()>;
    /// The next message, or none once the server closed the stream.
    fn next(&mut self) -> std::io::Result<Option<String>>;
}

/// The transport a harness file names, over a connected socket.
fn open(transport: Transport, stream: UnixStream) -> std::io::Result<Box<dyn Framed>> {
    Ok(match transport {
        Transport::Websocket => Box::new(websocket::Websocket::open(stream)?),
        Transport::Lines => Box::new(lines::Lines::open(stream)?),
    })
}

/// Read the stream at `socket` until its server closes it, calling `heard`
/// with what each message said. An error is how it ended.
pub fn run(
    socket: &Path,
    listen: &Listen,
    mut heard: impl FnMut(weft_core::listen::Heard),
) -> std::io::Result<()> {
    let mut stream = open(listen.transport, UnixStream::connect(socket)?)?;
    let mut message = |text: &str| {
        let v: serde_json::Value = serde_json::from_str(text).ok()?;
        if let Some(said) = listen.heard(&v) {
            heard(said);
        }
        Some(v)
    };
    // A request in the hello (it has an id) is answered before the next is
    // sent: a server may take a message sent before it answers for nothing,
    // and then say nothing more. An error in answer opens no stream.
    for hello in &listen.hello {
        let Some(answer) = send(&mut stream, hello, &mut message)? else { return Ok(()) };
        refused(hello, &answer)?;
    }
    while let Some(text) = stream.next()? {
        message(&text);
    }
    Ok(())
}

/// Send `request` and, when it has an id, read until its answer: the answer,
/// or `{}` for a message that asks none. None once the server closed the
/// stream.
fn send(
    stream: &mut Box<dyn Framed>,
    request: &serde_json::Value,
    mut message: impl FnMut(&str) -> Option<serde_json::Value>,
) -> std::io::Result<Option<serde_json::Value>> {
    stream.send(&request.to_string())?;
    let Some(id) = request.get("id") else { return Ok(Some(serde_json::json!({}))) };
    loop {
        let Some(text) = stream.next()? else { return Ok(None) };
        let Some(v) = message(&text) else { continue };
        if v.get("id") == Some(id) {
            return Ok(Some(v));
        }
    }
}

/// An error when `answer` refused `request`.
fn refused(request: &serde_json::Value, answer: &serde_json::Value) -> std::io::Result<()> {
    match answer.get("error") {
        Some(e) => {
            let method = request.get("method").unwrap_or(&serde_json::Value::Null);
            Err(std::io::Error::other(format!("{method} was refused: {e}")))
        }
        None => Ok(()),
    }
}

/// End `session`'s turn on the server at `socket`, as the table's `stop`
/// says, on a connection of its own: each request filled from the answer to
/// the one before it. One refused does not keep the next from being sent; a
/// server that does not answer within `wait` is left. The error names what
/// was refused.
pub fn stop(
    socket: &Path,
    listen: &Listen,
    session: &str,
    wait: std::time::Duration,
) -> std::io::Result<()> {
    if listen.stop.is_empty() {
        return Ok(());
    }
    let connected = UnixStream::connect(socket)?;
    connected.set_read_timeout(Some(wait))?;
    connected.set_write_timeout(Some(wait))?;
    let mut stream = open(listen.transport, connected)?;
    let parse = |text: &str| serde_json::from_str(text).ok();
    let hello = if listen.stop_hello.is_empty() { &listen.hello } else { &listen.stop_hello };
    for hello in hello {
        let Some(answer) = send(&mut stream, hello, parse)? else { return Ok(()) };
        refused(hello, &answer)?;
    }
    let (mut answer, mut said) = (None, Vec::new());
    for at in 0..listen.stop.len() {
        let request = listen.stop_request(at, session, answer.as_ref());
        answer = None;
        let Some(request) = request else { continue };
        let Some(v) = send(&mut stream, &request, parse)? else { break };
        if let Err(e) = refused(&request, &v) {
            said.push(e.to_string());
        }
        answer = Some(v);
    }
    match said.is_empty() {
        true => Ok(()),
        false => Err(std::io::Error::other(said.join("; "))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::net::UnixListener;
    use std::sync::mpsc;

    fn listen(transport: &str) -> Listen {
        Listen::of(&serde_json::json!({
            "socket": "s", "transport": transport, "session": "params.id",
            "hello": [{"method": "hi"}],
            "on": [{"method": "status", "when": {"params.type": "idle"}, "state": "turn_ended"},
                   {"method": "status", "when": {"params.type": "active"}, "state": "working"}],
        }))
        .unwrap()
    }

    const SAID: [&str; 3] = [
        r#"{"method":"status","params":{"id":"t1","type":"active"}}"#,
        r#"{"method":"other","params":{"id":"t1"}}"#,
        r#"{"method":"status","params":{"id":"t1","type":"idle"}}"#,
    ];

    /// A server that takes one client, hands back what it sent first, says
    /// `SAID` and closes.
    fn serve(
        transport: &'static str,
    ) -> (std::path::PathBuf, tempfile::TempDir, mpsc::Receiver<String>) {
        let dir = tempfile::tempdir().unwrap();
        let socket = dir.path().join("server.sock");
        let server = UnixListener::bind(&socket).unwrap();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let (stream, _) = server.accept().unwrap();
            if transport == "websocket" {
                let mut ws = tungstenite::accept(stream).unwrap();
                tx.send(ws.read().unwrap().into_text().unwrap().to_string()).unwrap();
                for s in SAID {
                    ws.send(tungstenite::Message::text(s)).unwrap();
                }
                ws.close(None).unwrap();
                while ws.read().is_ok() {}
            } else {
                let mut lines = BufReader::new(stream.try_clone().unwrap()).lines();
                tx.send(lines.next().unwrap().unwrap()).unwrap();
                let mut w = stream;
                for s in SAID {
                    writeln!(w, "{s}").unwrap();
                }
            }
        });
        (socket, dir, rx)
    }

    #[test]
    fn a_websocket_stream_is_greeted_and_read_until_it_closes() {
        let (socket, _dir, hello) = serve("websocket");
        let mut heard = Vec::new();
        run(&socket, &listen("websocket"), |h| heard.push((h.session, h.state)))
            .expect("closed cleanly");
        assert_eq!(hello.recv().unwrap(), r#"{"method":"hi"}"#);
        assert_eq!(heard, [("t1".into(), "working".into()), ("t1".into(), "turn_ended".into())]);
    }

    #[test]
    fn a_stream_of_lines_is_greeted_and_read_until_it_closes() {
        let (socket, _dir, hello) = serve("lines");
        let mut heard = Vec::new();
        run(&socket, &listen("lines"), |h| heard.push((h.session, h.state))).expect("closed");
        assert_eq!(hello.recv().unwrap(), r#"{"method":"hi"}"#);
        assert_eq!(heard, [("t1".into(), "working".into()), ("t1".into(), "turn_ended".into())]);
    }

    #[test]
    fn no_socket_is_no_stream() {
        let dir = tempfile::tempdir().unwrap();
        assert!(run(&dir.path().join("none.sock"), &listen("lines"), |_| {}).is_err());
    }

    /// A hello message that is a request (it has an id) is answered before
    /// the next is sent: a server that has not answered it yet may take the
    /// next for nothing, and then say nothing more.
    #[test]
    fn a_hello_request_is_answered_before_the_next_is_sent() {
        let dir = tempfile::tempdir().unwrap();
        let socket = dir.path().join("server.sock");
        let server = UnixListener::bind(&socket).unwrap();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let (stream, _) = server.accept().unwrap();
            stream.set_read_timeout(Some(std::time::Duration::from_secs(2))).unwrap();
            let mut lines = BufReader::new(stream.try_clone().unwrap());
            let mut first = String::new();
            lines.read_line(&mut first).unwrap();
            // Slow to answer: nothing more may arrive meanwhile.
            std::thread::sleep(std::time::Duration::from_millis(300));
            stream.set_nonblocking(true).unwrap();
            let mut early = String::new();
            let early = lines.read_line(&mut early).map(|n| n > 0).unwrap_or(false);
            stream.set_nonblocking(false).unwrap();
            let mut w = stream;
            writeln!(w, r#"{{"id":1,"result":{{}}}}"#).unwrap();
            let mut second = String::new();
            let _ = lines.read_line(&mut second);
            writeln!(w, "{}", SAID[0]).unwrap();
            tx.send((early, second.trim_end().to_string())).unwrap();
        });
        let l = Listen::of(&serde_json::json!({
            "socket": "s", "transport": "lines", "session": "params.id",
            "hello": [{"id": 1, "method": "hi"}, {"method": "ready"}],
            "on": [{"method": "status", "when": {"params.type": "active"}, "state": "working"}],
        }))
        .unwrap();
        let mut heard = Vec::new();
        let _ = run(&socket, &l, |h| heard.push((h.session, h.state)));
        let (early, second) = rx.recv().unwrap();
        assert!(!early, "the next hello went before the request was answered");
        assert_eq!(second, r#"{"method":"ready"}"#);
        assert_eq!(heard, [("t1".into(), "working".into())]);
    }

    /// A pane's stop: the hello, then each request filled from the answer
    /// before it, after its own hello; one with nothing to fill is not sent,
    /// and one refused keeps none after it from being sent.
    #[test]
    fn stop_sends_each_request_from_the_answer_before_it() {
        let dir = tempfile::tempdir().unwrap();
        let socket = dir.path().join("server.sock");
        let server = UnixListener::bind(&socket).unwrap();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let (stream, _) = server.accept().unwrap();
            let mut lines = BufReader::new(stream.try_clone().unwrap());
            let mut w = stream;
            let mut got = Vec::new();
            let mut line = String::new();
            while lines.read_line(&mut line).unwrap_or(0) > 0 {
                let v: serde_json::Value = serde_json::from_str(line.trim_end()).unwrap();
                line.clear();
                let answer = match v["method"].as_str() {
                    Some("turns") => serde_json::json!({"data": [{"id": "u7"}]}),
                    _ => serde_json::json!({}),
                };
                if let Some(id) = v.get("id") {
                    // Something else first: only the answer is waited for.
                    writeln!(w, r#"{{"method":"status","params":{{"id":"t1","type":"active"}}}}"#)
                        .unwrap();
                    let said = match v["method"].as_str() {
                        Some("clean") => serde_json::json!({"id": id, "error": {"message": "no"}}),
                        _ => serde_json::json!({"id": id, "result": answer}),
                    };
                    writeln!(w, "{said}").unwrap();
                }
                got.push(v);
            }
            tx.send(got).unwrap();
        });
        let l = Listen::of(&serde_json::json!({
            "socket": "s", "transport": "lines", "session": "params.id",
            "hello": [{"id": 1, "method": "hi"}], "on": [],
            "stop_hello": [{"id": 1, "method": "hi-stop"}],
            "stop": [{"id": 2, "method": "clean", "params": {"thread": "{session}"}},
                     {"id": 3, "method": "turns", "params": {"thread": "{session}"}},
                     {"id": 4, "method": "interrupt", "params": {"thread": "{session}", "turn": "{result.data.0.id}"}},
                     {"id": 5, "method": "never", "params": {"turn": "{result.data.0.id}"}},
                     {"id": 6, "method": "last", "params": {"thread": "{session}"}}],
        }))
        .unwrap();
        let ended = stop(&socket, &l, "t1", std::time::Duration::from_secs(2));
        assert!(ended.unwrap_err().to_string().contains("clean"), "what was refused is said");
        let got = rx.recv().unwrap();
        let methods: Vec<&str> = got.iter().filter_map(|v| v["method"].as_str()).collect();
        assert_eq!(methods, ["hi-stop", "clean", "turns", "interrupt", "last"]);
        assert_eq!(got[3]["params"], serde_json::json!({"thread": "t1", "turn": "u7"}));
    }

    /// A hello request answered with an error opens no stream.
    #[test]
    fn a_hello_refused_opens_no_stream() {
        let dir = tempfile::tempdir().unwrap();
        let socket = dir.path().join("server.sock");
        let server = UnixListener::bind(&socket).unwrap();
        std::thread::spawn(move || {
            let (stream, _) = server.accept().unwrap();
            let mut lines = BufReader::new(stream.try_clone().unwrap());
            let mut first = String::new();
            lines.read_line(&mut first).unwrap();
            let mut w = stream;
            writeln!(w, r#"{{"id":1,"error":{{"message":"no"}}}}"#).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(500));
        });
        let l = Listen::of(&serde_json::json!({
            "socket": "s", "transport": "lines", "session": "params.id",
            "hello": [{"id": 1, "method": "hi"}], "on": [],
        }))
        .unwrap();
        assert!(run(&socket, &l, |_| {}).is_err());
    }
}
