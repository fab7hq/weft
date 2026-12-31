//! What is asked of a session, a team or the voice service.

use super::*;

/// What a client asks of Voice.
#[derive(Clone, PartialEq)]
pub enum VoiceAct {
    Look,
    /// Download this pack, by its id.
    Add(String),
    /// Take it off, or stop its download.
    Remove(String),
    /// Keep this key for the service, or none.
    Key(Option<String>),
    /// Send the service a second of quiet.
    Test,
    /// The person speaks: what is heard comes as [`Event::Heard`], to this
    /// client alone.
    Listen,
    /// What they said since, 16-bit mono at 16 kHz.
    Sound {
        listening: u64,
        sound: Vec<u8>,
    },
    /// They stopped: the rest is read.
    Stop {
        listening: u64,
    },
    /// Nothing more of it is wanted.
    Drop {
        listening: u64,
    },
}

/// A key is never written where a call is.
impl std::fmt::Debug for VoiceAct {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut shown = self.json();
        if let Some(key) = shown.get_mut("key").filter(|k| !k.is_null()) {
            *key = json!("…");
        }
        write!(f, "VoiceAct{shown}")
    }
}

impl VoiceAct {
    pub(super) fn json(&self) -> Value {
        match self {
            VoiceAct::Look => json!({"act": "look"}),
            VoiceAct::Add(pack) => json!({"act": "add", "pack": pack}),
            VoiceAct::Remove(pack) => json!({"act": "remove", "pack": pack}),
            VoiceAct::Key(key) => json!({"act": "key", "key": key}),
            VoiceAct::Test => json!({"act": "test"}),
            VoiceAct::Listen => json!({"act": "listen"}),
            VoiceAct::Sound { listening, sound } => {
                json!({"act": "sound", "listening": listening, "sound": b64(sound)})
            }
            VoiceAct::Stop { listening } => json!({"act": "stop", "listening": listening}),
            VoiceAct::Drop { listening } => json!({"act": "drop", "listening": listening}),
        }
    }

    /// The act of what a client sent.
    pub fn of(p: &Value) -> Option<Self> {
        let s = |k: &str| p.get(k).and_then(Value::as_str).map(str::to_string);
        let listening = || p.get("listening").and_then(Value::as_u64);
        Some(match s("act")?.as_str() {
            "look" => VoiceAct::Look,
            "add" => VoiceAct::Add(s("pack")?),
            "remove" => VoiceAct::Remove(s("pack")?),
            "key" => VoiceAct::Key(s("key")),
            "test" => VoiceAct::Test,
            "listen" => VoiceAct::Listen,
            "sound" => VoiceAct::Sound { listening: listening()?, sound: un_b64(&s("sound")?)? },
            "stop" => VoiceAct::Stop { listening: listening()? },
            "drop" => VoiceAct::Drop { listening: listening()? },
            _ => return None,
        })
    }
}

/// What a client asks of an agent that runs with no terminal.
#[derive(Debug, Clone, PartialEq)]
pub enum SessionVerb {
    /// The person's words, the step they picked for them, and the files they
    /// added, each by its whole path.
    Prompt { text: String, step: Option<Step>, files: Vec<PathBuf> },
    /// Something for a message in the inbox: `send` it now, `edit` it, which
    /// takes it out and answers its `text`, or `delete` it.
    Inbox { id: String, act: String },
    /// Answer the request `ask`: allow it or not, once or where it offers it
    /// for this session, or for each of its questions the options picked or
    /// the person's own words.
    Answer { ask: u64, allow: bool, for_session: bool, picked: Vec<Vec<String>> },
    /// End all that works in it: the turn, its subagents and the commands it
    /// left running.
    Cancel,
    /// Stop one thing that runs beside its turn, by the app's id of it.
    Stop { id: String },
    /// Change its model or its effort, by the app's own id.
    Pick { model: Option<String>, effort: Option<String> },
    /// Open the app's own terminal on the session, in place of it, drawn on
    /// the light sheet when `light`.
    Terminal { rows: u16, cols: u16, light: bool },
    /// Close that terminal and take the session again.
    Back,
    /// Start it, when it does not run: the app's record of trust is read
    /// again.
    Resume,
    /// End it. It can be resumed.
    End,
}

