//! A recording HTTP server standing in for GitHub, Fab7's account service
//! and push services: each request is kept, and answered from the routes a
//! test gives, in order, the last answer repeating.

#![allow(dead_code)]

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone)]
pub(crate) struct Seen {
    pub method: String,
    pub path: String,
    pub headers: HashMap<String, String>,
    pub body: Vec<u8>,
}

impl Seen {
    pub(crate) fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }
}

type Routes = Arc<Mutex<HashMap<String, Vec<(u16, Vec<u8>)>>>>;

pub(crate) struct Fake {
    pub url: String,
    pub seen: Arc<Mutex<Vec<Seen>>>,
    routes: Routes,
}

impl Fake {
    pub(crate) fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
        let seen: Arc<Mutex<Vec<Seen>>> = Arc::default();
        let routes: Routes = Arc::default();
        let (s, r) = (seen.clone(), routes.clone());
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let (s, r) = (s.clone(), r.clone());
                std::thread::spawn(move || {
                    let mut reader = BufReader::new(stream.try_clone().unwrap());
                    let mut line = String::new();
                    if reader.read_line(&mut line).unwrap_or(0) == 0 {
                        return;
                    }
                    let mut parts = line.split_whitespace();
                    let method = parts.next().unwrap_or("").to_string();
                    let path = parts.next().unwrap_or("").to_string();
                    let mut headers = HashMap::new();
                    loop {
                        let mut h = String::new();
                        reader.read_line(&mut h).unwrap();
                        let h = h.trim_end();
                        if h.is_empty() {
                            break;
                        }
                        if let Some((k, v)) = h.split_once(':') {
                            headers.insert(k.trim().to_lowercase(), v.trim().to_string());
                        }
                    }
                    let length =
                        headers.get("content-length").and_then(|l| l.parse().ok()).unwrap_or(0);
                    let mut body = vec![0; length];
                    reader.read_exact(&mut body).unwrap();
                    let key = format!("{method} {path}");
                    let (status, answer) = {
                        let mut routes = r.lock().unwrap();
                        match routes.get_mut(&key) {
                            Some(list) if list.len() > 1 => list.remove(0),
                            Some(list) if !list.is_empty() => list[0].clone(),
                            _ => (404, b"{\"code\":\"not_found\"}".to_vec()),
                        }
                    };
                    s.lock().unwrap().push(Seen { method, path, headers, body });
                    let mut out = stream;
                    let _ = write!(
                        out,
                        "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                        answer.len()
                    );
                    let _ = out.write_all(&answer);
                });
            }
        });
        Fake { url, seen, routes }
    }

    /// Answer `method path` with these, in turn; the last repeats.
    pub(crate) fn route(&self, method: &str, path: &str, answers: &[(u16, &str)]) {
        let list = answers.iter().map(|(s, a)| (*s, a.as_bytes().to_vec())).collect();
        self.routes.lock().unwrap().insert(format!("{method} {path}"), list);
    }

    /// Answer `method path` with these bytes, always.
    pub(crate) fn route_bytes(&self, method: &str, path: &str, status: u16, body: Vec<u8>) {
        self.routes.lock().unwrap().insert(format!("{method} {path}"), vec![(status, body)]);
    }

    pub(crate) fn requests(&self, method: &str, path: &str) -> Vec<Seen> {
        self.seen
            .lock()
            .unwrap()
            .iter()
            .filter(|s| s.method == method && s.path == path)
            .cloned()
            .collect()
    }
}

// --- a whole weft remote, against a real daemon ---------------------------

use std::net::TcpStream;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use base64ct::{Base64UrlUnpadded, Encoding};
use ed25519_dalek::{Signer, SigningKey};
use serde_json::{Value, json};
use tungstenite::WebSocket;
use tungstenite::client::IntoClientRequest;
use weft_proto::{Call, Event, Line, Lines, PROTOCOL};

/// Fab7's key, in a test.
pub(crate) fn fab7() -> SigningKey {
    SigningKey::from_bytes(&[7; 32])
}

/// An assertion as the account service signs it.
pub(crate) fn assertion(key: &SigningKey, fields: Value) -> String {
    let payload = Base64UrlUnpadded::encode_string(fields.to_string().as_bytes());
    let signature = key.sign(payload.as_bytes());
    format!("{payload}.{}", Base64UrlUnpadded::encode_string(&signature.to_bytes()))
}

