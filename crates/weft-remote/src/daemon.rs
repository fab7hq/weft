//! The daemon's socket, as `weft remote` uses it: one client per open
//! project, because a client watches one project, opened with `output:
//! "none"` so no raw bytes ever come this way (remote.md §5, D4). Each reads
//! on its own thread into the loop's channel, so nothing here waits on the
//! network and a slow device never slows the daemon.

use std::io::Write;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;

use serde_json::Value;
use weft_proto::{Call, Event, Line, Lines, PROTOCOL, SessionVerb};

/// What a project's client hears, for the loop. Each is moved once over a
/// channel and matched by its event, so it is not boxed.
#[derive(Debug)]
#[allow(clippy::large_enum_variant)]
pub enum Heard {
    Event(usize, Event),
    /// The answer to a call this client made: its result, or its error's
    /// code and sentence.
    Answer(usize, u64, Result<Value, (String, String)>),
    /// The daemon went away.
    Gone(usize),
}

/// One project, open on its own client.
pub struct Project {
    pub path: PathBuf,
    /// What `project.open` answered.
    pub opened: Value,
    out: UnixStream,
    next: u64,
}

/// The number the control client's events come with.
pub const CONTROL: usize = usize::MAX;

/// The size a project is opened at. A device never resizes by watching; it
/// says its own size before it types (remote.md §9).
const ROWS: u16 = 24;
const COLS: u16 = 80;

impl Project {
    /// Say hello as `weft-remote`, open `path` with no raw output, and read
    /// from then on into `tx`, as project number `at`.
    pub fn open<T: From<Heard> + Send + 'static>(
        socket: &Path,
        path: &Path,
        at: usize,
        tx: Sender<T>,
    ) -> anyhow::Result<Self> {
        Self::connect(socket, Some(path), at, tx)
    }

    /// The client that watches no project: it publishes the remote view and
    /// hears the acts for it and presence. Numbered [`CONTROL`].
    pub fn control<T: From<Heard> + Send + 'static>(
        socket: &Path,
        tx: Sender<T>,
    ) -> anyhow::Result<Self> {
        Self::connect(socket, None, CONTROL, tx)
    }

    fn connect<T: From<Heard> + Send + 'static>(
        socket: &Path,
        path: Option<&Path>,
        at: usize,
        tx: Sender<T>,
    ) -> anyhow::Result<Self> {
        let out = UnixStream::connect(socket)?;
        let mut lines = Lines::new(out.try_clone()?);
        let mut project = Project {
            path: path.map(Path::to_path_buf).unwrap_or_default(),
            opened: Value::Null,
            out,
            next: 1,
        };
        let mut calls = vec![Call::Hello { client: client_name(), protocol: PROTOCOL }];
        if let Some(path) = path {
            let path = path.to_string_lossy().into_owned();
            calls.push(Call::Open { path, rows: ROWS, cols: COLS, raw: false });
        }
        for call in calls {
            let id = project.call(call)?;
            project.opened = loop {
                match lines.next()? {
                    Some(Line::Result { id: got, result }) if got == id => break result,
                    Some(Line::Error { id: got, code, message }) if got == id => {
                        anyhow::bail!("{code}: {message}")
                    }
                    Some(_) => continue,
                    None => anyhow::bail!("the daemon closed the socket"),
                }
            };
        }
        std::thread::spawn(move || {
            while let Ok(Some(line)) = lines.next() {
                let heard = match line {
                    Line::Event(e) => Heard::Event(at, e),
                    Line::Result { id, result } => Heard::Answer(at, id, Ok(result)),
                    Line::Error { id, code, message } => {
                        Heard::Answer(at, id, Err((code, message)))
                    }
                    Line::Call { .. } => continue,
                };
                if tx.send(heard.into()).is_err() {
                    return;
                }
            }
            let _ = tx.send(Heard::Gone(at).into());
        });
        Ok(project)
    }

    /// Send a call; its answer comes back through the channel with this id.
    /// A call `weft remote` may not make is refused here, before the socket
    /// (remote.md §4).
    pub fn call(&mut self, call: Call) -> std::io::Result<u64> {
        if !allowed(&call) {
            return Err(std::io::Error::new(std::io::ErrorKind::PermissionDenied, "not allowed"));
        }
        let id = self.next;
        self.next += 1;
        self.out.write_all(&Line::Call { id, call }.encode())?;
        self.out.flush()?;
        Ok(id)
    }
}