impl SessionVerb {
    pub(super) fn json(&self) -> Value {
        match self {
            SessionVerb::Prompt { text, step, files } => {
                let mut prompt = json!({"verb": "prompt", "text": text});
                if let Some(step) = step {
                    prompt["step"] = json!(step);
                }
                if !files.is_empty() {
                    prompt["files"] = json!(files);
                }
                prompt
            }
            SessionVerb::Answer { ask, allow, for_session, picked } => {
                json!({"verb": "answer", "ask": ask, "allow": allow, "for_session": for_session,
                       "picked": picked})
            }
            SessionVerb::Inbox { id, act } => json!({"verb": "inbox", "id": id, "act": act}),
            SessionVerb::Cancel => json!({"verb": "cancel"}),
            SessionVerb::Stop { id } => json!({"verb": "stop", "id": id}),
            SessionVerb::Pick { model, effort } => {
                json!({"verb": "pick", "model": model, "effort": effort})
            }
            SessionVerb::Terminal { rows, cols, light } => {
                json!({"verb": "terminal", "rows": rows, "cols": cols, "light": light})
            }
            SessionVerb::Back => json!({"verb": "back"}),
            SessionVerb::Resume => json!({"verb": "resume"}),
            SessionVerb::End => json!({"verb": "end"}),
        }
    }

    /// The verb of what a client sent.
    pub fn of(p: &Value) -> Option<Self> {
        let s = |k: &str| p.get(k).and_then(Value::as_str).map(str::to_string);
        let n = |k: &str| p.get(k).and_then(Value::as_u64);
        Some(match s("verb")?.as_str() {
            "prompt" => SessionVerb::Prompt {
                text: s("text")?,
                // One it does not know is no prompt: it would go out without.
                step: match s("step") {
                    Some(step) => Some(Step::of(&step)?),
                    None => None,
                },
                files: match p.get("files") {
                    Some(files) => serde_json::from_value(files.clone()).ok()?,
                    None => Vec::new(),
                },
            },
            "answer" => SessionVerb::Answer {
                ask: n("ask")?,
                allow: p.get("allow")?.as_bool()?,
                for_session: p.get("for_session").and_then(Value::as_bool).unwrap_or(false),
                picked: serde_json::from_value(p.get("picked")?.clone()).ok()?,
            },
            "inbox" => SessionVerb::Inbox { id: s("id")?, act: s("act")? },
            "cancel" => SessionVerb::Cancel,
            "stop" => SessionVerb::Stop { id: s("id")? },
            "pick" => SessionVerb::Pick { model: s("model"), effort: s("effort") },
            "terminal" => SessionVerb::Terminal {
                rows: n("rows")? as u16,
                cols: n("cols")? as u16,
                light: p.get("light").and_then(Value::as_bool).unwrap_or(false),
            },
            "back" => SessionVerb::Back,
            "resume" => SessionVerb::Resume,
            "end" => SessionVerb::End,
            _ => return None,
        })
    }
}