pub(crate) fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64
}

/// A good assertion for this harness's machine and owner.
pub(crate) fn good(device: &str) -> String {
    assertion(
        &fab7(),
        json!({"iss": "fab7", "sub": 42, "login": "octo", "machine": "m_1", "device": device,
               "exp": now() + 60}),
    )
}

pub(crate) struct Harness {
    pub dir: PathBuf,
    pub socket: PathBuf,
    pub port: u16,
    /// A client (on) the daemon, hearing the remote view.
    pub app: App,
    /// What a test adds to what the daemon tells weft remote, when it
    /// reaches the daemon through [`Harness::proxied`].
    pub said: Said,
}

/// Each connection weft remote has on the daemon, toward weft remote, and
/// the calls the daemon is not to hear, each with what it seems to answer.
#[derive(Clone, Default)]
pub(crate) struct Said {
    toward: Arc<Mutex<Vec<Arc<Mutex<UnixStream>>>>>,
    instead: Arc<Mutex<HashMap<String, Refused>>>,
}

/// The events a refusal comes after, its code and its message.
type Refused = (Vec<Event>, String, String);

impl Said {
    /// A job's call that stands for the call a refusal answers: the proxy
    /// puts that call's id in its place.
    pub(crate) const THIS_CALL: u64 = u64::MAX;

    /// An event, to each of weft remote's clients, as if the daemon sent it.
    pub(crate) fn event(&self, event: Event) {
        let line = Line::Event(event).encode();
        for toward in self.toward.lock().unwrap().iter() {
            let _ = toward.lock().unwrap().write_all(&line);
        }
    }

    /// The next call of `method` never reaches the daemon: these events and
    /// then its refusal come back instead, as if the daemon said them.
    pub(crate) fn refuse(&self, method: &str, before: Vec<Event>, code: &str, message: &str) {
        let refused = (before, code.to_string(), message.to_string());
        self.instead.lock().unwrap().insert(method.to_string(), refused);
    }
}

/// A socket in front of the daemon's that passes everything through, the
/// daemon's side a whole line at a time, so a line a test adds never splits
/// one of the daemon's.
fn proxy(daemon: PathBuf) -> (PathBuf, Said) {
    use std::net::Shutdown;
    let front = weft_proto::private_socket("wr-front");
    let listener = std::os::unix::net::UnixListener::bind(&front).unwrap();
    let said = Said::default();
    let clients = said.clone();
    std::thread::spawn(move || {
        for conn in listener.incoming() {
            let Ok(conn) = conn else { return };
            let Ok(back) = UnixStream::connect(&daemon) else { continue };
            let (from, mut to) = (conn.try_clone().unwrap(), back.try_clone().unwrap());
            let toward = Arc::new(Mutex::new(conn));
            clients.toward.lock().unwrap().push(toward.clone());
            let (instead, answering) = (clients.instead.clone(), toward.clone());
            std::thread::spawn(move || {
                let mut lines = BufReader::new(from);
                let mut line = Vec::new();
                while lines.read_until(b'\n', &mut line).is_ok_and(|n| n > 0) {
                    let call: Value = serde_json::from_slice(&line).unwrap_or_default();
                    let method = call["method"].as_str().unwrap_or("");
                    let refused = instead.lock().unwrap().remove(method);
                    if let Some((before, code, message)) = refused {
                        let id = call["id"].as_u64().unwrap();
                        let mut answer = answering.lock().unwrap();
                        for mut event in before {
                            if let Event::Progress { job } = &mut event
                                && job.call == Some(Said::THIS_CALL)
                            {
                                job.call = Some(id);
                            }
                            let _ = answer.write_all(&Line::Event(event).encode());
                        }
                        let _ = answer.write_all(&Line::Error { id, code, message }.encode());
                    } else if to.write_all(&line).is_err() {
                        break;
                    }
                    line.clear();
                }
                let _ = to.shutdown(Shutdown::Write);
            });
            std::thread::spawn(move || {
                let mut lines = BufReader::new(back);
                let mut line = Vec::new();
                while lines.read_until(b'\n', &mut line).is_ok_and(|n| n > 0) {
                    if toward.lock().unwrap().write_all(&line).is_err() {
                        break;
                    }
                    line.clear();
                }
                let _ = toward.lock().unwrap().shutdown(Shutdown::Both);
            });
        }
    });
    (front, said)
}