/// The calls `weft remote` may make (remote.md §4), and its own handshake
/// and view; `session.start` as the daemon's harness file starts it;
/// `project.dismiss` and `project.close`, which the person confirms. Never `agent.close`, `stage`, `setup`,
/// `project.turbo`, `shutdown`, `update` or `service.login`. The machine's settings, read
/// and changed as the desktop does (weft-after-desktop ADR-0003 D6).
pub fn allowed(call: &Call) -> bool {
    match call {
        Call::Hello { .. } | Call::RemoteView { .. } => true,
        Call::Once { call, .. } => allowed(call),
        Call::Became { .. } => true,
        Call::Open { raw, .. } => !raw,
        // What the person asks of an agent with none, but not its app's own
        // terminal, which is the machine's.
        Call::Session { verb, .. } => {
            !matches!(verb, SessionVerb::Terminal { .. } | SessionVerb::Back)
        }
        Call::EvalOpen { .. } => true,
        Call::Available => true,
        // Every setting but which program runs, for a harness or the tunnel:
        // that is set on the machine only (weft-after-desktop ADR-0003 D6).
        // Settings are the machine's: a project has none.
        Call::ConfigGet | Call::ConfigRetire => true,
        // Notifications the person opened or cleared there.
        Call::PutAway { .. } => true,
        // What the person says there, and the languages and the service that
        // read it.
        Call::Voice(_) => true,
        Call::ConfigSet { scope, key, .. } => {
            let first = key.first().map(String::as_str);
            scope == "machine" && !matches!(first, Some("harnesses" | "remote" | "projects"))
        }
        // A fresh agent, or a session resumed, as the daemon's harness file
        // starts it: never a command line or a folder a device sent.
        Call::StartSession { folder: None, .. } => true,
        Call::Act { act, .. } => {
            matches!(act.as_str(), "stop" | "seal" | "undo") || WEAVE_ACTS.contains(&act.as_str())
        }
        // The person's weave verbs, never as a pane: a lead's are its own.
        Call::Weave { pane: None, token: None, verb } => persons_verb(verb),
        // What waits on the person, answered.
        Call::Resolve { .. } => true,
        // An Eval held while its work's agent marks data and output, dropped.
        // A project reopened after an unclean end, dismissed; one closed.
        Call::Dismiss | Call::CloseProject => true,
        // A line the daemon offered to skip files with, written: never one a
        // device made up.
        Call::SkipAdd { .. } => true,
        // What is installed, looked at: nothing is set up or changed.
        Call::Setup { act, .. } => act == "look",
        // The reads a device's Details and Eval view are gathered from, and
        // the files an agent's conversation pointed at (weftd reads no other),
        // and the names alone of a project's files.
        Call::Read { what, .. } => {
            matches!(
                what.as_str(),
                "wording"
                    | "source"
                    | "judges"
                    | "seal"
                    | "eval"
                    | "window"
                    | "conversation"
                    | "child"
                    | "file"
                    | "files"
                    | "sessions"
                    | "rules"
                    | "past"
                    | "commits"
                    | "questions"
                    | "review"
            )
        }
        _ => false,
    }
}

/// The person's answers to a weave's cards, by the card's id.
pub const WEAVE_ACTS: [&str; 13] = [
    "weave.send",
    "weave.edit",
    "weave.drop",
    "weave.build",
    "weave.change",
    "weave.accept",
    "weave.drop_proposal",
    "weave.test_proposal",
    "weave.coach",
    "weave.undo",
    "weave.dismiss",
    "weave.dismiss_all",
    "weave.resume",
];

/// Whether a weave verb is the person's (start, stop, run now, check, test,
/// new and Save), not a lead's.
pub fn persons_verb(verb: &weft_proto::WeaveVerb) -> bool {
    use weft_proto::WeaveVerb as V;
    matches!(
        verb,
        V::Start { .. }
            | V::Stop { .. }
            | V::Run { .. }
            | V::Check { .. }
            | V::Test { .. }
            | V::StopTest { .. }
            | V::New { .. }
            | V::Save { .. }
            | V::Settings { .. }
            | V::Make { .. }
            | V::Apply { .. }
            | V::Delete { .. }
            | V::Status { .. }
    )
}

/// How `weft remote` names itself to the daemon: only this client may publish
/// the remote view, and its typing is never the person's presence.
pub fn client_name() -> String {
    concat!("weft-remote/", env!("CARGO_PKG_VERSION")).to_string()
}

