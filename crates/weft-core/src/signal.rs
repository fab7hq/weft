//! What a harness's hooks mean, as its harness file's `[signal]` says, and
//! the one message `weft signal` sends weftd for a hook.
//!
//! Every hook of every harness runs `weft signal <harness> <hook>` with the
//! hook's payload on stdin. The row for that hook (and its tool, where the row
//! names one) says the agent's state and whether the hook forwards a prompt or
//! a tool to RingFrame; the table's paths say where in the payload the
//! session, the project, the prompt, the tool and its command are. Nothing
//! else of the payload is taken. A harness whose hooks carry no prompt may
//! name a file its payload points to instead: the prompt is that file's last
//! line, when the line says it is one, and nothing else of the file is read.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::wrapped::Form;

/// A harness file's `[signal]`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Signal {
    /// The payload path of the session id.
    pub session: String,
    /// The payload path of the project directory; for a list, its first entry.
    pub workspace: String,
    #[serde(default)]
    pub prompt: Option<Prompt>,
    /// Tags the harness wraps a prompt's parts in, such as a long paste: a
    /// prompt is forwarded without them, as it was typed.
    #[serde(default, skip_serializing_if = "crate::wrapped::Chain::is_empty")]
    pub unwrap: crate::wrapped::Chain,
    #[serde(default)]
    pub tool: Option<String>,
    #[serde(default)]
    pub command: Option<String>,
    /// What every hook prints, unless its row says otherwise.
    #[serde(default)]
    pub reply: Option<String>,
    /// Questions the harness asks without stopping the turn.
    #[serde(default)]
    pub questions: Option<Questions>,
    /// Where a hook that ends a turn has the agent's last reply: a payload
    /// path, or a line of the file the payload names.
    #[serde(default)]
    pub said: Option<Place>,
    /// Where a turn's end says a `/goal` goes on: a team's goal step reports
    /// only once it is over. Without it, a team's step is never a goal.
    #[serde(default)]
    pub goal_going: Option<GoalGoing>,
    /// The payload path that marks a hook as fired inside a sub-agent: such
    /// a hook is not the pane's.
    #[serde(default)]
    pub child: Option<String>,
    /// The payload path of the session a sub-agent's own session hangs from:
    /// a hook whose session is not it is a sub-agent's.
    #[serde(default)]
    pub root: Option<String>,
    /// Where the lead's hooks say a native agent's spawn and its end.
    #[serde(default)]
    pub native: Option<NativePaths>,
    pub on: Vec<Row>,
    /// What the harness sends no hook for, each a move Sense may make on
    /// its pane once the screen shows it (weftd's `turns::pane_turn`).
    #[serde(default)]
    pub gaps: Vec<Gap>,
}

/// The payload paths of a native agent's spawn (`forward = "native_spawn"`),
/// its start, its own hooks and its end (`forward = "native_report"`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NativePaths {
    /// The agent spawned, and the prompt it was spawned with.
    pub agent: String,
    pub prompt: String,
    /// What a prompt the harness hides from its hooks begins with: such a
    /// spawn proves nothing.
    #[serde(default)]
    pub hidden: String,
    /// The agent a sub-agent's own hook or its end names, and its last
    /// reply; none where no hook says it.
    #[serde(default)]
    pub ended: String,
    #[serde(default)]
    pub said: String,
    /// The sub-agent's id in its own hooks and its end; none: its session.
    #[serde(default)]
    pub id: String,
    /// The hook that says a sub-agent started, and of which agent.
    #[serde(default)]
    pub start: Option<NativeStart>,
    /// The parent handing a sub-agent it started another prompt
    /// (`forward = "native_follow"`), and stopping one
    /// (`forward = "native_stop"`): where each names the sub-agent.
    #[serde(default)]
    pub follow: Option<NativeAim>,
    #[serde(default)]
    pub stop: Option<NativeAim>,
    /// What a sub-agent sends the parent itself (`forward = "native_said"`):
    /// its report, whatever it says last. None where it only ends on it.
    #[serde(default)]
    pub report: Option<NativeAim>,
    /// Where a sub-agent's own tool hook names what it reads or runs: the
    /// first that has a text is its `command`.
    #[serde(default)]
    pub reads: Vec<String>,
}

/// Where the parent's hook names a sub-agent it started: its id, or a path
/// whose last part is its agent; and the prompt it hands it, if any.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NativeAim {
    pub target: String,
    #[serde(default)]
    pub prompt: String,
}

/// The hook that says a native agent started: the agent, and where its id
/// is, the id itself or a text that holds it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NativeStart {
    pub hook: String,
    #[serde(default)]
    pub tool: Option<String>,
    pub agent: String,
    pub child: String,
}

/// A move a harness's hooks never report.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Gap {
    /// The person's interrupt: an idle screen ends the turn.
    Interrupt,
    /// A permission prompt or a question: the pane waits for the person.
    Permission,
    /// A failed model call: an error on screen ends the turn.
    Error,
    /// A dialog of its own after it said it is ready (a hooks review, a
    /// folder's trust, a server's approval): the pane waits for the person.
    Dialog,
    /// A gap a later Weft names: read, and never acted on.
    #[serde(other)]
    Unknown,
}

/// Questions a harness asks its person without stopping the turn, kept in a
/// file of JSON lines the payload names (a transcript). A line with `asked`'s
/// fields asks one, its id at `id`; a line with `answered`'s fields whose
/// text at `answer` begins with `begins` answers every question whose id it
/// holds; a line with `typed`'s fields that holds no `begins` is the person
/// typing to the harness, past every question asked before it. A question is
/// pending when it is asked and no later line answers it or is typed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Questions {
    /// The payload path of the file's path.
    pub file: String,
    pub asked: serde_json::Map<String, Value>,
    pub id: String,
    pub answered: serde_json::Map<String, Value>,
    pub answer: String,
    pub begins: String,
    pub typed: serde_json::Map<String, Value>,
}

impl Questions {
    /// Whether a question is pending in this end of the file. Only lines
    /// that hold `begins`, or every text value of `asked`, are read.
    pub fn pending(&self, tail: &str) -> bool {
        let fields = |v: &Value, want: &serde_json::Map<String, Value>| {
            want.iter().all(|(p, w)| value_at(v, p) == Some(w))
        };
        let mentions = |line: &str, want: &serde_json::Map<String, Value>| {
            want.values().filter_map(Value::as_str).all(|w| line.contains(w))
        };
        let mut open: Vec<String> = Vec::new();
        for line in tail.lines() {
            let answers = line.contains(self.begins.as_str());
            if !answers && !mentions(line, &self.asked) && !mentions(line, &self.typed) {
                continue;
            }
            let Ok(v) = serde_json::from_str::<Value>(line) else { continue };
            if !answers && fields(&v, &self.typed) {
                open.clear();
            } else if fields(&v, &self.asked)
                && let Some(id) = text_at(&v, &self.id).filter(|id| !id.is_empty())
            {
                open.push(id);
            } else if answers
                && fields(&v, &self.answered)
                && let Some(text) = text_at(&v, &self.answer)
                && text.starts_with(self.begins.as_str())
            {
                open.retain(|id| !text.contains(id.as_str()));
            }
        }
        !open.is_empty()
    }
}

/// Where a forwarded prompt is: one place, or a list tried in order, for a
/// harness that records some prompts in one place and some in another.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Prompt {
    One(Place),
    Each(Vec<Place>),
}

/// One place a harness records the prompt it received.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Place {
    /// The payload path of its text.
    At(String),
    /// A file of JSON lines the payload names, one of whose lines holds it.
    InFile(InFile),
}

/// A prompt kept in a file the payload names (a transcript): its last line,
/// or with `newest` its newest line, whose fields are `last`'s, and of it
/// only `field`, cut to what lies between `between`'s two markers when it
/// names them. When the text holds `names_file`'s first marker, the path
/// between the two markers is a file, and the prompt is that file's bytes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InFile {
    /// The payload path of the file's path.
    pub file: String,
    /// Dotted paths in the line, and the value each must have.
    #[serde(default)]
    pub last: serde_json::Map<String, Value>,
    /// Look back from the end for the newest line with `last`'s fields,
    /// rather than take only the last line.
    #[serde(default)]
    pub newest: bool,
    /// The dotted path in the line of the text.
    pub field: String,
    #[serde(default)]
    pub between: Option<[String; 2]>,
    #[serde(default)]
    pub names_file: Option<[String; 2]>,
}

/// A prompt found where the harness recorded it, and, for a line of a file,
/// where it was read (`<file>:<offset>`), so the same line is forwarded once.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Received {
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
}

impl Prompt {
    fn places(&self) -> &[Place] {
        match self {
            Prompt::One(p) => std::slice::from_ref(p),
            Prompt::Each(all) => all,
        }
    }
}

impl InFile {
    /// The line this place reads in a file's end, and where in it the line
    /// starts.
    fn line(&self, tail: &str) -> Option<(usize, Value)> {
        let matches = |v: &Value| self.last.iter().all(|(p, want)| value_at(v, p) == Some(want));
        let mut at = tail.len();
        for line in tail.split_inclusive('\n').collect::<Vec<_>>().into_iter().rev() {
            at -= line.len();
            if line.trim().is_empty() {
                continue;
            }
            let read = serde_json::from_str::<Value>(line).ok().filter(|v| matches(v));
            match (read, self.newest) {
                (Some(v), _) => return Some((at, v)),
                (None, false) => return None,
                (None, true) => continue,
            }
        }
        None
    }

    /// The text of a line: `field`, cut by `between`.
    fn text(&self, line: &Value) -> Option<String> {
        let text = value_at(line, &self.field)?.as_str()?;
        match &self.between {
            None => Some(text.to_string()),
            Some([start, end]) => {
                let from = text.find(start.as_str())? + start.len();
                let to = from + text[from..].find(end.as_str())?;
                Some(text[from..to].to_string())
            }
        }
    }
}

/// The newest line of a file the payload names with `last`'s fields: the
/// goal goes on while the value at `field` is `going`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GoalGoing {
    pub file: String,
    pub last: serde_json::Map<String, Value>,
    pub field: String,
    pub going: Value,
}

