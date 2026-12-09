//! A harness file's `[listen]`: the event stream a harness's
//! own server keeps, and what each message on it means to Weft. Weft
//! listens: it sends the table's hello, and its `stop` once it closes a pane
//! whose session the server still runs.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// How the stream is framed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Transport {
    /// A WebSocket over the Unix socket, one JSON message per text frame.
    Websocket,
    /// One JSON message per line.
    Lines,
}

/// A harness file's `[listen]`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Listen {
    /// The Unix socket, under the harness's configuration home.
    pub socket: String,
    pub transport: Transport,
    /// Sent once, in order, when the stream opens.
    #[serde(default)]
    pub hello: Vec<Value>,
    /// The dotted path of the session id in a message.
    pub session: String,
    pub on: Vec<Row>,
    /// Sent in order on a connection of its own, after the hello, once Weft
    /// closed a pane whose session the server runs: what ends that session's
    /// turn and what it started. See [`Listen::stop_request`].
    #[serde(default)]
    pub stop: Vec<Value>,
    /// The hello of `stop`'s connection, when not the stream's.
    #[serde(default)]
    pub stop_hello: Vec<Value>,
}

/// One meaning: a message with this method, whose `when` fields match, puts
/// its session in `state`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Row {
    pub method: String,
    /// Dotted paths and the value each must hold: a field equal to it, or a
    /// list that holds it.
    #[serde(default)]
    pub when: serde_json::Map<String, Value>,
    pub state: String,
    /// `failed`: a turn the server ended on an error.
    #[serde(default)]
    pub outcome: Option<String>,
    /// Where this message names its session, when not where the table says.
    #[serde(default)]
    pub session: Option<String>,
    /// Where this message names the session's working directory, when it
    /// does: a session no hook has named yet can be told by it.
    #[serde(default)]
    pub workspace: Option<String>,
}

/// What one message said: a session, the state it is in, and its working
/// directory when the message names it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Heard {
    pub session: String,
    pub state: String,
    pub workspace: Option<String>,
    pub outcome: Option<String>,
}

impl Listen {
    pub fn of(v: &Value) -> Option<Self> {
        serde_json::from_value(v.clone()).ok()
    }

    /// The `stop` request at `at`, filled in for `session`: a string
    /// `"{session}"` is the session's id, and any other `"{path}"` the text
    /// at that dotted path of the answer to the request before it. None when
    /// a path holds no text: that request is not sent.
    pub fn stop_request(&self, at: usize, session: &str, answer: Option<&Value>) -> Option<Value> {
        fn fill(v: &Value, session: &str, answer: Option<&Value>) -> Option<Value> {
            Some(match v {
                Value::String(s) => match s.strip_prefix('{').and_then(|s| s.strip_suffix('}')) {
                    Some("session") => Value::String(session.to_string()),
                    Some(path) => {
                        let text = crate::signal::value_at(answer?, path)?.as_str()?;
                        Value::String(text.to_string())
                    }
                    None => v.clone(),
                },
                Value::Array(all) => Value::Array(
                    all.iter().map(|v| fill(v, session, answer)).collect::<Option<_>>()?,
                ),
                Value::Object(map) => Value::Object(
                    map.iter()
                        .map(|(k, v)| Some((k.clone(), fill(v, session, answer)?)))
                        .collect::<Option<_>>()?,
                ),
                other => other.clone(),
            })
        }
        fill(self.stop.get(at)?, session, answer)
    }