pub(crate) struct App {
    out: UnixStream,
    lines: Lines<UnixStream>,
    next: u64,
    pub view: Value,
}

impl App {
    fn connect(socket: &Path) -> Self {
        let out = UnixStream::connect(socket).unwrap();
        let lines = Lines::new(out.try_clone().unwrap());
        let mut t = App { out, lines, next: 1, view: Value::Null };
        t.call(Call::Hello { client: "weft-desktop/test".into(), protocol: PROTOCOL });
        t
    }

    pub(crate) fn call(&mut self, call: Call) {
        use std::io::Write;
        let id = self.next;
        self.next += 1;
        self.out.write_all(&Line::Call { id, call }.encode()).unwrap();
    }

    /// Send a call and wait for its result, skipping everything else.
    #[allow(dead_code)]
    pub(crate) fn ask(&mut self, call: Call) -> Value {
        let id = self.next;
        self.call(call);
        let deadline = Instant::now() + Duration::from_secs(5);
        self.out.set_read_timeout(Some(Duration::from_millis(100))).unwrap();
        while Instant::now() < deadline {
            match self.lines.next() {
                Ok(Some(Line::Result { id: got, result })) if got == id => return result,
                Ok(Some(Line::Error { id: got, code, .. })) if got == id => {
                    return json!({"error": code});
                }
                _ => continue,
            }
        }
        panic!("no answer to call {id}");
    }

    /// An act for weft remote, as the app sends it.
    pub(crate) fn act(&mut self, act: Value) {
        self.call(Call::Remote { act });
    }

    /// Views until one is picked, keeping each as `view`.
    pub(crate) fn wait_view(&mut self, mut pick: impl FnMut(&Value) -> bool) -> Value {
        // A new address reaches the service once its name servers answer it, here at once.
        let deadline = Instant::now() + Duration::from_secs(10);
        self.out.set_read_timeout(Some(Duration::from_millis(100))).unwrap();
        while Instant::now() < deadline {
            if let Ok(Some(Line::Event(Event::Remote { view }))) = self.lines.next() {
                self.view = view;
                if pick(&self.view) {
                    return self.view.clone();
                }
            }
        }
        panic!("no such view; the last was {}", self.view);
    }

    /// Every view that arrives within `within`.
    pub(crate) fn views(&mut self, within: Duration) -> Vec<Value> {
        let deadline = Instant::now() + within;
        let mut out = Vec::new();
        self.out.set_read_timeout(Some(Duration::from_millis(50))).unwrap();
        while Instant::now() < deadline {
            if let Ok(Some(Line::Event(Event::Remote { view }))) = self.lines.next() {
                out.push(view);
            }
        }
        out
    }
}

/// The tunnel adapter, as fab7 ships Cloudflare Tunnel's.
pub(crate) const ADAPTER: &str = "kind = \"tunnel\"\ntitle = \"Cloudflare Tunnel\"\nprogram = \"cloudflared\"\nrun = [\"tunnel\", \"--no-autoupdate\", \"--url\", \"http://127.0.0.1:{port}\"]\naddress = \".trycloudflare.com\"\nnote = \"traffic is decrypted at Cloudflare's edge\"\nguide = \"https://guides.example/cloudflared.md\"\n";

/// Where the test adapter's guide is.
pub(crate) const GUIDE: &str = "https://guides.example/cloudflared.md";

pub(crate) const CLOUDFLARED: &str = "#!/bin/sh\necho \"$*\" > \"$0.args\"\necho '|  https://test-tunnel.trycloudflare.com  |' >&2\nexec sleep 600\n";

impl Harness {
    /// A daemon, and weft remote beside it, joined to the account as
    /// machine `m_1` of GitHub user 42 (octo).
    pub(crate) fn start(name: &str) -> Self {
        Self::with(name, |_| {})
    }

    /// The same, after `prepare` has had the Weft folder.
    pub(crate) fn with(name: &str, prepare: impl FnOnce(&Path)) -> Self {
        Self::until(name, prepare, "on")
    }

