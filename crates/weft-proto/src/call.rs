//! Each call and event by its name and its parts.

use super::*;

/// An act's id: random, made by the app that asks for it.
pub fn act_id() -> String {
    let mut bytes = [0u8; 16];
    std::fs::File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(&mut bytes))
        .expect("/dev/urandom");
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// A part that is text.
fn text(p: &Value, k: &str) -> Option<String> {
    p.get(k).and_then(Value::as_str).map(str::to_string)
}

/// A part that is a whole number.
fn number(p: &Value, k: &str) -> Option<u64> {
    p.get(k).and_then(Value::as_u64)
}

/// `project.open` from its parts: an app that says nothing of the output it
/// takes is sent it raw.
fn open_of(p: &Value) -> Option<Call> {
    Some(Call::Open {
        path: text(p, "path")?,
        rows: number(p, "rows")? as u16,
        cols: number(p, "cols")? as u16,
        raw: match text(p, "output").as_deref() {
            None | Some("raw") => true,
            Some("none") => false,
            Some(_) => return None,
        },
    })
}

/// `setup` from its parts: what an act does not name is empty.
fn setup_of(p: &Value) -> Option<Call> {
    Some(Call::Setup {
        act: text(p, "act")?,
        harness: text(p, "harness").unwrap_or_default(),
        path: text(p, "path").unwrap_or_default(),
        account: text(p, "account").unwrap_or_default(),
        light: p.get("light").and_then(Value::as_bool).unwrap_or(false),
    })
}

/// `config.set` from its parts: with no value, the key is taken out.
fn config_set_of(p: &Value) -> Option<Call> {
    let key = p.get("key")?.as_array()?;
    Some(Call::ConfigSet {
        scope: text(p, "scope")?,
        key: key.iter().map(|k| k.as_str().map(str::to_string)).collect::<Option<_>>()?,
        value: p.get("value").filter(|v| !v.is_null()).cloned(),
    })
}

impl Call {
    /// This call as an act with a new id when it changes something, so its
    /// app can ask what became of it; else as it is.
    pub fn once(self) -> Self {
        match self.changes() {
            true => Call::Once { act: act_id(), call: Box::new(self) },
            false => self,
        }
    }

    /// Whether this changes something the person would have to do again, or
    /// must not do twice. What only reads, draws or types does not.
    pub fn changes(&self) -> bool {
        match self {
            Call::CloseAgent { .. }
            | Call::Stage { .. }
            | Call::Act { .. }
            | Call::Turbo { .. }
            | Call::ConfigRetire
            | Call::ConfigSet { .. }
            | Call::Remote { .. }
            | Call::StartAtLogin { .. }
            | Call::Resolve { .. }
            | Call::EvalOpen { .. }
            | Call::SkipAdd { .. }
            | Call::Dismiss
            | Call::CloseProject
            | Call::StopProject
            | Call::Prepare
            | Call::StartSession { .. } => true,
            Call::Session { verb, .. } => !matches!(verb, SessionVerb::Limits),
            Call::Setup { act, .. } => act != "look",
            Call::Voice(act) => matches!(act, VoiceAct::Add(_) | VoiceAct::Remove(_)),
            Call::Weave { verb, .. } => {
                use WeaveVerb as V;
                !matches!(verb, V::Check { .. } | V::Status { .. } | V::Making)
            }
            Call::Once { .. }
            | Call::Became { .. }
            | Call::Hello { .. }
            | Call::Open { .. }
            | Call::Input { .. }
            | Call::Resize { .. }
            | Call::Read { .. }
            | Call::Available
            | Call::ConfigGet
            | Call::PutAway { .. }
            | Call::RemoteView { .. }
            | Call::Update { .. }
            | Call::Detach
            | Call::Shutdown => false,
        }
    }