/// One hook's meaning.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Row {
    pub hook: String,
    /// The row matches only this tool.
    #[serde(default)]
    pub tool: Option<String>,
    /// The row matches only a payload with these fields: dotted paths and the
    /// value each must have, or a list of values one of which it must have.
    #[serde(default)]
    pub when: serde_json::Map<String, Value>,
    /// `ready`, `working`, `waiting`, `turn_ended` or `ended`.
    #[serde(default)]
    pub state: Option<String>,
    /// `prompt` or `tool`: weftd may pass it to RingFrame; `native_spawn`
    /// or `native_report`: a native agent's spawn or end; `native_said`: what
    /// it sends its parent itself; `native_follow`
    /// or `native_stop`: the parent handing a sub-agent it started another
    /// prompt, or stopping it.
    #[serde(default)]
    pub forward: Option<String>,
    /// `succeeded` or `failed`, for a row that forwards a tool; `failed`
    /// for a turn the harness ended on an error.
    #[serde(default)]
    pub outcome: Option<String>,
    #[serde(default)]
    pub reply: Option<String>,
    /// The parent fires this hook about a sub-agent: it is the pane's own
    /// even though its payload carries `child`.
    #[serde(default)]
    pub parent: bool,
    /// A sub-agent fires this hook in its own session, about itself: only
    /// `forward = "native_report"` or `"native_said"`.
    #[serde(default)]
    pub child: bool,
}

/// The `signal` message: one hook, as `weft signal` saw it, and only what
/// `[signal]` names of its payload.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sent {
    pub harness: String,
    pub hook: String,
    pub session: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub forward: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt: Option<String>,
    /// Where a prompt read from a file was read, so weftd forwards it once.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt_key: Option<String>,
    /// The same submission as the harness also recorded it, after `prompt`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub also: Vec<Received>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outcome: Option<String>,
    /// The native agent spawned, started, heard from or ended.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    /// On a sub-agent's own hook or its end: its id. On its start: its id,
    /// or a text that holds it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub child: Option<String>,
    /// This hook says the sub-agent `child`, of `agent`, started.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub started: bool,
    /// The harness process the hook ran under, and when it started.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pid: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pid_start: Option<String>,
    /// `$WEFT_PANE` and `$WEFT_PANE_TOKEN`, when Weft started the harness.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pane: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token: Option<String>,
    /// The hook ran under the harness's shared server, whose variables are
    /// those of whichever pane started it: it names no pane.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub shared: bool,
    /// Whether a question asked without stopping the turn is pending, when
    /// this hook read them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asking: Option<bool>,
    /// The harness's own transcript, where `[conversation]` `path` names it:
    /// kept per pane in weftd's memory, never recorded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transcript: Option<String>,
    /// The agent's last reply, whole, when this hook ended a turn: a team's
    /// step's report, and its end read by weftd's Sense; never recorded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub said: Option<String>,
    /// Whether a `/goal` goes on past this turn's end, where the harness
    /// can tell.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub goal_going: Option<bool>,
    /// Whether that reply asks its person: weftd's, from Sense.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asked: Option<bool>,
}

/// How much of a reply's end Sense reads.
pub const SAID_CHARS: usize = 1200;

impl Signal {
    /// A harness file's `[signal]`, when it has one that reads.
    pub fn of(table: &Value) -> Option<Self> {
        serde_json::from_value(table.clone()).ok()
    }

    /// The row for this hook and the tool its payload names: a row naming
    /// that tool first, else one naming none. A sub-agent's hook has only
    /// the rows its parent fires.
    pub fn row(&self, hook: &str, payload: &Value) -> Option<&Row> {
        let child = self.is_child(payload);
        self.row_for(hook, payload, |r| r.parent || r.child == child)
    }

    /// Whether a sub-agent fired this hook, by `child` or `root`.
    pub fn is_child(&self, payload: &Value) -> bool {
        let at = |p: &Option<String>| p.as_deref().and_then(|p| text_at(payload, p));
        let root = at(&self.root).filter(|r| !r.is_empty());
        at(&self.child).is_some_and(|c| !c.is_empty())
            || root.is_some_and(|r| text_at(payload, &self.session).is_some_and(|s| s != r))
    }

    /// The row for this hook among those `keep` keeps: one naming its tool
    /// first, else one naming none.
    fn row_for(&self, hook: &str, payload: &Value, keep: impl Fn(&Row) -> bool) -> Option<&Row> {
        let tool = self.tool.as_deref().and_then(|p| text_at(payload, p));
        let of_hook = || {
            self.on.iter().filter(|r| r.hook == hook && fields_match(payload, &r.when) && keep(r))
        };
        of_hook()
            .find(|r| r.tool.is_some() && r.tool == tool)
            .or_else(|| of_hook().find(|r| r.tool.is_none()))
    }

    /// What `weft signal` sends for this hook, or nothing when no row is for
    /// it or the payload names no session.
    pub fn sent(&self, harness: &str, hook: &str, payload: &Value) -> Option<Sent> {
        let session = text_at(payload, &self.session).filter(|s| !s.is_empty())?;
        let child = self.is_child(payload);
        let to_parent = |r: &&Row| {
            r.forward.as_deref() != Some("native_said") || self.reports_to_parent(payload)
        };
        let Some(row) = self.row(hook, payload).filter(to_parent) else {
            return self.childs_own(harness, hook, payload, session).filter(|_| child);
        };
        let at = |path: &Option<String>| path.as_deref().and_then(|p| text_at(payload, p));
        let mut sent = Sent {
            harness: harness.to_string(),
            hook: hook.to_string(),
            session,
            workspace: text_at(payload, &self.workspace).filter(|w| !w.is_empty()),
            state: row.state.clone(),
            forward: row.forward.clone(),
            outcome: row.outcome.clone(),
            ..Sent::default()
        };
        match row.forward.as_deref() {
            Some("prompt") => {
                // What the payload alone holds; `weft signal` reads the rest.
                sent.prompt = self.prompt_in(hook, payload, &|_| None, &|_| None).map(|r| r.text);
            }
            Some("tool") => {
                sent.tool = at(&self.tool);
                sent.command = at(&self.command);
            }
            Some("native_spawn") => {
                let native = self.native.as_ref()?;
                sent.agent = text_at(payload, &native.agent);
                sent.prompt = text_at(payload, &native.prompt)
                    .filter(|p| native.hidden.is_empty() || !p.starts_with(&native.hidden));
            }
            Some("native_report") => {
                let native = self.native.as_ref()?;
                sent.agent = text_at(payload, &native.ended).filter(|a| !a.is_empty());
                sent.said = text_at(payload, &native.said);
                sent.child = self.child_id(payload, &sent.session);
            }
            Some("native_said") => {
                let report = self.native.as_ref()?.report.as_ref()?;
                sent.said = text_at(payload, &report.prompt);
                sent.child = self.child_id(payload, &sent.session);
            }
            Some(aim @ ("native_follow" | "native_stop")) => {
                let native = self.native.as_ref()?;
                let aim = if aim == "native_follow" { &native.follow } else { &native.stop };
                let aim = aim.as_ref()?;
                sent.child = text_at(payload, &aim.target).filter(|t| !t.is_empty());
                sent.prompt = Some(aim.prompt.as_str())
                    .filter(|p| !p.is_empty())
                    .and_then(|p| text_at(payload, p))
                    .filter(|p| native.hidden.is_empty() || !p.starts_with(&native.hidden));
                // Its target is the sub-agent it names, never this hook's own.
                return Some(sent);
            }
            _ => {}
        }
        if let Some(start) = self.native.as_ref().and_then(|n| n.start.as_ref())
            && start.hook == hook
            && start.tool.as_ref().is_none_or(|t| {
                self.tool.as_deref().and_then(|p| text_at(payload, p)).as_ref() == Some(t)
            })
        {
            sent.started = true;
            sent.agent = text_at(payload, &start.agent).filter(|a| !a.is_empty());
            sent.child = text_at(payload, &start.child).filter(|c| !c.is_empty());
        } else if child && sent.child.is_none() {
            sent.child = self.child_id(payload, &sent.session);
        }
        Some(sent)
    }

    /// Whether what this sub-agent sends goes to the session it hangs from.
    fn reports_to_parent(&self, payload: &Value) -> bool {
        let to = self.native.as_ref().and_then(|n| n.report.as_ref());
        let to = to.and_then(|r| text_at(payload, &r.target));
        to.is_some() && to == self.root.as_deref().and_then(|r| text_at(payload, r))
    }

    /// A sub-agent's own hook, for which the table has no row of its own:
    /// it says how the sub-agent stands, by the row the pane would have,
    /// and forwards nothing (`forward = "native_child"`).
    fn childs_own(
        &self,
        harness: &str,
        hook: &str,
        payload: &Value,
        session: String,
    ) -> Option<Sent> {
        let native = self.native.as_ref()?;
        let row = self.row_for(hook, payload, |r| !r.parent && !r.child)?;
        Some(Sent {
            harness: harness.to_string(),
            hook: hook.to_string(),
            child: self.child_id(payload, &session),
            session,
            // A hook of a harness's shared server names no pane: where it ran
            // is how its project is found.
            workspace: text_at(payload, &self.workspace).filter(|w| !w.is_empty()),
            state: row.state.clone(),
            forward: Some("native_child".into()),
            outcome: row.outcome.clone(),
            agent: text_at(payload, &native.ended).filter(|a| !a.is_empty()),
            command: native.reads.iter().find_map(|p| text_at(payload, p)),
            ..Sent::default()
        })
    }

    /// A sub-agent's id in its own hook: at `native.id`, else its session.
    fn child_id(&self, payload: &Value, session: &str) -> Option<String> {
        let path = self.native.as_ref().map(|n| n.id.as_str()).filter(|p| !p.is_empty());
        match path {
            Some(p) => text_at(payload, p).filter(|c| !c.is_empty()),
            None => Some(session.to_string()),
        }
    }

    /// The prompt this hook reports the harness received, when its row
    /// forwards one: the first place that has it.
    pub fn prompt_in(
        &self,
        hook: &str,
        payload: &Value,
        tail: &dyn Fn(&str) -> Option<(u64, String)>,
        whole: &dyn Fn(&str) -> Option<String>,
    ) -> Option<Received> {
        self.received_in(hook, payload, tail, whole).into_iter().next()
    }