    /// The same, until the view's state is `state`.
    pub(crate) fn until(name: &str, prepare: impl FnOnce(&Path), state: &str) -> Self {
        Self::until_at(name, prepare, state, "http://127.0.0.1:9", "http://127.0.0.1:9")
    }

    /// The same, with Fab7's account service and GitHub's sign-in at
    /// `service` and `login`.
    pub(crate) fn until_at(
        name: &str,
        prepare: impl FnOnce(&Path),
        state: &str,
        service: &str,
        login: &str,
    ) -> Self {
        Self::build(
            name,
            prepare,
            state,
            (service, login),
            (false, weftd::outside::machine_in_a_test(None)),
        )
    }

    /// The same as [`Harness::with`], where speech is read by `reads`.
    pub(crate) fn that_reads(name: &str, reads: Arc<dyn weftd::voice::Reads>) -> Self {
        let here = |dir: &Path| {
            with_agent(dir);
            std::fs::write(dir.join("voice/vi.tzf"), "").unwrap();
        };
        let none = "http://127.0.0.1:9";
        let world = weftd::outside::machine_in_a_test(Some(reads));
        Self::build(name, here, "on", (none, none), (false, world))
    }

    /// A daemon and weft remote, as [`Harness::start`], with weft remote
    /// reaching the daemon through a socket a test can add events to.
    /// The agent of [`Harness::session`] is set up in it.
    pub(crate) fn proxied(name: &str) -> Self {
        let none = "http://127.0.0.1:9";
        Self::build(
            name,
            with_agent,
            "on",
            (none, none),
            (true, weftd::outside::machine_in_a_test(None)),
        )
    }