    pub(super) fn parts(&self) -> (&'static str, Value) {
        match self {
            Call::Once { call, .. } => call.parts(),
            Call::Became { act } => ("act.became", json!({"act": act})),
            Call::Hello { client, protocol } => {
                ("hello", json!({"client": client, "protocol": protocol}))
            }
            Call::Open { path, rows, cols, raw } => (
                "project.open",
                json!({"path": path, "rows": rows, "cols": cols,
                       "output": if *raw { "raw" } else { "none" }}),
            ),
            Call::CloseAgent { pane } => ("agent.close", json!({"pane": pane})),
            Call::Input { pane, bytes } => {
                ("pane.input", json!({"pane": pane, "bytes": b64(bytes)}))
            }
            Call::Resize { pane, rows, cols } => {
                ("pane.resize", json!({"pane": pane, "rows": rows, "cols": cols}))
            }
            Call::Stage { pane, bytes, what, why } => {
                ("stage", json!({"pane": pane, "bytes": b64(bytes), "what": what, "why": why}))
            }
            Call::Act { act, unit, text, eval, draft } => (
                "act",
                json!({"act": act, "unit": unit, "text": text, "eval": eval,
                       "draft": draft}),
            ),
            Call::Read { what, unit, pane, before, after, q } => (
                "read",
                json!({"what": what, "unit": unit, "pane": pane, "before": before, "after": after,
                       "q": q}),
            ),
            Call::Setup { act, harness, path, account, light } => (
                "setup",
                json!({"act": act, "harness": harness, "path": path, "account": account,
                       "light": light}),
            ),
            Call::Available => ("agents.available", json!({})),
            Call::Turbo { on } => ("project.turbo", json!({"on": on})),
            Call::ConfigGet => ("config.get", json!({})),
            Call::ConfigRetire => ("config.retire", json!({})),
            Call::PutAway { notices } => ("notices.put_away", json!({"notices": notices})),
            Call::ConfigSet { scope, key, value } => {
                ("config.set", json!({"scope": scope, "key": key, "value": value}))
            }
            Call::RemoteView { view } => ("remote.view", json!({"view": view})),
            Call::Remote { act } => ("remote", act.clone()),
            Call::StartAtLogin { on, program, path } => {
                ("service.login", json!({"on": on, "program": program, "path": path}))
            }
            Call::Resolve { pending, yes } => {
                ("pending.resolve", json!({"pending": pending, "yes": yes}))
            }
            Call::EvalOpen { unit, request, harness, model, effort } => (
                "eval.open",
                json!({"unit": unit, "request": request, "harness": harness, "model": model,
                       "effort": effort}),
            ),
            Call::Weave { pane, token, verb } => {
                let mut p = verb.to_json();
                p["pane"] = json!(pane);
                p["token"] = json!(token);
                ("weave", p)
            }
            Call::Voice(act) => ("voice", act.json()),
            Call::Detach => ("detach", json!({})),
            Call::Dismiss => ("project.dismiss", json!({})),
            Call::CloseProject => ("project.close", json!({})),
            Call::StopProject => ("project.stop", json!({})),
            Call::Prepare => ("project.prepare", json!({})),
            Call::StartSession { harness, session, folder, account } => (
                "session.start",
                json!({"harness": harness, "session": session, "folder": folder,
                       "account": account}),
            ),
            Call::Session { pane, verb } => {
                let mut p = verb.json();
                p["pane"] = json!(pane);
                ("session", p)
            }
            Call::SkipAdd { file, line } => ("skip.add", json!({"file": file, "line": line})),
            Call::Update { version, program } => {
                ("update", json!({"version": version, "program": program}))
            }
            Call::Shutdown => ("shutdown", json!({})),
        }
    }

    pub(super) fn of(method: &str, p: &Value) -> Option<Self> {
        let s = |k: &str| text(p, k);
        let n = |k: &str| number(p, k);
        let bytes = |k: &str| un_b64(p.get(k)?.as_str()?);
        Some(match method {
            "hello" => Call::Hello { client: s("client")?, protocol: n("protocol")? },
            "project.open" => open_of(p)?,
            "agent.close" => Call::CloseAgent { pane: n("pane")? as u32 },
            "session.start" => Call::StartSession {
                harness: s("harness")?,
                session: s("session"),
                folder: s("folder"),
                account: s("account"),
            },
            "session" => Call::Session { pane: n("pane")? as u32, verb: SessionVerb::of(p)? },
            "pane.input" => Call::Input { pane: n("pane")? as u32, bytes: bytes("bytes")? },
            "pane.resize" => Call::Resize {
                pane: n("pane")? as u32,
                rows: n("rows")? as u16,
                cols: n("cols")? as u16,
            },
            "stage" => Call::Stage {
                pane: n("pane")? as u32,
                bytes: bytes("bytes")?,
                what: s("what")?,
                why: s("why")?,
            },
            "act" => Call::Act {
                act: s("act")?,
                unit: s("unit"),
                text: s("text"),
                eval: s("eval"),
                draft: p.get("draft").and_then(|d| serde_json::from_value(d.clone()).ok()),
            },
            "read" => Call::Read {
                what: s("what")?,
                unit: s("unit").unwrap_or_default(),
                pane: n("pane").map(|n| n as u32),
                before: s("before"),
                after: s("after"),
                q: s("q"),
            },
            "setup" => setup_of(p)?,
            "agents.available" => Call::Available,
            "project.turbo" => Call::Turbo { on: p.get("on")?.as_bool()? },
            "config.get" => Call::ConfigGet,
            "config.retire" => Call::ConfigRetire,
            "notices.put_away" => {
                Call::PutAway { notices: serde_json::from_value(p.get("notices")?.clone()).ok()? }
            }
            "config.set" => config_set_of(p)?,
            "remote.view" => Call::RemoteView { view: p.get("view")?.clone() },
            "remote" => {
                p.get("act")?.as_str()?;
                Call::Remote { act: p.clone() }
            }
            "service.login" => Call::StartAtLogin {
                on: p.get("on")?.as_bool()?,
                program: s("program").unwrap_or_default(),
                path: s("path").unwrap_or_default(),
            },
            "pending.resolve" => {
                Call::Resolve { pending: s("pending")?, yes: p.get("yes")?.as_bool()? }
            }
            "eval.open" => Call::EvalOpen {
                unit: s("unit")?,
                request: s("request")?,
                harness: s("harness"),
                model: s("model"),
                effort: s("effort"),
            },
            "weave" => Call::Weave {
                pane: n("pane").map(|n| n as u32),
                token: s("token"),
                verb: WeaveVerb::of(p)?,
            },
            "act.became" => Call::Became { act: s("act")? },
            "voice" => Call::Voice(VoiceAct::of(p)?),
            "detach" => Call::Detach,
            "project.dismiss" => Call::Dismiss,
            "project.close" => Call::CloseProject,
            "project.stop" => Call::StopProject,
            "project.prepare" => Call::Prepare,
            "skip.add" => Call::SkipAdd { file: s("file")?, line: s("line")? },
            "update" => Call::Update { version: s("version")?, program: s("program")? },
            "shutdown" => Call::Shutdown,
            _ => return None,
        })
    }
}