    /// Every place that records the prompt this hook forwards, in order:
    /// the first is the prompt received, the others the same submission as
    /// the harness also recorded it. `tail` reads a file's end (where it
    /// starts, and the text); `whole` reads a file a text names. `weft
    /// signal` gives them; they read nothing else.
    pub fn received_in(
        &self,
        hook: &str,
        payload: &Value,
        tail: &dyn Fn(&str) -> Option<(u64, String)>,
        whole: &dyn Fn(&str) -> Option<String>,
    ) -> Vec<Received> {
        let forwards =
            self.row(hook, payload).is_some_and(|r| r.forward.as_deref() == Some("prompt"));
        let Some(prompt) = self.prompt.as_ref().filter(|_| forwards) else { return Vec::new() };
        prompt
            .places()
            .iter()
            .filter_map(|place| match place {
                Place::At(path) => text_at(payload, path)
                    .map(|text| Received { text: self.unwrap.plain(text), key: None }),
                Place::InFile(f) => {
                    let file = text_at(payload, &f.file)?;
                    let (start, end) = tail(&file)?;
                    let (at, line) = f.line(&end)?;
                    let mut text = f.text(&line)?;
                    if let Some([open, close]) = &f.names_file
                        && let Some(from) = text.find(open.as_str()).map(|i| i + open.len())
                    {
                        let to = from + text[from..].find(close.as_str())?;
                        text = whole(&text[from..to])?;
                    }
                    let text = self.unwrap.plain(text);
                    Some(Received { text, key: Some(format!("{file}:{}", start + at as u64)) })
                }
            })
            .collect()
    }

    /// Whether a question is pending, when the table names questions and
    /// the payload's file reads. `tail` reads a file's end, as for a prompt.
    pub fn asking(
        &self,
        payload: &Value,
        tail: &dyn Fn(&str) -> Option<(u64, String)>,
    ) -> Option<bool> {
        let q = self.questions.as_ref()?;
        let file = text_at(payload, &q.file)?;
        let (_, end) = tail(&file)?;
        Some(q.pending(&end))
    }

    /// The agent's last reply, whole, when this hook ends a turn and the
    /// table says where the reply is.
    pub fn said(
        &self,
        hook: &str,
        payload: &Value,
        tail: &dyn Fn(&str) -> Option<(u64, String)>,
    ) -> Option<String> {
        let row = self.row(hook, payload)?;
        let native_end = row.forward.as_deref() == Some("native_report")
            && self.native.as_ref().is_some_and(|n| n.said.is_empty());
        if row.state.as_deref() != Some("turn_ended") && !native_end {
            return None;
        }
        match self.said.as_ref()? {
            Place::At(path) => text_at(payload, path),
            Place::InFile(f) => {
                let (_, end) = tail(&text_at(payload, &f.file)?)?;
                f.text(&f.line(&end)?.1)
            }
        }
    }

    /// Whether a `/goal` goes on past this turn's end; none when this hook
    /// ends no turn, or the table names no place to tell.
    pub fn goal_going(
        &self,
        hook: &str,
        payload: &Value,
        tail: &dyn Fn(&str) -> Option<(u64, String)>,
    ) -> Option<bool> {
        let g = self.goal_going.as_ref()?;
        if self.row(hook, payload)?.state.as_deref() != Some("turn_ended") {
            return None;
        }
        let (_, end) = tail(&text_at(payload, &g.file)?)?;
        let place = InFile {
            file: g.file.clone(),
            last: g.last.clone(),
            newest: true,
            field: g.field.clone(),
            between: None,
            names_file: None,
        };
        let Some((_, line)) = place.line(&end) else { return Some(false) };
        Some(value_at(&line, &g.field) == Some(&g.going))
    }

    /// What this hook prints: its row's reply, else the table's.
    pub fn reply(&self, hook: &str, payload: &Value) -> Option<&str> {
        self.row(hook, payload).and_then(|r| r.reply.as_deref()).or(self.reply.as_deref())
    }
}

/// What weftd hands RingFrame for one signal: a prompt as the harness
/// received it, then its other records of the same submission; or a tool and
/// how it ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Forward {
    Prompt { layers: Vec<String> },
    Tool { tool: String, outcome: String, command: Option<String> },
}

/// What weftd passes RingFrame for this signal, if anything: a forwarded
/// prompt, byte for byte, with the harness's other records of it; a forwarded
/// tool only when the harness's profile's `[observe]` names it as its
/// `delivery_tool` or `shell_tool`. Turn states are never forwarded.
pub fn forward(sent: &Sent, observe: &Value) -> Option<Forward> {
    match sent.forward.as_deref()? {
        // A native agent received its spawn's prompt.
        "native_spawn" => Some(Forward::Prompt { layers: vec![sent.prompt.clone()?] }),
        "prompt" => {
            let mut layers = vec![sent.prompt.clone()?];
            layers.extend(sent.also.iter().map(|r| r.text.clone()));
            Some(Forward::Prompt { layers })
        }
        "tool" => {
            let tool = sent.tool.as_deref()?;
            let named = |key: &str| observe.get(key).and_then(Value::as_str) == Some(tool);
            if !named("delivery_tool") && !named("shell_tool") {
                return None;
            }
            Some(Forward::Tool {
                tool: tool.into(),
                outcome: sent.outcome.clone()?,
                command: sent.command.clone(),
            })
        }
        _ => None,
    }
}

/// Whether every dotted path holds its value, or one of a list of values.
/// The value at a path may itself be a list that holds it.
pub(crate) fn fields_match(v: &Value, want: &serde_json::Map<String, Value>) -> bool {
    want.iter().all(|(path, want)| {
        let got = value_at(v, path);
        let is = |want: &Value| match got {
            Some(Value::Array(items)) => items.contains(want),
            Some(got) => got == want,
            None => false,
        };
        match want {
            Value::Array(any) => any.iter().any(is),
            one => is(one),
        }
    })
}

/// The value at a dotted path; a number steps into a list.
pub(crate) fn value_at<'a>(v: &'a Value, path: &str) -> Option<&'a Value> {
    path.split('.').try_fold(v, |v, key| match v {
        Value::Array(all) => all.get(key.parse::<usize>().ok()?),
        _ => v.get(key),
    })
}