    /// The session a message names and the state the first matching row
    /// gives it; none for a message no row is for.
    pub fn heard(&self, message: &Value) -> Option<Heard> {
        let method = message.get("method")?.as_str()?;
        let row = self
            .on
            .iter()
            .find(|r| r.method == method && crate::signal::fields_match(message, &r.when))?;
        let at = |path: &str| crate::signal::value_at(message, path)?.as_str().map(str::to_string);
        Some(Heard {
            session: at(row.session.as_deref().unwrap_or(&self.session))?,
            state: row.state.clone(),
            workspace: row.workspace.as_deref().and_then(at),
            outcome: row.outcome.clone(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn listen() -> Listen {
        let table: toml::Table = r#"
            socket = "server/control.sock"
            transport = "websocket"
            hello = [{ id = 1, method = "initialize" }, { method = "initialized" }]
            session = "params.threadId"
            on = [
              { method = "status", when = { "params.status.flags" = "asking" }, state = "waiting" },
              { method = "status", when = { "params.status.type" = "active" },  state = "working" },
              { method = "status", when = { "params.status.type" = "idle" },    state = "turn_ended" },
            ]
        "#
        .parse()
        .unwrap();
        Listen::of(&serde_json::to_value(table).unwrap()).expect("a [listen]")
    }

    fn status(kind: &str, flags: &[&str]) -> Value {
        json!({"method": "status", "params": {"threadId": "t1", "status": {"type": kind, "flags": flags}}})
    }

    #[test]
    fn the_first_matching_row_gives_the_state() {
        let l = listen();
        assert_eq!(l.transport, Transport::Websocket);
        assert_eq!(l.hello.len(), 2);
        assert_eq!(l.heard(&status("active", &[])), said("t1", "working"));
        assert_eq!(
            l.heard(&status("active", &["other", "asking"])),
            said("t1", "waiting"),
            "a list that holds it"
        );
        assert_eq!(l.heard(&status("idle", &[])), said("t1", "turn_ended"));
    }

    fn said(session: &str, state: &str) -> Option<Heard> {
        Some(Heard { session: session.into(), state: state.into(), workspace: None, outcome: None })
    }

    /// A new session, named where its message names it, with its working
    /// directory; a session of the harness's own (here `ephemeral`) is not one.
    #[test]
    fn a_row_can_name_the_session_and_its_workspace_where_its_message_does() {
        let table: toml::Table = r#"
            socket = "s"
            transport = "websocket"
            session = "params.threadId"
            on = [
              { method = "started", when = { "params.thread.ephemeral" = false }, session = "params.thread.id", workspace = "params.thread.cwd", state = "ready" },
            ]
        "#
        .parse()
        .unwrap();
        let l = Listen::of(&serde_json::to_value(table).unwrap()).expect("a [listen]");
        let started = |ephemeral| json!({"method": "started", "params": {"thread": {"id": "t9", "cwd": "/work/weft", "ephemeral": ephemeral}}});
        let heard = Heard {
            session: "t9".into(),
            state: "ready".into(),
            workspace: Some("/work/weft".into()),
            outcome: None,
        };
        assert_eq!(l.heard(&started(false)), Some(heard));
        assert_eq!(l.heard(&started(true)), None);
    }

    #[test]
    fn a_turn_its_server_ends_on_an_error_is_failed() {
        let codex = crate::harness::fixture::file("codex");
        let l = Listen::of(&codex["listen"]).expect("codex's [listen]");
        let status = |kind: &str| {
            json!({"method": "thread/status/changed",
                                         "params": {"threadId": "t1", "status": {"type": kind}}})
        };
        let failed = l.heard(&status("systemError")).unwrap();
        assert_eq!(
            (failed.state.as_str(), failed.outcome.as_deref()),
            ("turn_ended", Some("failed"))
        );
        assert_eq!(l.heard(&status("idle")).unwrap().outcome, None);
    }

    #[test]
    fn a_message_no_row_is_for_changes_nothing() {
        let l = listen();
        assert_eq!(l.heard(&status("notLoaded", &[])), None);
        assert_eq!(l.heard(&json!({"method": "other", "params": {"threadId": "t1"}})), None);
        assert_eq!(l.heard(&json!({"id": 1, "result": {}})), None, "an answer to the hello");
        assert_eq!(
            l.heard(&json!({"method": "status", "params": {"status": {"type": "idle"}}})),
            None,
            "no session"
        );
    }

    /// A request names the session, and what the answer before it said; one
    /// whose answer holds no such text is not sent.
    #[test]
    fn a_stop_request_is_filled_from_the_session_and_the_answer_before_it() {
        let mut l = listen();
        assert!(l.stop.is_empty(), "no stop unless the table names one");
        l.stop = vec![
            json!({"id": 2, "method": "turns", "params": {"threadId": "{session}", "limit": 1}}),
            json!({"id": 3, "method": "interrupt", "params": {"threadId": "{session}", "turnId": "{result.data.0.id}"}}),
        ];
        assert_eq!(
            l.stop_request(0, "t1", None),
            Some(json!({"id": 2, "method": "turns", "params": {"threadId": "t1", "limit": 1}}))
        );
        let answer = json!({"id": 2, "result": {"data": [{"id": "u7", "status": "inProgress"}]}});
        assert_eq!(
            l.stop_request(1, "t1", Some(&answer)),
            Some(
                json!({"id": 3, "method": "interrupt", "params": {"threadId": "t1", "turnId": "u7"}})
            )
        );
        let none = json!({"id": 2, "result": {"data": []}});
        assert_eq!(l.stop_request(1, "t1", Some(&none)), None, "no turn");
        let refused = json!({"id": 2, "error": {"message": "no"}});
        assert_eq!(l.stop_request(1, "t1", Some(&refused)), None, "a refusal");
        assert_eq!(l.stop_request(2, "t1", Some(&answer)), None, "past the last");
    }

    #[test]
    fn a_table_missing_a_field_is_no_stream() {
        assert_eq!(
            Listen::of(&json!({"socket": "s", "transport": "websocket", "session": "id"})),
            None
        );
        assert_eq!(
            Listen::of(&json!({"socket": "s", "transport": "pigeon", "session": "id", "on": []})),
            None
        );
        assert_eq!(Listen::of(&Value::Null), None);
    }
}