impl Event {
    pub(super) fn parts(&self) -> (&'static str, Value) {
        match self {
            Event::Output { pane, seq, bytes } => {
                ("pane.output", json!({"pane": pane, "seq": seq, "bytes": b64(bytes)}))
            }
            Event::Units { units, records, work } => {
                ("units", json!({"units": units, "records": records, "work": work}))
            }
            Event::Pending { id, pane, what, why, payload, go } => {
                ("pending.added", pending_json(id, *pane, what, why, payload, go.as_ref()))
            }
            Event::Progress { job } => ("progress", json!({"job": job})),
            Event::Resolved { id, yes } => ("pending.resolved", json!({"id": id, "yes": yes})),
            Event::Presence { at } => ("presence", json!({"at": at})),
            Event::Turbo { on } => ("turbo", json!({"on": on})),
            Event::Config { config } => ("config", config.clone()),
            Event::Notices { away } => ("notices", json!({"away": away})),
            Event::StartAtLogin { on } => ("start_at_login", json!({"on": on})),
            Event::Reopened { since } => ("project.reopened", json!({"since": since})),
            Event::Closed => ("project.closed", json!({})),
            Event::Weave { state } => ("weave.state", state.clone()),
            Event::Session { state } => ("session.state", state.clone()),
            Event::Said { pane, said } => ("session.said", json!({"pane": pane, "said": said})),
            Event::Voice { view } => ("voice", json!({"view": view})),
            Event::Heard { listening, text, open, closed, done, fault } => (
                "heard",
                json!({"listening": listening, "text": text, "open": open, "closed": closed,
                       "done": done, "fault": fault}),
            ),
            Event::Update { version } => ("update.waiting", json!({"version": version})),
            Event::Remote { view } => ("remote", json!({"view": view})),
            Event::RemoteAct { act } => ("remote.act", act.clone()),
            Event::Readiness { states } => ("readiness", json!({"states": states})),
            Event::Setup { view } => ("setup", json!({"view": view})),
            Event::Workspace { setup } => ("workspace", json!({"setup": setup})),
            Event::Agents { changed, gone, earlier, zone } => (
                "agents",
                json!({"changed": changed, "gone": gone, "earlier": earlier, "zone": zone}),
            ),
            Event::Signal(sent) => ("signal", serde_json::to_value(sent).unwrap_or_default()),
        }
    }