/// The projects the daemon has open, from its `projects.json`.
pub fn projects(file: &Path) -> Vec<PathBuf> {
    let text = std::fs::read_to_string(file).unwrap_or_default();
    weft_core::projects::read(&text).into_iter().map(|p| p.path).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A phone starts a run now and stops it, as the person may.
    #[test]
    fn a_device_may_run_a_team_now_and_stop_it() {
        let (folder, name) = (String::from("/p"), String::from("plants"));
        let run = weft_proto::WeaveVerb::Run { folder: folder.clone(), name: name.clone() };
        assert!(persons_verb(&run));
        assert!(persons_verb(&weft_proto::WeaveVerb::Stop { folder, name }));
    }

    /// remote.md §14 test 5, at the socket: every call in §4's never-sent
    /// list is refused before it is written.
    #[test]
    fn only_the_calls_remote_md_allows_are_made() {
        let set = |scope: &str, key: &[&str]| Call::ConfigSet {
            scope: scope.into(),
            key: key.iter().map(|k| k.to_string()).collect(),
            value: None,
        };
        let never = [
            Call::CloseAgent { pane: 0 },
            Call::Stage { pane: 0, bytes: vec![], what: String::new(), why: String::new() },
            Call::Setup {
                act: "run".into(),
                harness: String::new(),
                path: String::new(),
                account: String::new(),
                light: false,
            },
            Call::Turbo { on: true },
            Call::Shutdown,
            Call::Read {
                what: "ledger".into(),
                unit: "ask_1".into(),
                pane: None,
                before: None,
                after: None,
                q: None,
            },
            Call::Open { path: "/p".into(), rows: 24, cols: 80, raw: true },
            Call::Remote { act: serde_json::json!({"act": "on"}) },
            Call::Detach,
            Call::Update { version: "0.2.1".into(), program: "/w/weft".into() },
            Call::StartAtLogin { on: true, program: "/w/weft".into(), path: String::new() },
            Call::Weave {
                pane: None,
                token: None,
                verb: weft_proto::WeaveVerb::Ask {
                    agent: "a".into(),
                    from: None,
                    after: None,
                    text: "go".into(),
                    build: None,
                },
            },
            Call::Weave {
                pane: Some(1),
                token: Some("t".into()),
                verb: weft_proto::WeaveVerb::Stop { folder: "/p".into(), name: "w".into() },
            },
            Call::Act {
                act: "weave.restart".into(),
                unit: Some("w/c-1".into()),
                text: None,
                eval: None,
                draft: None,
            },
            Call::Input { pane: 0, bytes: b"1".to_vec() },
            Call::Resize { pane: 0, rows: 40, cols: 50 },
            Call::Session {
                pane: 0,
                verb: SessionVerb::Terminal { rows: 24, cols: 80, light: false },
            },
            Call::Session { pane: 0, verb: SessionVerb::Back },
            Call::StartSession {
                harness: "sh".into(),
                session: None,
                folder: Some("/".into()),
                account: None,
            },
            Call::Act { act: "ask".into(), unit: None, text: None, eval: None, draft: None },
            set("project", &["routing", "eval"]),
            set("machine", &["projects", "/p", "routing", "eval"]),
            set("machine", &["harnesses", "codex", "program"]),
            set("machine", &["remote", "program"]),
        ];
        for call in never {
            assert!(!allowed(&call), "{call:?}");
        }
        let may = [
            set("machine", &["routing", "eval"]),
            Call::ConfigRetire,
            Call::Weave {
                pane: None,
                token: None,
                verb: weft_proto::WeaveVerb::Save {
                    folder: "/p".into(),
                    name: "w".into(),
                    file: "team.md".into(),
                    text: String::new(),
                    base: None,
                },
            },
            Call::Act {
                act: "weave.send".into(),
                unit: Some("w/st-1".into()),
                text: None,
                eval: None,
                draft: None,
            },
            Call::Act {
                act: "stop".into(),
                unit: None,
                text: None,
                eval: Some("evl_1".into()),
                draft: None,
            },
            Call::Act {
                act: "seal".into(),
                unit: None,
                text: None,
                eval: Some("evl_1".into()),
                draft: None,
            },
            Call::Act {
                act: "undo".into(),
                unit: None,
                text: None,
                eval: Some("evl_1".into()),
                draft: None,
            },
            Call::Session {
                pane: 0,
                verb: SessionVerb::Prompt { text: "hi".into(), step: None, files: vec![] },
            },
            Call::Session { pane: 0, verb: SessionVerb::Resume },
            Call::StartSession { harness: "sh".into(), session: None, folder: None, account: None },
            Call::EvalOpen {
                unit: "session:s".into(),
                request: "r".into(),
                harness: None,
                model: None,
                effort: None,
            },
            Call::Read {
                what: "past".into(),
                unit: String::new(),
                pane: None,
                before: None,
                after: None,
                q: None,
            },
            Call::Read {
                what: "commits".into(),
                unit: "ask_1".into(),
                pane: None,
                before: None,
                after: None,
                q: None,
            },
            Call::Read {
                what: "questions".into(),
                unit: "evl_1".into(),
                pane: None,
                before: None,
                after: None,
                q: None,
            },
            Call::Resolve { pending: "pnd_1".into(), yes: true },
            Call::StartSession {
                harness: "sh".into(),
                session: Some("s".into()),
                folder: None,
                account: None,
            },
            Call::Available,
            Call::Dismiss,
            Call::CloseProject,
            Call::Read {
                what: "eval".into(),
                unit: "ev_1".into(),
                pane: None,
                before: None,
                after: None,
                q: None,
            },
            Call::Read {
                what: "wording".into(),
                unit: "ask_1".into(),
                pane: None,
                before: None,
                after: None,
                q: None,
            },
            Call::Read {
                what: "window".into(),
                unit: "ev_1/w_1".into(),
                pane: None,
                before: None,
                after: None,
                q: None,
            },
        ];
        for call in may {
            assert!(allowed(&call), "{call:?}");
        }
    }
}