/// What `weft` asks of a weave.
#[derive(Debug, Clone, PartialEq)]
pub enum WeaveVerb {
    /// A new work item for `agent`, from the lead's words; or, `after` an
    /// item, its next step; with `build`, the goal that builds that plan.
    Ask {
        agent: String,
        from: Option<String>,
        after: Option<String>,
        text: String,
        build: Option<String>,
    },
    /// Take back a queued or staged step, by its id.
    Unask { step: String },
    /// Type `text` to the lead at `at` ("HH:MM", "HH:MMZ" or a duration),
    /// about `item`.
    Wake { item: String, at: String, text: String },
    /// Take back `item`'s wakes at the clock time `at` ("HH:MM" or "HH:MMZ").
    Unwake { item: String, at: String },
    /// The item is done, `without` the agents whose steps will not come;
    /// `not_done`, it ends without what it was for, and that is noted as
    /// something that went wrong.
    Ready { item: String, text: String, without: Vec<String>, not_done: bool },
    /// The weave's state; an item's steps; a step's whole last reply.
    State { item: Option<String>, step: Option<String> },
    /// What the team's coach reads for its round: what went wrong since its
    /// last round, the Seals and Evals, and its earlier changes.
    Coach { name: String },
    /// The coach's change to the team's folder is made: `text`, in one line,
    /// what it changes. With `weft`, `text` is a defect of Weft's own, noted
    /// for the person, and no change.
    Learned { text: String, weft: bool },
    /// Run the weave's lead, in the project whose root holds `folder`.
    Start { folder: String, name: String },
    /// Stop the weave's lead.
    Stop { folder: String, name: String },
    /// Stop its test round, and nothing else of it.
    StopTest { folder: String, name: String },
    /// Start a run of the weave now, as its trigger would.
    Run { folder: String, name: String },
    /// Check the weave's folder against what is installed here.
    Check { folder: String, name: String },
    /// Write a new weave's folder from a template, or one agent's `lead:
    /// self` weave; without `write`, only say what it would write.
    New { folder: String, name: String, template: Option<String>, self_lead: bool, write: bool },
    /// One real round of the team, a test round, from its first trigger's
    /// words: the person's Test, never the pane making the team.
    Test { folder: String, name: String },
    /// The person's new text of one of the weave's files, `team.md` or
    /// `agents/<agent>.md`, written only when the file is still the one they
    /// read (`base`, its hash; none for a new file) and the folder reads
    /// with it. Never from a pane.
    Save { folder: String, name: String, file: String, text: String, base: Option<String> },
    /// The person's settings of a team, in its `team.md`: whether its run's
    /// Eval starts on its own, and whether its coach changes it on its own.
    /// Each one named is set; never from a pane.
    Settings { folder: String, name: String, auto_eval: Option<bool>, auto_coach: Option<bool> },
    /// The person's agent on `harness`, in a new pane with the `weave` skill,
    /// to make a new team, or to change the one `name` names. Never from a
    /// pane.
    Make { folder: String, harness: String, name: Option<String> },
    /// What the pane it is run in was opened to make, from that pane.
    Making,
    /// A weave's state, its test round's included, for the person
    /// and their agent.
    Status { folder: String, name: String },
    /// The person's Save beside a making pane: the team it made, or the
    /// draft it went on with, started; or the change it made, taken by the
    /// running team from its next step.
    Apply { folder: String, pane: u32 },
    /// A team's folder and state taken out, a draft's or a saved one's; one
    /// that runs ends first.
    Delete { folder: String, name: String },
}

impl WeaveVerb {
    pub(super) fn to_json(&self) -> Value {
        match self {
            WeaveVerb::Ask { agent, from, after, text, build } => json!({"verb": "ask",
                "agent": agent, "from": from, "after": after, "text": text, "build": build}),
            WeaveVerb::Unask { step } => json!({"verb": "unask", "step": step}),
            WeaveVerb::Wake { item, at, text } => {
                json!({"verb": "wake", "item": item, "at": at, "text": text})
            }
            WeaveVerb::Unwake { item, at } => json!({"verb": "unwake", "item": item, "at": at}),
            WeaveVerb::Ready { item, text, without, not_done } => {
                json!({"verb": "ready", "item": item, "text": text, "without": without,
                    "not_done": not_done})
            }
            WeaveVerb::State { item, step } => json!({"verb": "state", "item": item, "step": step}),
            WeaveVerb::Coach { name } => json!({"verb": "coach", "name": name}),
            WeaveVerb::Learned { text, weft } => {
                json!({"verb": "learned", "text": text, "weft": weft})
            }
            WeaveVerb::Start { folder, name } => {
                json!({"verb": "start", "folder": folder, "name": name})
            }
            WeaveVerb::Stop { folder, name } => {
                json!({"verb": "stop", "folder": folder, "name": name})
            }
            WeaveVerb::Run { folder, name } => {
                json!({"verb": "run", "folder": folder, "name": name})
            }
            WeaveVerb::Check { folder, name } => {
                json!({"verb": "check", "folder": folder, "name": name})
            }
            WeaveVerb::StopTest { folder, name } => {
                json!({"verb": "stop_test", "folder": folder, "name": name})
            }
            WeaveVerb::Test { folder, name } => {
                json!({"verb": "test", "folder": folder, "name": name})
            }
            WeaveVerb::New { folder, name, template, self_lead, write } => json!({"verb": "new",
                "folder": folder, "name": name, "template": template, "self": self_lead,
                "write": write}),
            WeaveVerb::Save { folder, name, file, text, base } => json!({"verb": "save",
                "folder": folder, "name": name, "file": file, "text": text, "base": base}),
            WeaveVerb::Settings { folder, name, auto_eval, auto_coach } => json!({
                "verb": "settings", "folder": folder, "name": name, "auto_eval": auto_eval,
                "auto_coach": auto_coach}),
            WeaveVerb::Make { folder, harness, name } => {
                json!({"verb": "make", "folder": folder, "harness": harness, "name": name})
            }
            WeaveVerb::Making => json!({"verb": "making"}),
            WeaveVerb::Status { folder, name } => {
                json!({"verb": "status", "folder": folder, "name": name})
            }
            WeaveVerb::Apply { folder, pane } => {
                json!({"verb": "apply", "folder": folder, "making": pane})
            }
            WeaveVerb::Delete { folder, name } => {
                json!({"verb": "delete", "folder": folder, "name": name})
            }
        }
    }