    pub(super) fn of(method: &str, p: &Value) -> Option<Self> {
        let s = |k: &str| text(p, k);
        let n = |k: &str| number(p, k);
        Some(match method {
            "pane.output" => Event::Output {
                pane: n("pane")? as u32,
                seq: n("seq")?,
                bytes: un_b64(p.get("bytes")?.as_str()?)?,
            },
            "units" => Event::Units {
                units: serde_json::from_value(p.get("units")?.clone()).ok()?,
                records: p.get("records").cloned().unwrap_or_else(|| json!({})),
                work: serde_json::from_value(p.get("work").cloned().unwrap_or_default())
                    .unwrap_or_default(),
            },
            "pending.added" => Event::Pending {
                id: s("id")?,
                pane: n("pane")? as u32,
                what: s("what")?,
                why: s("why")?,
                payload: un_b64(p.get("payload")?.as_str()?)?,
                go: p.get("go").filter(|g| !g.is_null()).and_then(|g| {
                    Some(Go {
                        word: g.get("word")?.as_str()?.to_string(),
                        warn: g.get("warn").and_then(Value::as_bool).unwrap_or(false),
                    })
                }),
            },
            "progress" => {
                Event::Progress { job: serde_json::from_value(p.get("job")?.clone()).ok()? }
            }
            "pending.resolved" => Event::Resolved { id: s("id")?, yes: p.get("yes")?.as_bool()? },
            "presence" => Event::Presence { at: p.get("at")?.as_i64()? },
            "turbo" => Event::Turbo { on: p.get("on")?.as_bool()? },
            "config" => Event::Config { config: p.clone() },
            "notices" => {
                Event::Notices { away: serde_json::from_value(p.get("away")?.clone()).ok()? }
            }
            "start_at_login" => Event::StartAtLogin { on: p.get("on")?.as_bool()? },
            "project.reopened" => Event::Reopened { since: p.get("since")?.as_i64() },
            "project.closed" => Event::Closed,
            "weave.state" => Event::Weave { state: p.clone() },
            "session.state" => Event::Session { state: p.clone() },
            "session.said" => Event::Said { pane: n("pane")? as u32, said: p.get("said")?.clone() },
            "voice" => Event::Voice { view: serde_json::from_value(p.get("view")?.clone()).ok()? },
            "heard" => Event::Heard {
                listening: n("listening")?,
                text: s("text")?,
                open: s("open")?,
                closed: p.get("closed")?.as_bool()?,
                done: p.get("done")?.as_bool()?,
                fault: s("fault"),
            },
            "update.waiting" => {
                Event::Update { version: p.get("version")?.as_str().map(str::to_string) }
            }
            "remote" => Event::Remote { view: p.get("view")?.clone() },
            "remote.act" => {
                p.get("act")?.as_str()?;
                Event::RemoteAct { act: p.clone() }
            }
            "readiness" => Event::Readiness { states: p.get("states")?.clone() },
            "setup" => Event::Setup { view: p.get("view")?.clone() },
            "workspace" => {
                Event::Workspace { setup: serde_json::from_value(p.get("setup")?.clone()).ok()? }
            }
            "agents" => Event::Agents {
                changed: serde_json::from_value(p.get("changed")?.clone()).ok()?,
                gone: serde_json::from_value(p.get("gone")?.clone()).ok()?,
                earlier: n("earlier").unwrap_or(0) as usize,
                zone: p.get("zone").and_then(Value::as_i64).unwrap_or(0),
            },
            "signal" => Event::Signal(Box::new(serde_json::from_value(p.clone()).ok()?)),
            _ => return None,
        })
    }
}

/// A pane's screen as `project.open` gives it to a `raw` client: escape
/// codes that draw it, history and all, on a fresh terminal of `rows` ×
/// `cols`, as of the pane's chunk `seq`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenScreen {
    pub pane: u32,
    pub seq: u64,
    pub rows: u16,
    pub cols: u16,
    pub bytes: Vec<u8>,
}

pub fn screen_json(s: &OpenScreen) -> Value {
    json!({"pane": s.pane, "seq": s.seq, "rows": s.rows, "cols": s.cols, "bytes": b64(&s.bytes)})
}

/// Reads one back.
pub fn screen_of(v: &Value) -> Option<OpenScreen> {
    let n = |k: &str| v.get(k).and_then(Value::as_u64);
    Some(OpenScreen {
        pane: n("pane")? as u32,
        seq: n("seq")?,
        rows: n("rows")? as u16,
        cols: n("cols")? as u16,
        bytes: un_b64(v.get("bytes")?.as_str()?)?,
    })
}

/// A pending as `project.open` lists it: the shape `pending.added` carries.
pub fn pending_json(
    id: &str,
    pane: u32,
    what: &str,
    why: &str,
    payload: &[u8],
    go: Option<&Go>,
) -> Value {
    let go = go.map(|g| json!({"word": g.word, "warn": g.warn}));
    json!({"id": id, "pane": pane, "what": what, "why": why, "payload": b64(payload),
           "go": go})
}

/// Reads one back, as the event it would have been.
pub fn pending_of(v: &Value) -> Option<Event> {
    Event::of("pending.added", v)
}