/// The text at a dotted payload path; for a list, its first entry.
pub fn text_at(payload: &Value, path: &str) -> Option<String> {
    match value_at(payload, path)? {
        Value::Array(all) => all.first()?.as_str().map(str::to_string),
        other => other.as_str().map(str::to_string),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness::fixture::file;
    use serde_json::json;

    fn signal(name: &str) -> Signal {
        Signal::of(&file(name)["signal"]).expect("a [signal] that reads")
    }

    #[test]
    fn a_turn_that_ends_says_its_last_reply_where_each_harness_keeps_it() {
        let reply = |name: &str, hook: &str, payload: Value, tail: &str| {
            let tail = tail.to_string();
            signal(name).said(hook, &payload, &move |_| Some((0, tail.clone())))
        };
        for name in ["codex", "grok"] {
            let stop = json!({"session_id": "s1", "hook_event_name": "Stop", "reason": "end_turn",
                              "last_assistant_message": "Should I also update the docs?"});
            assert_eq!(
                reply(name, "Stop", stop, ""),
                Some("Should I also update the docs?".into()),
                "{name}"
            );
        }
        // Claude Code's turn's end carries its final text; its Stop hook's
        // field can hold an earlier one, and its transcript lags.
        let complete = json!({"session_id": "s1", "reason": "answer",
                              "answer": "Should I also update the docs?"});
        assert_eq!(
            reply("claude-code", "TurnComplete", complete, ""),
            Some("Should I also update the docs?".into())
        );
        let lines = [
            json!({"type": "USER_INPUT", "content": "<USER_REQUEST>\nplan it\n</USER_REQUEST>"}),
            json!({"type": "PLANNER_RESPONSE", "content": "1. Parse. 2. Test. Approve?"}),
            json!({"type": "GENERIC", "content": "Created At: …"}),
        ];
        let tail: String = lines.iter().map(|l| format!("{l}\n")).collect();
        let stop = json!({"conversationId": "c1", "transcriptPath": "/t.jsonl"});
        assert_eq!(
            reply("antigravity", "Stop", stop, &tail),
            Some("1. Parse. 2. Test. Approve?".into())
        );
        let working = json!({"session_id": "s1", "last_assistant_message": "x"});
        assert_eq!(
            reply("claude-code", "UserPromptSubmit", working, ""),
            None,
            "only a turn that ends"
        );
        let long = format!("{}end", "é".repeat(2000));
        let stop = json!({"session_id": "s1", "last_assistant_message": long});
        assert_eq!(reply("codex", "Stop", stop, ""), Some(long), "whole: it is a step's report");
    }

    /// A `/goal` goes on past a turn's end while its harness says so; a
    /// harness that names no place cannot tell.
    #[test]
    fn a_goal_goes_on_while_its_harness_says_so() {
        let going = |met: bool| {
            let line =
                json!({"type": "attachment", "attachment": {"type": "goal_status", "met": met}});
            let tail = format!("{line}\n{}\n", json!({"type": "assistant"}));
            let ended =
                json!({"session_id": "s1", "reason": "answer", "transcript_path": "/t.jsonl"});
            signal("claude-code")
                .goal_going("TurnComplete", &ended, &move |_| Some((0, tail.clone())))
        };
        assert_eq!(going(false), Some(true));
        assert_eq!(going(true), Some(false));
        let stop = json!({"session_id": "s1", "transcript_path": "/t.jsonl"});
        assert_eq!(signal("grok").goal_going("Stop", &stop, &|_| Some((0, String::new()))), None);
    }

    /// A lead's spawn of a native agent says the agent and its prompt, and
    /// forwards that prompt as one received; the agent's end says the agent
    /// and its last reply, and forwards nothing.
    #[test]
    fn a_native_agents_spawn_and_end_say_the_agent_its_prompt_and_its_reply() {
        let in_input = |tool: &str, input: Value| json!({"session_id": "s1", "tool_name": tool, "tool_input": input});
        let spawns = [
            (
                "claude-code",
                in_input("Agent", json!({"subagent_type": "helper", "prompt": "Count."})),
            ),
            (
                "codex",
                in_input("spawn_agent", json!({"agent_type": "helper", "message": "Count."})),
            ),
            (
                "grok",
                in_input("spawn_subagent", json!({"subagent_type": "helper", "prompt": "Count."})),
            ),
            (
                "antigravity",
                json!({"conversationId": "s1", "toolCall": {"name": "invoke_subagent",
                       "args": {"TypeName": "helper", "Role": "helper", "Prompt": "Count."}}}),
            ),
        ];
        for (name, spawn) in spawns {
            let sent = signal(name).sent(name, "PreToolUse", &spawn).unwrap();
            let said = (sent.forward.as_deref(), sent.agent.as_deref(), sent.prompt.as_deref());
            assert_eq!(said, (Some("native_spawn"), Some("helper"), Some("Count.")), "{name}");
            assert_eq!(sent.state.as_deref(), Some("working"), "{name}");
            let layers = vec!["Count.".to_string()];
            assert_eq!(forward(&sent, &Value::Null), Some(Forward::Prompt { layers }), "{name}");
            // Antigravity has no hook at a subagent's end.
            if name == "antigravity" {
                assert_eq!(
                    signal(name).row("PreToolUse", &spawn).unwrap().reply.as_deref(),
                    Some(r#"{"decision":"allow"}"#)
                );
                continue;
            }
            let ended = match name {
                // Grok's end is in the subagent's own session, as HostLab saw it (grok 1.0.77).
                "grok" => json!({"session_id": "sub1", "subagentId": "sub1",
                                 "subagentType": "helper", "lastAssistantMessage": "12 files.",
                                 "last_assistant_message": "12 files."}),
                _ => json!({"session_id": "s1", "agent_id": "a1", "agent_type": "helper",
                            "last_assistant_message": "12 files."}),
            };
            let sent = signal(name).sent(name, "SubagentStop", &ended).unwrap();
            let said = (sent.forward.as_deref(), sent.agent.as_deref(), sent.said.as_deref());
            assert_eq!(said, (Some("native_report"), Some("helper"), Some("12 files.")), "{name}");
            assert_eq!(forward(&sent, &Value::Null), None, "{name}");
        }
    }

    /// A native agent's start names it and its id; its own hooks say how it
    /// stands and are never the pane's; its end names its id: each harness
    /// as HostLab recorded it (weft-native-probe-q10: claude-code 2.1.346,
    /// codex 0.177.3, grok 1.0.106, agy 1.5.30).
    #[test]
    fn a_native_agents_start_own_hooks_and_end_name_it() {
        struct Seen {
            start: (&'static str, Value),
            own: (&'static str, Value),
            end: (&'static str, Value),
            id: &'static str,
        }
        let lead = "s1";
        let seen = [
            (
                "claude-code",
                Seen {
                    start: (
                        "SubagentStart",
                        json!({"session_id": lead, "agent_id": "a7", "agent_type": "finder"}),
                    ),
                    own: (
                        "PostToolUse",
                        json!({"session_id": lead, "agent_id": "a7", "agent_type": "finder",
                                            "tool_name": "Bash", "tool_input": {"command": "ls"}}),
                    ),
                    end: (
                        "SubagentStop",
                        json!({"session_id": lead, "agent_id": "a7", "agent_type": "finder",
                                             "last_assistant_message": "2 files."}),
                    ),
                    id: "a7",
                },
            ),
            (
                "codex",
                Seen {
                    start: (
                        "SubagentStart",
                        json!({"session_id": lead, "agent_id": "t9", "agent_type": "finder"}),
                    ),
                    own: (
                        "UserPromptSubmit",
                        json!({"session_id": lead, "agent_id": "t9", "agent_type": "finder",
                                                 "prompt": "List the files."}),
                    ),
                    end: (
                        "SubagentStop",
                        json!({"session_id": lead, "agent_id": "t9", "agent_type": "finder",
                                             "last_assistant_message": "2 files."}),
                    ),
                    id: "t9",
                },
            ),
            (
                "grok",
                Seen {
                    start: (
                        "SubagentStart",
                        json!({"session_id": lead, "subagentId": "g2", "subagentType": "finder"}),
                    ),
                    own: (
                        "PostToolUse",
                        json!({"session_id": "g2", "subagentType": "finder", "tool_name": "list_dir"}),
                    ),
                    end: (
                        "SubagentStop",
                        json!({"session_id": "g2", "subagentId": "g2", "subagentType": "finder",
                                             "last_assistant_message": "2 files."}),
                    ),
                    id: "g2",
                },
            ),
            (
                "antigravity",
                Seen {
                    start: (
                        "PostToolUse",
                        json!({"conversationId": lead, "rootConversationId": lead,
                    "toolCall": {"name": "invoke_subagent", "args": {"TypeName": "finder", "Prompt": "List."}},
                    "result": "Created the following subagent:\n{\n  \"conversationId\":  \"c2\"\n}"}),
                    ),
                    own: (
                        "PreInvocation",
                        json!({"conversationId": "c2", "rootConversationId": lead, "lastUserInput": ""}),
                    ),
                    end: (
                        "Stop",
                        json!({"conversationId": "c2", "rootConversationId": lead,
                                     "terminationReason": "NO_TOOL_CALL", "transcriptPath": "/t.jsonl"}),
                    ),
                    id: "c2",
                },
            ),
        ];
        for (name, mut h) in seen {
            // Each hook says where it ran, as every harness's does: a hook of a
            // shared server names no pane, and is placed by it.
            for (_, payload) in [&mut h.start, &mut h.own, &mut h.end] {
                match name {
                    "antigravity" => payload["workspacePaths"] = json!(["/w"]),
                    _ => payload["cwd"] = json!("/w"),
                }
            }
            let s = signal(name);
            let start = s.sent(name, h.start.0, &h.start.1).expect(name);
            assert!(start.started, "{name}");
            assert_eq!(start.agent.as_deref(), Some("finder"), "{name}");
            assert!(start.child.as_deref().is_some_and(|c| c.contains(h.id)), "{name}");
            assert!(start.state.as_deref() != Some("ready"), "{name}");

            let own = s.sent(name, h.own.0, &h.own.1).expect(name);
            assert_eq!(own.forward.as_deref(), Some("native_child"), "{name}: not the pane's");
            assert_eq!(own.child.as_deref(), Some(h.id), "{name}");
            assert_eq!((own.prompt.as_deref(), own.tool.as_deref()), (None, None), "{name}");
            assert_eq!(forward(&own, &Value::Null), None, "{name}");

            let end = s.sent(name, h.end.0, &h.end.1).expect(name);
            assert_eq!(end.forward.as_deref(), Some("native_report"), "{name}");
            assert_eq!(end.child.as_deref(), Some(h.id), "{name}");
            assert_eq!(end.state, None, "{name}: the pane's turn goes on");
            for sent in [&start, &own, &end] {
                assert_eq!(sent.workspace.as_deref(), Some("/w"), "{name} {}", sent.hook);
            }
        }
        // The lead's own hooks are the pane's, Antigravity's naming itself its root.
        let own = json!({"conversationId": lead, "rootConversationId": lead, "terminationReason": "NO_TOOL_CALL"});
        let sent = signal("antigravity").sent("antigravity", "Stop", &own).unwrap();
        assert_eq!((sent.state.as_deref(), sent.child.as_deref()), (Some("turn_ended"), None));
        // Antigravity's subagent ends with the reply its transcript holds.
        let reply = r#"{"type": "PLANNER_RESPONSE", "content": "2 files."}"#.to_string();
        let said = signal("antigravity").said(
            "Stop",
            &json!({"conversationId": "c2",
            "rootConversationId": lead, "transcriptPath": "/t.jsonl"}),
            &move |_| Some((0, reply.clone())),
        );
        assert_eq!(said.as_deref(), Some("2 files."));
    }

    /// Antigravity's subagent reports to its lead by a message of its own, as
    /// HostLab recorded it (agy 1.5.30), and may end on other words. One to
    /// another subagent, or one that failed, is no report.
    #[test]
    fn what_a_native_agent_sends_its_lead_is_its_report() {
        let sends = |to: &str, error: &str| {
            json!({"conversationId": "c2", "rootConversationId": "s1", "error": error,
                   "toolCall": {"name": "send_message",
                                "args": {"Recipient": to, "Message": "2 files."}}})
        };
        let sent =
            |payload: Value| signal("antigravity").sent("antigravity", "PostToolUse", &payload);
        let told = sent(sends("s1", "")).unwrap();
        let said = (told.forward.as_deref(), told.child.as_deref(), told.said.as_deref());
        assert_eq!(said, (Some("native_said"), Some("c2"), Some("2 files.")));
        assert_eq!(told.state, None, "its own turn goes on");
        assert_eq!(forward(&told, &Value::Null), None);
        for no_report in [sends("c3", ""), sends("s1", "no such conversation")] {
            assert_eq!(sent(no_report).unwrap().forward.as_deref(), Some("native_child"));
        }
    }

    /// Codex's newer multi-agent spawn is a native spawn too; a prompt OpenAI's
    /// models encrypt proves nothing.
    #[test]
    fn codex_s_newer_spawn_is_followed_and_a_hidden_prompt_proves_nothing() {
        let s = signal("codex");
        let spawn = |message: &str| {
            json!({"session_id": "s1", "tool_name": "collaborationspawn_agent",
            "tool_input": {"agent_type": "finder", "task_name": "finder", "message": message}})
        };
        let sent = s.sent("codex", "PreToolUse", &spawn("List.")).unwrap();
        let said = (sent.forward.as_deref(), sent.agent.as_deref(), sent.prompt.as_deref());
        assert_eq!(said, (Some("native_spawn"), Some("finder"), Some("List.")));
        let sent = s.sent("codex", "PreToolUse", &spawn("gAAAAABq_9UXR4X1q7")).unwrap();
        assert_eq!((sent.agent.as_deref(), sent.prompt.as_deref()), (Some("finder"), None));
        assert_eq!(forward(&sent, &Value::Null), None);
    }

    #[test]
    fn a_turn_the_harness_ends_on_an_error_is_failed() {
        let outcome = |name: &str, hook: &str, payload: Value| {
            signal(name).sent(name, hook, &payload).and_then(|s| s.outcome)
        };
        let failed = Some("failed".to_string());
        let ended = |reason: &str| json!({"session_id": "s1", "reason": reason, "answer": "x"});
        assert_eq!(outcome("claude-code", "TurnComplete", ended("error")), failed);
        assert_eq!(outcome("claude-code", "TurnComplete", ended("answer")), None);
        let grok = json!({"session_id": "s1", "error": "rate_limit"});
        assert_eq!(outcome("grok", "StopFailure", grok), failed);
        let agy = |why: &str| json!({"conversationId": "c1", "terminationReason": why});
        assert_eq!(outcome("antigravity", "Stop", agy("ERROR")), failed);
        assert_eq!(outcome("antigravity", "Stop", agy("NO_TOOL_CALL")), None);
    }

    #[test]
    fn every_fixture_harness_file_says_what_its_hooks_mean() {
        for name in ["claude-code", "codex", "antigravity"] {
            let s = signal(name);
            assert!(!s.on.is_empty(), "{name}");
            for row in &s.on {
                let states = ["ready", "working", "waiting", "turn_ended", "ended"];
                assert!(row.state.as_deref().is_none_or(|st| states.contains(&st)), "{row:?}");
            }
        }
    }

    /// Any harness can show a dialog of its own after it said it is ready.
    #[test]
    fn every_harness_names_the_dialog_it_may_show_after_saying_ready() {
        for name in ["claude-code", "codex", "antigravity", "grok"] {
            assert!(signal(name).gaps.contains(&Gap::Dialog), "{name}");
        }
    }

    #[test]
    fn a_harness_names_its_gaps_and_one_this_weft_does_not_know_is_read_as_none() {
        assert_eq!(signal("claude-code").gaps, [Gap::Dialog], "its hooks report every move");
        let mut table = file("claude-code")["signal"].clone();
        table["gaps"] = json!(["interrupt", "permission", "someday"]);
        let s = Signal::of(&table).expect("an unknown gap leaves the table readable");
        assert_eq!(s.gaps, [Gap::Interrupt, Gap::Permission, Gap::Unknown]);
    }

    #[test]
    fn a_row_naming_a_tool_matches_only_that_tool() {
        let s = signal("claude-code");
        let asking = json!({"session_id": "s1", "tool_name": "AskUserQuestion"});
        assert_eq!(s.row("PreToolUse", &asking).unwrap().state.as_deref(), Some("waiting"));
        let other = json!({"session_id": "s1", "tool_name": "Bash"});
        assert_eq!(s.row("PreToolUse", &other), None, "no row for another tool");
        assert_eq!(s.row("NoSuchHook", &asking), None);
        assert_eq!(s.sent("claude-code", "PreToolUse", &other), None, "nothing to send");
    }

    /// Every way a Claude Code turn ends reaches a state Weft types into: its
    /// plugin's report of any end, an API error's and an interrupt's
    /// included. Its classic Stop is not read: its plugin's report has the
    /// final text.
    #[test]
    fn a_claude_turn_ends_on_any_end_its_plugin_reports() {
        let s = signal("claude-code");
        let state = |hook: &str, extra: Value| {
            let mut p = json!({"session_id": "s1", "cwd": "/w"});
            p.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
            s.sent("claude-code", hook, &p).and_then(|m| m.state)
        };
        assert_eq!(state("Stop", json!({})), None);
        for reason in ["answer", "aborted", "refusal", "error"] {
            let got = state("TurnComplete", json!({"reason": reason}));
            assert_eq!(got.as_deref(), Some("turn_ended"), "{reason}");
        }
        assert_eq!(state("Notification", json!({"notification_type": "idle_prompt"})), None);
    }

    /// A hook from inside a sub-agent is not the pane's session: it sets no
    /// state and forwards nothing, except on a row the parent fires about it.
    #[test]
    fn a_sub_agent_s_hook_is_not_the_pane_s_unless_its_row_is_the_parent_s() {
        let s = Signal::of(&json!({
            "session": "session_id", "workspace": "cwd", "prompt": "prompt", "child": "subagentType",
            "on": [
                {"hook": "UserPromptSubmit", "state": "working", "forward": "prompt"},
                {"hook": "SessionEnd", "state": "ended"},
                {"hook": "SubagentStart", "parent": true, "forward": "prompt"},
            ],
        }))
        .expect("a [signal] that reads");
        let own = json!({"session_id": "s1", "prompt": "hello"});
        let sent = s.sent("grok", "UserPromptSubmit", &own).expect("the pane's own prompt");
        assert_eq!(sent.prompt.as_deref(), Some("hello"));
        let child = json!({"session_id": "s2", "prompt": "You are the Goal Plan Writer", "subagentType": "general-purpose"});
        assert_eq!(s.sent("grok", "UserPromptSubmit", &child), None, "a sub-agent's prompt");
        assert_eq!(
            s.sent("grok", "SessionEnd", &child),
            None,
            "a sub-agent's end is not the pane's"
        );
        let start = json!({"session_id": "s1", "subagentType": "general-purpose"});
        let sent =
            s.sent("grok", "SubagentStart", &start).expect("the parent's, about its sub-agent");
        assert_eq!((sent.session.as_str(), sent.forward.as_deref()), ("s1", Some("prompt")));
        assert!(
            Signal::of(&json!({"session": "s", "workspace": "w", "on": []}))
                .unwrap()
                .child
                .is_none()
        );
    }

    #[test]
    fn a_row_with_when_matches_only_payloads_with_those_fields() {
        let s = Signal::of(&json!({
            "session": "session_id", "workspace": "cwd",
            "on": [
                {"hook": "Notification", "when": {"notificationType": "permission_prompt"}, "state": "waiting"},
                {"hook": "Notification", "when": {"notificationType": ["elicitation_dialog", "other_dialog"]}, "state": "waiting"},
                {"hook": "Stop", "when": {"reason": "end_turn"}, "state": "turn_ended"},
            ],
        }))
        .expect("a [signal] that reads");
        let note = |kind: &str| json!({"session_id": "s1", "notificationType": kind});
        assert_eq!(
            s.row("Notification", &note("permission_prompt")).unwrap().state.as_deref(),
            Some("waiting")
        );
        assert_eq!(
            s.row("Notification", &note("elicitation_dialog")).unwrap().state.as_deref(),
            Some("waiting"),
            "one of a list"
        );
        assert_eq!(s.row("Notification", &note("idle_prompt")), None, "another notification");
        assert_eq!(s.row("Notification", &json!({"session_id": "s1"})), None, "the field missing");
        let stop = |reason: &str| json!({"session_id": "s1", "reason": reason});
        assert_eq!(s.row("Stop", &stop("end_turn")).unwrap().state.as_deref(), Some("turn_ended"));
        assert_eq!(
            s.sent("grok", "Stop", &stop("shutdown")),
            None,
            "a session's last Stop is no turn's end"
        );
    }

    #[test]
    fn only_what_signal_names_is_taken_from_the_payload() {
        let s = signal("claude-code");
        let payload = json!({
            "session_id": "s1", "cwd": "/w", "transcript_path": "/secret/transcript.jsonl",
            "hook_event_name": "PostToolUse", "tool_name": "Bash",
            "tool_input": {"command": "npm test", "description": "SECRET-INPUT"},
            "tool_response": {"stdout": "SECRET-OUT"}, "prompt": "never here"
        });
        let sent = s.sent("claude-code", "PostToolUse", &payload).unwrap();
        assert_eq!(
            sent,
            Sent {
                harness: "claude-code".into(),
                hook: "PostToolUse".into(),
                session: "s1".into(),
                workspace: Some("/w".into()),
                state: Some("working".into()),
                forward: Some("tool".into()),
                tool: Some("Bash".into()),
                command: Some("npm test".into()),
                outcome: Some("succeeded".into()),
                ..Sent::default()
            }
        );
        let wire = serde_json::to_string(&sent).unwrap();
        assert!(
            !wire.contains("SECRET") && !wire.contains("transcript") && !wire.contains("never")
        );
        let failed = s.sent("claude-code", "PostToolUseFailure", &payload).unwrap();
        assert_eq!(failed.outcome.as_deref(), Some("failed"));
    }

    #[test]
    fn a_prompt_is_taken_only_where_its_row_forwards_it() {
        let s = signal("claude-code");
        let payload = json!({"session_id": "s1", "cwd": "/w", "prompt": "/rf:ask fix it"});
        let asked = s.sent("claude-code", "UserPromptSubmit", &payload).unwrap();
        assert_eq!(asked.prompt.as_deref(), Some("/rf:ask fix it"));
        let stopped = s.sent("claude-code", "TurnComplete", &payload).unwrap();
        assert_eq!((stopped.prompt, stopped.state.as_deref()), (None, Some("turn_ended")));
        let ended = s.sent("claude-code", "SessionEnd", &payload).unwrap();
        assert_eq!(ended.state.as_deref(), Some("ended"));
    }

    #[test]
    fn a_row_that_forwards_no_tool_sends_no_tool() {
        // Codex's PostToolUse looks for a goal it received,
        // never at the tool: a failed command also arrives there.
        let s = signal("codex");
        let payload = json!({"session_id": "c1", "cwd": "/w", "tool_name": "shell",
                             "tool_input": {"command": "npm test"}});
        let sent = s.sent("codex", "PostToolUse", &payload).unwrap();
        assert_eq!((sent.tool, sent.command, sent.prompt), (None, None, None));
        assert_eq!(sent.forward.as_deref(), Some("prompt"));
    }

    #[test]
    fn a_list_is_its_first_entry_and_a_reply_is_the_rows_or_the_tables() {
        let s = signal("antigravity");
        let payload = json!({"conversationId": "a1", "workspacePaths": ["/w", "/other"]});
        let sent = s.sent("antigravity", "Stop", &payload).unwrap();
        assert_eq!((sent.session.as_str(), sent.workspace.as_deref()), ("a1", Some("/w")));
        assert_eq!(s.reply("Stop", &payload), Some("{}"));
        assert_eq!(s.reply("PreToolUse", &payload), Some(r#"{"decision":"allow"}"#));
        assert_eq!(s.reply("NoSuchHook", &payload), Some("{}"), "the table's, with no row");
        assert_eq!(signal("claude-code").reply("Stop", &payload), None);
    }

    #[test]
    fn a_typed_prompt_is_forwarded_byte_for_byte_and_a_state_never() {
        let s = signal("claude-code");
        let typed = "/rf:ask fix the login bug\n  with spaces  ";
        let payload = json!({"session_id": "s1", "cwd": "/w", "prompt": typed});
        let sent = s.sent("claude-code", "UserPromptSubmit", &payload).unwrap();
        let f = forward(&sent, &json!(null)).expect("a prompt goes");
        assert_eq!(f, Forward::Prompt { layers: vec![typed.to_string()] });
        let stopped = s.sent("claude-code", "TurnComplete", &payload).unwrap();
        assert_eq!(forward(&stopped, &json!(null)), None, "a turn state is never forwarded");
    }

    /// A long paste comes back inside the harness's own tags: it is
    /// forwarded as it was typed, so whatever compares it compares the words.
    #[test]
    fn a_pasted_prompt_is_forwarded_as_typed_without_its_harness_tags() {
        let s = signal("claude-code");
        let pasted = "\n\n<pasted_content id=\"f319\">\n[weave demo] 1 updates\n- scout finished\n\
                      </pasted_content id=\"f319\">\n";
        let payload = json!({"session_id": "s1", "cwd": "/w", "prompt": pasted});
        let sent = s.sent("claude-code", "UserPromptSubmit", &payload).unwrap();
        assert_eq!(sent.prompt.as_deref(), Some("[weave demo] 1 updates\n- scout finished"));
        let typed =
            "Is it fixed?\n\n<pasted_content id=\"3082\">\nlog\n</pasted_content id=\"3082\">";
        let payload = json!({"session_id": "s1", "cwd": "/w", "prompt": typed});
        let sent = s.sent("claude-code", "UserPromptSubmit", &payload).unwrap();
        assert_eq!(sent.prompt.as_deref(), Some("Is it fixed?\n\nlog"), "a paste after words");
    }

    #[test]
    fn a_tool_is_forwarded_only_when_the_profile_names_it() {
        let s = signal("claude-code");
        let observe = json!({"delivery_tool": "EnterPlanMode", "shell_tool": "Bash"});
        let ran = |tool: &str, hook: &str| {
            let payload = json!({"session_id": "s1", "cwd": "/w", "tool_name": tool,
                                 "tool_input": {"command": "npm test"}});
            s.sent("claude-code", hook, &payload).unwrap()
        };
        let tool = |tool: &str, outcome: &str, command: Option<&str>| Forward::Tool {
            tool: tool.into(),
            outcome: outcome.into(),
            command: command.map(str::to_string),
        };
        let shell = forward(&ran("Bash", "PostToolUseFailure"), &observe).expect("the shell tool");
        assert_eq!(shell, tool("Bash", "failed", Some("npm test")));
        let plan = forward(&ran("EnterPlanMode", "PostToolUse"), &observe).expect("delivery");
        assert_eq!(plan, tool("EnterPlanMode", "succeeded", Some("npm test")));
        assert_eq!(forward(&ran("Write", "PostToolUse"), &observe), None, "another tool");
        assert_eq!(forward(&ran("Bash", "PostToolUse"), &json!({})), None, "a profile naming none");
    }

    /// A harness whose hooks carry no prompt but name a file holding it:
    /// `prompt` as a table. Only the file's last line is read, and only when
    /// its fields are `last`'s; `field` is its text, cut by `between`.
    fn from_a_file() -> Signal {
        Signal::of(&json!({
            "session": "id", "workspace": "dir",
            "prompt": {"file": "log.path", "last": {"kind": "typed"}, "field": "body.text",
                       "between": ["<said>\n", "\n</said>"]},
            "on": [{"hook": "Began", "state": "working", "forward": "prompt"},
                   {"hook": "Ended", "state": "turn_ended"}]
        }))
        .expect("a [signal] whose prompt is in a file")
    }

    /// The prompt `hook` gives when the file the payload names ends with
    /// `tail`.
    fn read(s: &Signal, hook: &str, payload: &Value, tail: &str) -> Option<String> {
        let end = |_: &str| Some((0, tail.to_string()));
        s.prompt_in(hook, payload, &end, &|_| None).map(|r| r.text)
    }

    #[test]
    fn a_prompt_can_be_the_last_line_of_a_file_the_payload_names() {
        let s = from_a_file();
        let payload = json!({"id": "s1", "dir": "/w", "log": {"path": "/h/log.jsonl"}});
        let asked = std::cell::RefCell::new(Vec::new());
        let end = |p: &str| {
            asked.borrow_mut().push(p.to_string());
            None
        };
        s.prompt_in("Began", &payload, &end, &|_| None);
        assert_eq!(*asked.borrow(), ["/h/log.jsonl"], "the file the payload names");
        let typed = "/rf:ask fix it — now\n  with lines  ";
        let line = |kind: &str, text: &str| {
            json!({"kind": kind, "body": {"text": format!("<said>\n{text}\n</said>\n<meta>9:00</meta>")}})
                .to_string()
        };
        let tail = format!("{}\n{}\n", line("answer", "earlier"), line("typed", typed));
        assert_eq!(read(&s, "Ended", &payload, &tail), None, "its row forwards nothing");
        assert_eq!(
            read(&s, "Began", &payload, &tail).as_deref(),
            Some(typed),
            "byte for byte, between the markers"
        );
        let sent = s.sent("made-up", "Began", &payload).unwrap();
        assert_eq!(
            (sent.prompt, sent.forward.as_deref()),
            (None, Some("prompt")),
            "read by weft signal"
        );
    }

    #[test]
    fn a_file_prompt_is_none_unless_its_last_line_is_one() {
        let s = from_a_file();
        let payload = json!({"id": "s1", "dir": "/w", "log": {"path": "/h/log.jsonl"}});
        let typed =
            json!({"kind": "typed", "body": {"text": "<said>\nhello\n</said>"}}).to_string();
        let tool = json!({"kind": "tool", "body": {"text": "ran"}}).to_string();
        assert_eq!(
            read(&s, "Began", &payload, &format!("{typed}\n{tool}\n")),
            None,
            "a later step: no new prompt"
        );
        let unmarked = json!({"kind": "typed", "body": {"text": "no markers"}}).to_string();
        assert_eq!(read(&s, "Began", &payload, &unmarked), None, "markers named and absent");
        assert_eq!(read(&s, "Began", &payload, "not json\n"), None);
        assert_eq!(read(&s, "Began", &payload, ""), None);
        let plain = Signal::of(&json!({"session": "id", "workspace": "dir",
            "prompt": {"file": "f", "last": {"kind": "typed"}, "field": "body.text"},
            "on": [{"hook": "Began", "forward": "prompt"}]}))
        .unwrap();
        assert_eq!(
            read(&plain, "Began", &json!({"f": "/f"}), &format!("{typed}\n")).as_deref(),
            Some("<said>\nhello\n</said>")
        );
        assert_eq!(
            read(&signal("claude-code"), "UserPromptSubmit", &json!({"session_id": "s"}), &typed),
            None,
            "a payload-path prompt: no file is read"
        );
    }

    /// The Antigravity fixture's transcript, as agy 1.3.2 writes it (probe A,
    /// `probe-agy-ab`): a typed prompt, then a tool step.
    #[test]
    fn a_transcript_line_gives_the_typed_prompt_once() {
        let s = signal("antigravity");
        let payload =
            json!({"conversationId": "a1", "workspacePaths": ["/w"], "transcriptPath": "/t.jsonl"});
        let typed = json!({"step_index": 0, "source": "USER_EXPLICIT", "type": "USER_INPUT", "status": "DONE",
            "content": "<USER_REQUEST>\n/rf:ask Plan it.\n</USER_REQUEST>\n<ADDITIONAL_METADATA>\nThe current local time is: 2026-10-09T09:24:12Z.\n</ADDITIONAL_METADATA>"});
        let step = json!({"step_index": 2, "source": "MODEL", "type": "GENERIC", "status": "DONE", "content": "Created file"});
        assert_eq!(
            read(&s, "PreInvocation", &payload, &format!("{typed}\n")).as_deref(),
            Some("/rf:ask Plan it.")
        );
        assert_eq!(
            read(&s, "PreInvocation", &payload, &format!("{typed}\n{step}\n")),
            None,
            "a later invocation of the same turn"
        );
    }

    /// A made-up harness that records some prompts only in its transcript:
    /// a list of places, the payload's first, then the newest matching line
    /// of the transcript, whose text may name a file holding the prompt.
    fn in_several_places() -> Signal {
        Signal::of(&json!({
            "session": "id", "workspace": "dir",
            "prompt": ["said", {"file": "log", "newest": true, "last": {"kind": "goal"},
                                "field": "goal.text", "names_file": ["kept at: ", ". Read it"]}],
            "on": [{"hook": "Submitted", "state": "working", "forward": "prompt"},
                   {"hook": "Done", "state": "turn_ended", "forward": "prompt"},
                   {"hook": "Began", "state": "ready"}]
        }))
        .expect("a [signal] with several places")
    }

    /// A transcript, read from offset 100, with a goal, then steps after it.
    fn transcript(goal: &str) -> (u64, String) {
        let line = |v: Value| format!("{v}\n");
        let text = [
            line(json!({"kind": "typed", "text": "earlier"})),
            line(json!({"kind": "goal", "goal": {"text": goal}})),
            line(json!({"kind": "step", "text": "ran a tool"})),
            line(json!({"kind": "tokens", "n": 9})),
        ]
        .concat();
        (100, text)
    }

    #[test]
    fn the_payload_is_the_first_place_and_the_transcript_the_next() {
        let s = in_several_places();
        let typed = json!({"id": "s1", "dir": "/w", "said": "fix it", "log": "/t.jsonl"});
        let got = s.prompt_in("Submitted", &typed, &|_| None, &|_| None).expect("from the payload");
        assert_eq!((got.text.as_str(), got.key), ("fix it", None));
        let ended = json!({"id": "s1", "dir": "/w", "log": "/t.jsonl"});
        let tail = |p: &str| (p == "/t.jsonl").then(|| transcript("ship the endpoint"));
        let got = s.prompt_in("Done", &ended, &tail, &|_| None).expect("from the transcript");
        assert_eq!(got.text, "ship the endpoint", "the newest goal line, not the last line");
        let first = transcript("x").1.lines().next().unwrap().len() as u64 + 1;
        assert_eq!(got.key, Some(format!("/t.jsonl:{}", 100 + first)), "where it was read");
        assert_eq!(
            s.prompt_in("Began", &ended, &tail, &|_| None),
            None,
            "its row forwards nothing"
        );
    }

    #[test]
    fn a_text_that_names_a_file_is_that_files_bytes() {
        let s = in_several_places();
        let ended = json!({"id": "s1", "dir": "/w", "log": "/t.jsonl"});
        let tail = |_: &str| Some(transcript("kept at: /a/pasted.txt. Read it first."));
        let whole = |p: &str| (p == "/a/pasted.txt").then(|| "a long prompt\nof lines".to_string());
        let got = s.prompt_in("Done", &ended, &tail, &whole).expect("the named file");
        assert_eq!(got.text, "a long prompt\nof lines");
        let gone = |_: &str| None;
        assert_eq!(s.prompt_in("Done", &ended, &tail, &gone), None, "named and unreadable");
        let plain = |_: &str| Some(transcript("no file named here"));
        let got = s.prompt_in("Done", &ended, &plain, &gone).expect("a text naming no file");
        assert_eq!(got.text, "no file named here");
    }

    #[test]
    fn without_newest_only_the_last_line_counts() {
        let s = from_a_file();
        let payload = json!({"id": "s1", "dir": "/w", "log": {"path": "/h/log.jsonl"}});
        let line = json!({"kind": "typed", "body": {"text": "<said>\nhi\n</said>"}}).to_string();
        let step = json!({"kind": "tool", "body": {"text": "ran"}}).to_string();
        let last = |_: &str| Some((0, format!("{line}\n")));
        let got = s.prompt_in("Began", &payload, &last, &|_| None).map(|r| r.text);
        assert_eq!(got.as_deref(), Some("hi"));
        let later = |_: &str| Some((0, format!("{line}\n{step}\n")));
        assert_eq!(s.prompt_in("Began", &payload, &later, &|_| None), None, "a later step");
    }

    /// The Codex fixture's transcript, as codex 0.162.0 writes a `/goal`
    /// (HostLab probe goal-hooks): the goal line, then the goal turn's lines;
    /// a long paste is a file the objective names.
    #[test]
    fn a_codex_goal_is_read_from_its_transcript() {
        let s = signal("codex");
        let payload = json!({"session_id": "c1", "cwd": "/w", "transcript_path": "/r.jsonl",
            "turn_id": "t2", "hook_event_name": "Stop", "last_assistant_message": "ok"});
        let goal = |objective: &str| {
            json!({"timestamp": "2026-10-10T14:26:55.065Z", "type": "event_msg",
            "payload": {"type": "thread_goal_updated", "threadId": "c1",
                        "goal": {"threadId": "c1", "objective": objective, "status": "active"}}})
        };
        let after = [
            json!({"type": "event_msg", "payload": {"type": "task_started", "turn_attribution": {"turn_trigger": "goal"}}}),
            json!({"type": "response_item", "payload": {"type": "message", "role": "assistant", "content": []}}),
            json!({"type": "event_msg", "payload": {"type": "token_count"}}),
        ]
        .map(|v| format!("{v}\n"))
        .concat();
        let short = format!("{}\n{after}", goal("Reply with the single word ok."));
        let end = |_: &str| Some((0, short.clone()));
        let got = s.prompt_in("Stop", &payload, &end, &|_| None).expect("the goal line");
        assert_eq!(got.text, "Reply with the single word ok.");
        let named = "pasted text file: /h/.codex/attachments/a1/pasted-text-1.txt. Read this file before continuing.";
        let long = format!("{}\n{after}", goal(named));
        let end = |_: &str| Some((0, long.clone()));
        let whole = |p: &str| {
            (p == "/h/.codex/attachments/a1/pasted-text-1.txt").then(|| "the pasted prompt".into())
        };
        let got = s.prompt_in("PostToolUse", &payload, &end, &whole).expect("the file it names");
        assert_eq!(got.text, "the pasted prompt");
        let typed = json!({"session_id": "c1", "cwd": "/w", "transcript_path": "/r.jsonl", "prompt": "fix it"});
        let got = s.prompt_in("UserPromptSubmit", &typed, &end, &whole).expect("typed");
        assert_eq!((got.text.as_str(), got.key), ("fix it", None), "the payload first");
    }

    /// The Grok fixture's transcript, as grok 1.0.67 writes a `/goal`
    /// (HostLab probe grok-goal): no prompt hook in its own session, a
    /// goal_updated line, then the session's SubagentStart for the goal's
    /// planner, which reads it; the planner's own prompt is not the pane's.
    #[test]
    fn a_grok_goal_is_read_from_its_transcript_when_its_planner_starts() {
        let s = signal("grok");
        let start = json!({"session_id": "g1", "cwd": "/w", "transcript_path": "/u.jsonl",
            "subagentType": "general-purpose", "hook_event_name": "SubagentStart"});
        let goal = json!({"timestamp": 1792678781, "method": "_x.ai/session/update",
            "params": {"sessionId": "g1", "update": {"sessionUpdate": "goal_updated",
                       "objective": "[goal-short] Reply with the single word ok.", "status": "active"}}});
        let other = json!({"method": "session/update", "params": {"update": {"sessionUpdate": "agent_thought_chunk"}}});
        let file = format!("{goal}\n{other}\n");
        let end = |_: &str| Some((0, file.clone()));
        let sent = s.sent("grok", "SubagentStart", &start).expect("the session's own hook");
        assert_eq!((sent.session.as_str(), sent.forward.as_deref()), ("g1", Some("prompt")));
        let got = s.prompt_in("SubagentStart", &start, &end, &|_| None).expect("the goal line");
        assert_eq!(got.text, "[goal-short] Reply with the single word ok.");
        let planner = json!({"session_id": "g2", "cwd": "/w", "prompt": "You are the Goal Plan Writer",
            "subagentType": "general-purpose"});
        let own = s.sent("grok", "UserPromptSubmit", &planner).expect("the planner's own hook");
        let said = (own.forward.as_deref(), own.prompt.as_deref(), own.child.as_deref());
        assert_eq!(said, (Some("native_child"), None, Some("g2")), "the planner's, not the pane's");
    }

    /// The Claude Code fixture's transcript, as claude-code 2.1.296 writes a
    /// long `/goal` (HostLab, ringframe-ask-ledger-q42): its prompt hook says
    /// `Goal set: <objective>`, and the transcript keeps the objective whole
    /// in a goal_status line, written again on every turn the goal is set.
    /// Every place is read: the hook's text first, then the transcript's.
    #[test]
    fn every_place_a_claude_goal_is_recorded_is_read_in_order() {
        let s = signal("claude-code");
        let status = |condition: &str| {
            json!({"type": "attachment", "attachment": {"type": "goal_status", "met": false,
                   "sentinel": true, "condition": condition}})
        };
        let snapshot = json!({"type": "file-history-snapshot"});
        let objective = "[command-3500] Reply with the single word ok.\nEnd of the prompt.";
        let tail = [status("an older goal"), status(objective), snapshot]
            .map(|v| format!("{v}\n"))
            .concat();
        let end = |_: &str| Some((0, tail.clone()));
        let said = |prompt: &str| {
            json!({"session_id": "c1", "cwd": "/w", "transcript_path": "/r.jsonl",
                   "hook_event_name": "UserPromptSubmit", "prompt": prompt})
        };
        let host = format!("Goal set: {objective}");
        let got = s.received_in("UserPromptSubmit", &said(&host), &end, &|_| None);
        let texts: Vec<&str> = got.iter().map(|r| r.text.as_str()).collect();
        assert_eq!(
            texts,
            [host.as_str(), objective],
            "the hook's words, then the newest goal line"
        );
        assert_eq!(got[0].key, None);
        assert!(got[1].key.is_some(), "a line is forwarded once");
        let got = s.prompt_in("UserPromptSubmit", &said("fix it"), &end, &|_| None).expect("typed");
        assert_eq!(
            (got.text.as_str(), got.key),
            ("fix it", None),
            "the received prompt is the first"
        );
        let none = |_: &str| None;
        let got = s.received_in("UserPromptSubmit", &said("fix it"), &none, &|_| None);
        assert_eq!(got.len(), 1, "an unreadable transcript is no place");
    }

    #[test]
    fn the_other_records_go_to_ringframe_as_layers_after_the_received_prompt() {
        let sent = |also: Vec<Received>| Sent {
            harness: "claude-code".into(),
            hook: "UserPromptSubmit".into(),
            session: "c1".into(),
            forward: Some("prompt".into()),
            prompt: Some("Goal set: ship it".into()),
            also,
            ..Sent::default()
        };
        let one = forward(&sent(vec![]), &Value::Null).expect("a prompt");
        assert_eq!(one, Forward::Prompt { layers: vec!["Goal set: ship it".into()] });
        let two = forward(
            &sent(vec![Received { text: "ship it".into(), key: Some("/r:9".into()) }]),
            &Value::Null,
        )
        .expect("a prompt");
        assert_eq!(
            two,
            Forward::Prompt { layers: vec!["Goal set: ship it".into(), "ship it".into()] }
        );
    }

    #[test]
    fn a_codex_question_that_does_not_stop_the_turn_is_pending_until_answered() {
        let s = signal("codex");
        let payload = json!({"session_id": "c1", "cwd": "/w", "transcript_path": "/r.jsonl"});
        // As Codex 0.162.1 records them: the question, the call's output, and
        // later the person's answer naming the call.
        let asked = |id: &str| {
            json!({"type": "event_msg", "payload": {"type": "item_completed", "thread_id": "c1",
                "item": {"type": "AgentMessage", "id": id, "phase": "final_answer", "delivery": "async",
                         "content": [{"type": "Text", "text": "Red or blue?"}],
                         "questions": [{"title": "Red or blue?", "options": null}]}}})
        };
        let accepted = |id: &str| {
            json!({"type": "response_item", "payload": {"type": "function_call_output", "call_id": id,
                "output": "{\"accepted\":true}"}})
        };
        let answer = |id: &str| {
            let reply = format!(
                "<send_user_message_question_reply>\n[{{\"answer\":\"blue\",\"question\":\"Red or blue?\",\"questionItemId\":\"[\\\"request_user_input_async\\\",\\\"{id}\\\",0]\"}}]\n</send_user_message_question_reply>"
            );
            json!({"type": "response_item", "payload": {"type": "message", "role": "user",
                "content": [{"type": "input_text", "text": reply}]}})
        };
        let typed = json!({"type": "event_msg", "payload": {"type": "item_completed",
            "item": {"type": "UserMessage", "content": [{"type": "text", "text": "carry on"}]}}});
        let replied = |id: &str| {
            json!({"type": "event_msg", "payload": {"type": "item_completed",
                "item": {"type": "UserMessage", "content": [{"type": "text",
                    "text": format!("<send_user_message_question_reply>\n[{{\"questionItemId\":\"[\\\"request_user_input_async\\\",\\\"{id}\\\",0]\"}}]")}]}}})
        };
        let file = |lines: &[Value]| lines.iter().map(|v| format!("{v}\n")).collect::<String>();
        let at = |text: String| s.asking(&payload, &move |_| Some((0, text.clone())));

        assert_eq!(at(file(&[asked("call_a"), accepted("call_a")])), Some(true), "asked");
        assert_eq!(
            at(file(&[asked("call_a"), typed.clone()])),
            Some(false),
            "the person typed past it"
        );
        assert_eq!(at(file(&[typed.clone(), asked("call_a")])), Some(true), "typed before it");
        assert_eq!(
            at(file(&[asked("call_a"), asked("call_b"), replied("call_a")])),
            Some(true),
            "an answer is not typing past the others"
        );
        assert_eq!(at(file(&[asked("call_a"), answer("call_a")])), Some(false), "answered");
        assert_eq!(
            at(file(&[asked("call_a"), asked("call_b"), answer("call_a")])),
            Some(true),
            "one of two answered"
        );
        assert_eq!(at(file(&[answer("call_a"), asked("call_a")])), Some(true), "asked again after");
        assert_eq!(at(file(&[accepted("call_a")])), Some(false), "nothing asked");
        // A harness without the table, or a payload naming no file, reads none.
        assert_eq!(signal("claude-code").asking(&payload, &|_| Some((0, String::new()))), None);
        assert_eq!(s.asking(&json!({"session_id": "c1"}), &|_| Some((0, String::new()))), None);
    }

    /// Grok Build's hooks, as 1.0.52 sends them: both namings, `/plan <text>`
    /// arriving as `<text>`, a plan's approval only as a notification, and a
    /// closing session's `Stop` that ends no turn.
    #[test]
    fn grok_hooks_read_as_its_harness_file_says() {
        let s = signal("grok");
        let base = json!({"hookEventName": "x", "sessionId": "g1", "session_id": "g1", "cwd": "/w", "workspaceRoot": "/w/"});
        let with = |extra: Value| {
            let mut p = base.clone();
            p.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
            p
        };
        let state =
            |hook: &str, extra: Value| s.sent("grok", hook, &with(extra)).and_then(|m| m.state);
        assert_eq!(state("SessionStart", json!({"source": "new"})).as_deref(), Some("ready"));
        let typed = s
            .sent("grok", "UserPromptSubmit", &with(json!({"prompt": "Write a one-line plan."})))
            .unwrap();
        assert_eq!(
            (typed.state.as_deref(), typed.prompt.as_deref()),
            (Some("working"), Some("Write a one-line plan."))
        );
        assert_eq!(
            state("PreToolUse", json!({"tool_name": "ask_user_question"})).as_deref(),
            Some("waiting")
        );
        assert_eq!(state("PreToolUse", json!({"tool_name": "run_terminal_command"})), None);
        assert_eq!(
            state("Notification", json!({"notificationType": "permission_prompt"})).as_deref(),
            Some("waiting")
        );
        assert_eq!(state("Notification", json!({"notificationType": "idle_prompt"})), None);
        let ran = s.sent("grok", "PostToolUse", &with(json!({"tool_name": "run_terminal_command", "tool_input": {"command": "echo hi"}}))).unwrap();
        assert_eq!(
            (ran.tool.as_deref(), ran.command.as_deref(), ran.outcome.as_deref()),
            (Some("run_terminal_command"), Some("echo hi"), Some("succeeded"))
        );
        assert_eq!(state("Stop", json!({"reason": "end_turn"})).as_deref(), Some("turn_ended"));
        assert_eq!(
            state("StopCancelled", json!({"reason": "user_interrupt"})).as_deref(),
            Some("turn_ended")
        );
        assert_eq!(state("SessionEnd", json!({"reason": "shutdown"})).as_deref(), Some("ended"));
        assert_eq!(
            state("Stop", json!({"reason": "shutdown"})),
            None,
            "the Stop after SessionEnd ends no turn"
        );
    }

    #[test]
    fn a_payload_with_no_session_sends_nothing() {
        let s = signal("claude-code");
        assert_eq!(s.sent("claude-code", "TurnComplete", &json!({"cwd": "/w"})), None);
        assert_eq!(s.sent("claude-code", "TurnComplete", &json!({"session_id": ""})), None);
        assert_eq!(s.sent("claude-code", "TurnComplete", &json!("not an object")), None);
    }

    /// A subagent that spawns its own, with the words its step file holds,
    /// is no lead: its spawn is its own hook, never a spawn that proves or
    /// ties a team's step.
    /// The lead's follow-up to a subagent it started, and its stop of one,
    /// as each harness's hooks carried them in HostLab (claude-code 2.1.346,
    /// codex 0.177.3, grok 1.0.106): the subagent each names, and the prompt
    /// a follow-up hands it. A subagent's tool hook says what it read.
    #[test]
    fn a_lead_s_follow_up_and_stop_name_their_subagent() {
        let lead = "s1";
        let line =
            "Weft step ask_2: read /w/.fab7/weft/weave/t/steps/ask_2.md and do what it says.";
        let tool = |name: &str, input: Value| json!({"session_id": lead, "cwd": "/w", "tool_name": name, "tool_input": input});
        let cases = [
            (
                "claude-code",
                Some((
                    "PreToolUse",
                    tool("SendMessage", json!({"to": "a687f3", "message": line, "summary": "s"})),
                    "a687f3",
                )),
                ("PostToolUse", tool("TaskStop", json!({"task_id": "a49f5a"})), "a49f5a"),
                (
                    "PostToolUse",
                    json!({"session_id": lead, "cwd": "/w", "agent_id": "a687f3", "agent_type": "finder",
                                   "tool_name": "Read", "tool_input": {"file_path": "/w/.fab7/weft/weave/t/steps/ask_2.md"}}),
                ),
            ),
            (
                "codex",
                Some((
                    "PreToolUse",
                    tool(
                        "collaborationfollowup_task",
                        json!({"target": "/root/finder", "message": line}),
                    ),
                    "/root/finder",
                )),
                (
                    "PostToolUse",
                    tool("collaborationinterrupt_agent", json!({"target": "/root/sleeper"})),
                    "/root/sleeper",
                ),
                (
                    "PostToolUse",
                    json!({"session_id": lead, "cwd": "/w", "agent_id": "01a276", "agent_type": "finder",
                                   "tool_name": "Bash", "tool_input": {"command": "cat .fab7/weft/weave/t/steps/ask_2.md"}}),
                ),
            ),
            // Grok resumes a subagent with a spawn (`resume_from`): its line proves it as any spawn's.
            (
                "grok",
                None,
                (
                    "PostToolUse",
                    tool("kill_command_or_subagent", json!({"task_id": "01a276-4147"})),
                    "01a276-4147",
                ),
                (
                    "PostToolUse",
                    json!({"session_id": "g2", "cwd": "/w", "subagentType": "finder", "tool_name": "read_file",
                                   "tool_input": {"target_file": "/w/.fab7/weft/weave/t/steps/ask_2.md"}}),
                ),
            ),
        ];
        // Antigravity's subagent reads its step (agy, HostLab 2026-12-16).
        let agy = json!({"conversationId": "c2", "rootConversationId": lead, "workspacePaths": ["/w"],
                         "toolCall": {"name": "read_file", "args": {"Path": "/w/.fab7/weft/weave/t/steps/ask_2.md"}}});
        let sent =
            signal("antigravity").sent("antigravity", "PostToolUse", &agy).expect("antigravity");
        assert_eq!(sent.forward.as_deref(), Some("native_child"));
        assert!(sent.command.as_deref().is_some_and(|c| c.ends_with("steps/ask_2.md")), "{sent:?}");
        // Its lead hands it another prompt; it answers its lead by the same
        // tool, which is its own hook (agy, HostLab 2026-12-15).
        let message = |from: &str, to: &str| {
            json!({"conversationId": from, "rootConversationId": lead,
            "workspacePaths": ["/w"], "result": format!("Message sent to \"{to}\"."),
            "toolCall": {"name": "send_message", "args": {"Message": line, "Recipient": to}}})
        };
        let agy = signal("antigravity");
        let sent = agy.sent("antigravity", "PostToolUse", &message(lead, "c2")).unwrap();
        assert_eq!(sent.forward.as_deref(), Some("native_follow"));
        assert_eq!((sent.child.as_deref(), sent.prompt.as_deref()), (Some("c2"), Some(line)));
        let sent = agy.sent("antigravity", "PostToolUse", &message("c2", lead)).unwrap();
        assert_eq!(sent.forward.as_deref(), Some("native_child"));
        assert_eq!(sent.child.as_deref(), Some("c2"));
        // Its lead kills one by its conversation; listing them stops none
        // (agy 1.5.30, HostLab 2026-12-15).
        let manage = |args: Value| {
            json!({"conversationId": lead, "rootConversationId": lead, "workspacePaths": ["/w"],
            "toolCall": {"name": "manage_subagents", "args": args}})
        };
        let kill = manage(json!({"Action": "kill", "ConversationIds": ["c2"]}));
        let sent = agy.sent("antigravity", "PostToolUse", &kill).unwrap();
        assert_eq!(sent.forward.as_deref(), Some("native_stop"));
        assert_eq!(sent.child.as_deref(), Some("c2"));
        let list = agy.sent("antigravity", "PostToolUse", &manage(json!({"Action": "list"})));
        assert_eq!(list.unwrap().forward, None);
        for (name, follow, stop, read) in cases {
            let s = signal(name);
            if let Some((hook, payload, target)) = follow {
                let sent = s.sent(name, hook, &payload).expect(name);
                assert_eq!(sent.forward.as_deref(), Some("native_follow"), "{name}");
                assert_eq!(
                    (sent.child.as_deref(), sent.prompt.as_deref()),
                    (Some(target), Some(line)),
                    "{name}"
                );
                assert_eq!(forward(&sent, &Value::Null), None, "{name}: no prompt for RingFrame");
            }
            let (hook, payload, target) = stop;
            let sent = s.sent(name, hook, &payload).expect(name);
            assert_eq!(sent.forward.as_deref(), Some("native_stop"), "{name}");
            assert_eq!(sent.child.as_deref(), Some(target), "{name}");
            assert_eq!(forward(&sent, &Value::Null), None, "{name}");
            let (hook, payload) = read;
            let sent = s.sent(name, hook, &payload).expect(name);
            assert_eq!(sent.forward.as_deref(), Some("native_child"), "{name}");
            assert!(
                sent.command.as_deref().is_some_and(|c| c.contains("steps/ask_2.md")),
                "{name}: {sent:?}"
            );
        }
    }

    #[test]
    fn a_subagent_s_own_spawn_is_never_the_lead_s() {
        let line = "Weft step ask_01ABC: read /w/.fab7/weft/weave/t/steps/ask_01ABC.md and do it.";
        let nested = [
            (
                "claude-code",
                json!({"session_id": "lead", "cwd": "/w", "agent_id": "a7", "agent_type": "finder",
                       "tool_name": "Agent",
                       "tool_input": {"subagent_type": "finder", "prompt": line}}),
            ),
            (
                "codex",
                json!({"session_id": "lead", "cwd": "/w", "agent_id": "a7", "agent_type": "finder",
                       "tool_name": "spawn_agent",
                       "tool_input": {"agent_type": "finder", "message": line}}),
            ),
            (
                "grok",
                json!({"session_id": "sub", "cwd": "/w", "subagentType": "finder",
                       "tool_name": "spawn_subagent",
                       "tool_input": {"subagent_type": "finder", "prompt": line}}),
            ),
            (
                "antigravity",
                json!({"conversationId": "c2", "rootConversationId": "lead",
                       "workspacePaths": ["/w"],
                       "toolCall": {"name": "invoke_subagent",
                                    "args": {"TypeName": "finder", "Prompt": line}}}),
            ),
        ];
        for (name, payload) in nested {
            let sent = signal(name).sent(name, "PreToolUse", &payload).expect(name);
            assert_eq!(sent.forward.as_deref(), Some("native_child"), "{name}");
            assert_eq!(sent.prompt, None, "{name}: no words that could prove a step");
        }
    }
}