    fn build(
        name: &str,
        prepare: impl FnOnce(&Path),
        state: &str,
        (service, login): (&str, &str),
        (proxied, world): (bool, weftd::outside::Shared),
    ) -> Self {
        let dir = std::env::temp_dir().join(format!("wr-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("remote")).unwrap();
        let program = dir.join("cloudflared");
        std::fs::write(&program, CLOUDFLARED).unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::write(
            dir.join("config.toml"),
            format!(
                "[remote]\nenabled = true\ntunnel = \"cloudflared\"\nprogram = \"{}\"\n",
                program.display()
            ),
        )
        .unwrap();
        std::fs::create_dir_all(dir.join("tools")).unwrap();
        std::fs::write(dir.join("tools/cloudflared.toml"), ADAPTER).unwrap();
        weft_remote::store::Machine {
            id: "m_1".into(),
            name: "studio".into(),
            github_id: 42,
            login: "octo".into(),
            token: "mt".into(),
        }
        .save(&dir.join("remote"))
        .unwrap();
        // The first language of Voice came before.
        std::fs::create_dir_all(dir.join("voice")).unwrap();
        std::fs::write(dir.join("voice/given"), "").unwrap();
        prepare(&dir);

        let socket = weft_proto::private_socket("wr");
        let (listening, config) = (socket.clone(), dir.join("config.toml"));
        std::thread::spawn(move || {
            let _ = weftd::server::Session::serve_in(&listening, &config, None, world);
        });
        let deadline = Instant::now() + Duration::from_secs(5);
        while !weft_proto::is_live(&socket) {
            assert!(Instant::now() < deadline, "no daemon");
            std::thread::sleep(Duration::from_millis(20));
        }
        let mut app = App::connect(&socket);
        let (front, said) =
            if proxied { proxy(socket.clone()) } else { (socket.clone(), Said::default()) };
        let settings = weft_remote::run::Settings {
            weft: dir.clone(),
            socket: front,
            account: weft_remote::account::Account::at(service, login),
            key: fab7().verifying_key(),
            // The test tunnel's name is no real one: its name servers answer it.
            names: |address| match address.contains("late-") {
                true => weft_remote::names::Lookup::NotYet,
                false => weft_remote::names::Lookup::Found,
            },
        };
        std::thread::spawn(move || weft_remote::run::serve(settings).unwrap());
        app.wait_view(|v| v["state"] == state);
        if state != "on" {
            return Harness { dir, socket, port: 0, app, said };
        }
        // Read until the file holds the port: it can be seen before it is written whole.
        let port = loop {
            let args = std::fs::read_to_string(dir.join("cloudflared.args")).unwrap_or_default();
            if let Some(Ok(port)) = args.trim().rsplit(':').next().map(str::parse) {
                break port;
            }
            assert!(Instant::now() < deadline, "cloudflared never started");
            std::thread::sleep(Duration::from_millis(20));
        };
        Harness { dir, socket, port, app, said }
    }

    pub(crate) fn device(&self) -> Device {
        Device::connect(self.port)
    }

    /// A device the person allowed, said hello and was welcomed.
    pub(crate) fn allowed(&mut self, id: &str) -> (Device, Value) {
        let mut d = self.device();
        d.send(
            json!({"type": "pair", "v": weft_remote::run::VERSION, "device": id, "name": "iPhone", "assertion": good(id)}),
        );
        assert_eq!(d.next()["type"], "asking");
        self.app.wait_view(|v| v["asking"]["device"] == id);
        self.app.act(json!({"act": "allow", "device": id, "yes": true}));
        let paired = d.next();
        assert_eq!(paired["type"], "paired", "{paired}");
        let token = paired["token"].as_str().unwrap().to_string();
        d.send(
            json!({"type": "hello", "v": weft_remote::run::VERSION, "device": id, "token": token}),
        );
        let welcome = d.next();
        assert_eq!(welcome["type"], "welcome", "{welcome}");
        d.welcomed = welcome["agents"].as_array().cloned();
        d.token = token;
        (d, welcome)
    }

    /// A device allowed before, connecting again: welcomed.
    pub(crate) fn again(&self, id: &str, token: &str) -> (Device, Value) {
        let mut d = self.device();
        d.send(
            json!({"type": "hello", "v": weft_remote::run::VERSION, "device": id, "token": token}),
        );
        let welcome = d.next();
        assert_eq!(welcome["type"], "welcome", "{welcome}");
        d.welcomed = welcome["agents"].as_array().cloned();
        d.token = token.to_string();
        (d, welcome)
    }
}

impl Drop for Harness {
    fn drop(&mut self) {
        let mut stop = App::connect(&self.socket);
        stop.call(Call::Shutdown);
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

pub(crate) struct Device {
    pub ws: WebSocket<TcpStream>,
    /// The agents its welcome listed, until `agents` has taken them: an
    /// agent that started before the welcome sends no `agents` after it.
    welcomed: Option<Vec<Value>>,
    /// The token it was allowed with, once it was.
    pub token: String,
}

impl Device {
    pub(crate) fn connect(port: u16) -> Self {
        let mut request = format!("ws://127.0.0.1:{port}/ws").into_client_request().unwrap();
        request.headers_mut().insert("origin", weft_remote::socket::ORIGIN.parse().unwrap());
        let stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let (ws, _) = tungstenite::client(request, stream).unwrap();
        Device { ws, welcomed: None, token: String::new() }
    }

    pub(crate) fn send(&mut self, message: Value) {
        self.send_text(message.to_string());
    }

    pub(crate) fn send_text(&mut self, text: String) {
        self.ws.send(tungstenite::Message::text(text)).unwrap();
    }

    /// The next message, or panic within five seconds. A read a signal
    /// interrupted is read again: something in this process may catch one.
    pub(crate) fn next(&mut self) -> Value {
        loop {
            match self.ws.read() {
                Ok(tungstenite::Message::Text(t)) => {
                    return serde_json::from_str(t.as_str()).unwrap();
                }
                Err(tungstenite::Error::Io(e)) if e.kind() == std::io::ErrorKind::Interrupted => {}
                other => panic!("expected a message, got {other:?}"),
            }
        }
    }

    /// The next message of this type, skipping others.
    pub(crate) fn next_of(&mut self, kind: &str) -> Value {
        loop {
            let m = self.next();
            if m["type"] == kind {
                return m;
            }
        }
    }

    /// Whether the socket is closed (after any messages still on their way).
    pub(crate) fn closed_within(&mut self, within: Duration) -> bool {
        self.ws.get_mut().set_read_timeout(Some(within)).unwrap();
        let deadline = Instant::now() + within;
        loop {
            match self.ws.read() {
                Ok(tungstenite::Message::Close(_)) | Err(_) if Instant::now() <= deadline => {
                    return true;
                }
                Ok(_) => continue,
                Err(_) => return false,
            }
        }
    }
}

/// The agent of [`Harness::session`]: it asks before a prompt that says
/// `ask`, and answers `hi` to any other. Its session is named for the folder
/// it works in.
const SCRIPT: &str = r#"#!/bin/sh
sid=$(basename "$PWD")
while read -r line; do
  id=$(echo "$line" | sed 's/.*"id":\([0-9]*\).*/\1/')
  case "$line" in
    *'"initialize"'*) echo "{\"id\":$id,\"result\":{\"agentCapabilities\":{}}}" ;;
    *'"session/new"'*) echo "{\"id\":$id,\"result\":{\"sessionId\":\"$sid\"}}" ;;
    *ask*) prompt=$id
      printf '{"id":"q1","method":"session/request_permission","params":{"sessionId":"%s","toolCall":{"title":"rm","rawInput":{"command":"rm it"}},"options":[{"optionId":"y","kind":"allow_once"},{"optionId":"n","kind":"reject_once"}]}}\n' "$sid" ;;
    *'"q1"'*) echo "{\"id\":$prompt,\"result\":{\"stopReason\":\"end_turn\"}}" ;;
    *'"session/prompt"'*) echo "{\"id\":$id,\"result\":{\"stopReason\":\"end_turn\"}}" ;;
  esac