    /// The verb a `weave` call's params name, as [`Call::Weave`] carries it.
    pub fn of(p: &Value) -> Option<Self> {
        let s = |k: &str| p.get(k).and_then(Value::as_str).map(str::to_string);
        Some(match p.get("verb")?.as_str()? {
            "ask" => WeaveVerb::Ask {
                agent: s("agent")?,
                from: s("from"),
                after: s("after"),
                text: s("text")?,
                build: s("build"),
            },
            "unask" => WeaveVerb::Unask { step: s("step")? },
            "wake" => WeaveVerb::Wake { item: s("item")?, at: s("at")?, text: s("text")? },
            "unwake" => WeaveVerb::Unwake { item: s("item")?, at: s("at")? },
            "ready" => WeaveVerb::Ready {
                item: s("item")?,
                text: s("text")?,
                without: p
                    .get("without")
                    .and_then(|w| serde_json::from_value(w.clone()).ok())
                    .unwrap_or_default(),
                not_done: p.get("not_done").and_then(Value::as_bool).unwrap_or(false),
            },
            "state" => WeaveVerb::State { item: s("item"), step: s("step") },
            "coach" => WeaveVerb::Coach { name: s("name")? },
            "learned" => WeaveVerb::Learned {
                text: s("text")?,
                weft: p.get("weft").and_then(Value::as_bool).unwrap_or(false),
            },
            "start" => WeaveVerb::Start { folder: s("folder")?, name: s("name")? },
            "stop" => WeaveVerb::Stop { folder: s("folder")?, name: s("name")? },
            "run" => WeaveVerb::Run { folder: s("folder")?, name: s("name")? },
            "check" => WeaveVerb::Check { folder: s("folder")?, name: s("name")? },
            "stop_test" => WeaveVerb::StopTest { folder: s("folder")?, name: s("name")? },
            "test" => WeaveVerb::Test { folder: s("folder")?, name: s("name")? },
            "new" => WeaveVerb::New {
                folder: s("folder")?,
                name: s("name")?,
                template: s("template"),
                self_lead: p.get("self").and_then(Value::as_bool).unwrap_or(false),
                write: p.get("write").and_then(Value::as_bool).unwrap_or(false),
            },
            "save" => WeaveVerb::Save {
                folder: s("folder")?,
                name: s("name")?,
                file: s("file")?,
                text: s("text")?,
                base: s("base"),
            },
            "settings" => {
                let b = |k: &str| p.get(k).and_then(Value::as_bool);
                WeaveVerb::Settings {
                    folder: s("folder")?,
                    name: s("name")?,
                    auto_eval: b("auto_eval"),
                    auto_coach: b("auto_coach"),
                }
            }
            "make" => {
                WeaveVerb::Make { folder: s("folder")?, harness: s("harness")?, name: s("name") }
            }
            "making" => WeaveVerb::Making,
            "status" => WeaveVerb::Status { folder: s("folder")?, name: s("name")? },
            "apply" => WeaveVerb::Apply { folder: s("folder")?, pane: pane_of(p)? },
            "delete" => WeaveVerb::Delete { folder: s("folder")?, name: s("name")? },
            _ => return None,
        })
    }
}

/// A making pane, as `apply` and `cancel` name it: `making`, since a
/// `weave` call's own `pane` is the pane it is run from.
pub(super) fn pane_of(p: &Value) -> Option<u32> {
    p.get("making")?.as_u64()?.try_into().ok()
}