done
"#;

/// The harness file of that agent in this Weft folder, `app`, asking trust
/// for no folder.
pub(crate) fn with_agent(dir: &Path) {
    let home = dir.join("app-home");
    std::fs::create_dir_all(&home).unwrap();
    std::fs::create_dir_all(dir.join("harnesses")).unwrap();
    std::fs::write(home.join("app.sh"), SCRIPT).unwrap();
    let mut table: toml::Table = weft_core::harness::fixture::text("grok").parse().unwrap();
    table.insert("program".into(), "/bin/sh".into());
    let config = table["config"].as_table_mut().unwrap();
    config.remove("env");
    config.insert("default".into(), home.to_string_lossy().into_owned().into());
    let script = home.join("app.sh").to_string_lossy().into_owned();
    table.insert("args".into(), vec![script].into());
    let headless = table["headless"].as_table_mut().unwrap();
    headless.insert("command".into(), vec!["headless".to_string()].into());
    headless.remove("replay");
    let record: toml::Table = weft_core::harness::fixture::RECORD.parse().unwrap();
    table.insert("conversation".into(), record.into());
    std::fs::write(dir.join("harnesses/app.toml"), toml::to_string(&table).unwrap()).unwrap();
    std::fs::write(home.join("config.toml"), "[folder_trust]\nenabled = false\n").unwrap();
}

/// A client that opened a project and started an agent in it: its client,
/// and the project's folder.
pub(crate) struct Shell {
    pub app: App,
    pub project: PathBuf,
}

impl Harness {
    /// A project with an agent in it that has no terminal: a script that
    /// speaks its app's protocol. The harness was made [`with_agent`].
    pub(crate) fn session(&self, name: &str) -> Shell {
        let project = self.dir.join(name);
        std::fs::create_dir_all(&project).unwrap();
        let mut app = App::connect(&self.socket);
        let path = project.to_string_lossy().into_owned();
        app.ask(Call::Open { path, rows: 24, cols: 80, raw: false });
        let started = app.ask(Call::StartSession {
            harness: "app".into(),
            session: None,
            folder: None,
            account: None,
        });
        assert!(started["pane"].is_number(), "{started}");
        Shell { app, project }
    }
}

impl Device {
    /// The agents list once it holds `n` rows.
    pub(crate) fn agents(&mut self, n: usize) -> Vec<Value> {
        if let Some(a) = self.welcomed.take().filter(|a| a.len() == n) {
            return a;
        }
        loop {
            let m = self.next();
            if m["type"] == "agents" && m["agents"].as_array().is_some_and(|a| a.len() == n) {
                return m["agents"].as_array().unwrap().clone();
            }
        }
    }

    /// The answer to `req`: `ok` or `error`, skipping everything else.
    pub(crate) fn answer(&mut self, req: i64) -> Value {
        loop {
            let m = self.next();
            if (m["type"] == "ok" || m["type"] == "error") && m["req"] == req {
                return m;
            }
        }
    }
}
