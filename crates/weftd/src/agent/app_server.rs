//! An app server: JSON-RPC, one thread for the session.

use std::collections::HashMap;

use serde_json::{Map, Value, json};
use weft_core::models::Model;

use super::{
    Answer, Ask, Context, End, Event, Heard, How, Is, Kind, Listed, Models, Named, Pick, Picture,
    Print, Protocol, Running, Start, What, able, cannot_show, client, command_done, levels, list,
    named, not_shown, picked, questions, text, to_plan,
};
use crate::turns::now_millis;

pub(super) struct AppServer {
    start: Start,
    thread: Option<String>,
    turn: Option<String>,
    /// The one that ended last.
    ended: Option<String>,
    /// When each thread last began a turn or was done with a step of one: a
    /// command is told of only once it runs, and a quick one is over by then.
    steps: HashMap<String, u64>,
    /// The changes to files that started and are not done, by their item: a
    /// request about one names the item and holds nothing of the change.
    changes: HashMap<String, Value>,
    /// The commands that started and are not done, with their thread: those
    /// its turn leaves are what it left running.
    commands: Vec<Started>,
    /// The pause its turn is in, until a time it set itself.
    sleep: Option<String>,
    /// The turn that runs in each subagent's thread.
    children: HashMap<String, String>,
    /// What each subagent was started for, by its thread.
    tasks: HashMap<String, String>,
    /// The models the harness listed, then what the thread runs on.
    models: Value,
    runs: (String, Option<String>),
    /// The prompts sent and not answered yet, by their call.
    prompts: HashMap<u64, Prompt>,
    calls: u64,
    /// The thread plans, or may: one that is gone on with does not say.
    plans: bool,
}

/// A command that started and is not done.
struct Started {
    thread: String,
    process: String,
    is: Running,
    /// Its turn is over, and it was told as left running.
    left: bool,
    /// The end of what it printed.
    printed: String,
}

/// A prompt as it was sent.
struct Prompt {
    id: String,
    /// It starts a turn.
    turn: bool,
    /// It was sent as a command's call, whose answer says that it arrived.
    command: bool,
}

const INITIALIZE: u64 = 1;
const THREAD: u64 = 2;
/// What is asked about the app itself, once the thread is open.
const MODELS: &str = "models";
const ACCOUNT: &str = "account";
/// The person's own settings, for what a thread would start on.
const CONFIG: &str = "config";
const HOOKS: &str = "hooks";
const LIMITS: &str = "limits";
/// With the thread it is asked of after it: the commands that thread's turns
/// left running.
const LEFT: &str = "left ";

impl AppServer {
    pub(super) fn new(start: Start) -> Self {
        AppServer {
            plans: start.resume.is_some(),
            start,
            thread: None,
            turn: None,
            ended: None,
            steps: HashMap::new(),
            changes: HashMap::new(),
            commands: Vec::new(),
            sleep: None,
            children: HashMap::new(),
            tasks: HashMap::new(),
            models: Value::Null,
            runs: Default::default(),
            prompts: HashMap::new(),
            calls: 0,
        }
    }

    fn call(&mut self, method: &str, params: Value) -> Value {
        self.calls += 1;
        json!({"id": self.calls, "method": method, "params": params})
    }

    /// What its own terminal does with a command typed there: the call, and
    /// what it says beside the thread. None for a message of words.
    fn command(&self, typed: &str) -> Option<(&'static str, Value)> {
        if to_plan(typed) == Some("") {
            let plan = self.works_in("plan");
            return Some(("thread/settings/update", json!({"collaborationMode": plan})));
        }
        let (name, rest) = typed.split_once(char::is_whitespace).unwrap_or((typed, ""));
        Some(match (name, rest.trim()) {
            ("/goal", "clear") => ("thread/goal/clear", json!({})),
            ("/goal", objective) if !objective.is_empty() => {
                ("thread/goal/set", json!({"objective": objective}))
            }
            ("/review", "") => ("review/start", json!({"target": {"type": "uncommittedChanges"}})),
            ("/review", what) => {
                let target = json!({"type": "custom", "instructions": what});
                ("review/start", json!({"target": target}))
            }
            _ => return None,
        })
    }

    fn works_in(&self, mode: &str) -> Value {
        let (model, effort) = &self.runs;
        let settings =
            json!({"model": model, "reasoning_effort": effort, "developer_instructions": null});
        json!({"mode": mode, "settings": settings})
    }

    fn answered(&mut self, message: &Value) -> Heard {
        if message["id"] == LIMITS {
            // Without a plan it says no, which refuses nothing of the person's.
            return message.get("result").cloned().map(Event::Limits).into();
        }
        let refused = message.get("error").map(|e| text(&e["message"]));
        let prompt = message["id"].as_u64().and_then(|call| self.prompts.remove(&call));
        if let Some(Prompt { id, turn, command }) = prompt
            && (command || refused.is_some())
        {
            let rests = self.turn.is_none() && (!turn || refused.is_some());
            return Heard { events: command_done(id, refused, rests), send: Vec::new() };
        }
        if let Some(why) = refused {
            let begins = matches!(message["id"].as_u64(), Some(INITIALIZE | THREAD));
            // Without a thread it never works: it says why, and is over.
            return if begins { Event::Gone(why) } else { Event::Refused(why) }.into();
        }
        let result = &message["result"];
        if let Some(thread) = message["id"].as_str().and_then(|id| id.strip_prefix(LEFT)) {
            return Heard { events: self.left(thread, list(&result["data"])), send: Vec::new() };
        }
        match message["id"].as_str() {
            Some(MODELS) => {
                self.models = result["data"].clone();
                if self.start.only_lists {
                    self.on_default();
                }
                return self.in_effect().into();
            }
            Some(ACCOUNT) if signed_out(result) => return Event::SignedOut.into(),
            Some(ACCOUNT) if self.start.only_lists => {
                let folder = json!({"cwd": self.start.folder, "includeLayers": false});
                let send = vec![json!({"id": CONFIG, "method": "config/read", "params": folder})];
                return Heard { events: Vec::new(), send };
            }
            Some(ACCOUNT) => return Heard::default(),
            // Its model and effort alone: the rest is the person's settings.
            Some(CONFIG) => {
                self.runs = runs(&result["config"], "model_reasoning_effort");
                return Heard { events: Vec::new(), send: vec![lists_models()] };
            }
            Some(HOOKS) => {
                let waiting = to_review(result);
                return (waiting > 0).then_some(Event::HooksToReview(waiting)).into();
            }
            _ => {}
        }
        match message["id"].as_u64() {
            Some(INITIALIZE) if self.start.only_lists => {
                let send = vec![json!({"method": "initialized", "params": {}}), reads_account()];
                Heard { events: Vec::new(), send }
            }
            Some(INITIALIZE) => {
                let folder = self.start.folder.clone();
                let thread = match self.start.resume.clone() {
                    Some(id) => self.call("thread/resume", json!({"threadId": id, "cwd": folder})),
                    None => self.call("thread/start", json!({"cwd": folder})),
                };
                let send = vec![json!({"method": "initialized", "params": {}}), thread];
                Heard { events: Vec::new(), send }
            }
            Some(THREAD) => {
                let id = text(&message["result"]["thread"]["id"]);
                self.thread = Some(id.clone());
                self.runs = runs(&message["result"], "reasoningEffort");
                let folder = json!({"cwds": [self.start.folder]});
                let send = vec![
                    lists_models(),
                    reads_account(),
                    json!({"id": HOOKS, "method": "hooks/list", "params": folder}),
                ];
                Heard { events: vec![Event::Session(id), Event::Ready], send }
            }
            _ => Heard::default(),
        }
    }

    /// What the person's settings leave open is the app's own default.
    fn on_default(&mut self) {
        let models = list(&self.models);
        if self.runs.0.is_empty() {
            let default = models.iter().find(|m| m["isDefault"] == true);
            self.runs.0 = default.map(|m| text(&m["model"])).unwrap_or_default();
        }
        if self.runs.1.is_none() {
            let on = models.iter().find(|m| m["model"] == *self.runs.0);
            let effort = on.and_then(|m| m["defaultReasoningEffort"].as_str());
            self.runs.1 = effort.map(str::to_string);
        }
    }

    fn in_effect(&self) -> Event {
        let (model, effort) = self.runs.clone();
        let entry = list(&self.models).iter().find(|m| m["model"] == *model);
        Event::Models(Models {
            efforts: entry.map(efforts).unwrap_or_default(),
            models: named(&self.models, "model", "displayName"),
            model,
            effort,
        })
    }

    /// A command started or is done.
    fn command_told(&mut self, thread: String, item: &Value, starts: bool) -> Option<Event> {
        let id = text(&item["id"]);
        let was = self.commands.iter().position(|c| c.is.id == id);
        if !starts {
            return was.map(|at| Event::Over(self.commands.remove(at).is.id, None));
        }
        if was.is_none() {
            let is = Running::new(id, Kind::Command, text(&item["command"]), now_millis());
            let (is, process) = (Running { stops: true, ..is }, text(&item["processId"]));
            self.commands.push(Started {
                thread,
                process,
                is,
                left: false,
                printed: String::new(),
            });
        }
        None
    }

    /// It pauses for a time of its own, or goes on: its time came, or
    /// something else did.
    fn slept(&mut self, item: &Value, starts: bool) -> Option<Event> {
        let id = text(&item["id"]);
        if !starts {
            return self.sleep.take_if(|s| *s == id).map(|id| Event::Over(id, None));
        }
        let since = item["startedAtMs"].as_i64().unwrap_or_else(now_millis);
        let at = since + item["durationMs"].as_i64()?;
        self.sleep = Some(id.clone());
        let wake = Running::new(id, Kind::Wake, String::new(), since);
        Some(Event::Began(Running { at: Some(at), ..wake }))
    }

    /// A thread's turn is over and commands of it are not done: they are left
    /// running. The harness is asked which, for one whose end was not told.
    fn leaves(&mut self, thread: &str) -> Heard {
        let of = self.commands.iter_mut().filter(|c| c.thread == thread);
        let events: Vec<_> = of
            .map(|c| {
                c.left = true;
                Event::Began(c.is.clone())
            })
            .collect();
        if events.is_empty() {
            return Heard::default();
        }
        let params = json!({"threadId": thread});
        let id = format!("{LEFT}{thread}");
        let asks = json!({"id": id, "method": "thread/backgroundTerminals/list", "params": params});
        Heard { events, send: vec![asks] }
    }

    /// What it says a thread left running, each command as it was asked for,
    /// without the shell that runs it.
    fn left(&mut self, thread: &str, listed: &[Value]) -> Vec<Event> {
        let mut events = Vec::new();
        self.commands.retain_mut(|c| {
            let r = &mut c.is;
            if c.thread != thread {
                return true;
            }
            let Some(now) = listed.iter().find(|l| l["itemId"] == *r.id) else {
                events.push(Event::Over(r.id.clone(), None));
                return false;
            };
            r.name = text(&now["command"]);
            events.push(Event::Began(r.clone()));
            true
        });
        events
    }

    /// The subagent a message is about: another thread than the session's.
    fn child(&self, params: &Value) -> Option<String> {
        let of = params["threadId"].as_str()?;
        (self.thread.as_deref() != Some(of)).then(|| of.to_string())
    }

    /// What a subagent is started for: the words it was given, or else the
    /// name it has among the others.
    fn starts(&mut self, item: &Value) {
        if item["tool"] == "spawnAgent" {
            for thread in list(&item["receiverThreadIds"]) {
                self.tasks.insert(text(thread), text(&item["prompt"]));
            }
        } else if item["type"] == "subAgentActivity" {
            let path = text(&item["agentPath"]);
            let name = path.rsplit('/').next().unwrap_or_default().to_string();
            self.tasks.entry(text(&item["agentThreadId"])).or_insert(name);
        }
    }

    fn asks(&self, message: &Value) -> Heard {
        let params = &message["params"];
        let what = match message["method"].as_str().unwrap_or_default() {
            "item/tool/requestUserInput" => What::Questions(questions(&params["questions"])),
            "item/commandExecution/requestApproval" if params["command"].is_string() => {
                What::Permission { tool: "command".into(), input: scope(params) }
            }
            "item/fileChange/requestApproval" => {
                let Some(changes) = self.changes.get(&text(&params["itemId"])) else {
                    return declined(message);
                };
                let mut input = scope(params);
                input["changes"] = changes.clone();
                What::Permission { tool: "files".into(), input }
            }
            method => return not_shown(message, method),
        };
        let child = self.child(params);
        Event::Asks(Ask { id: message["id"].clone(), child, what, raw: params.clone() }).into()
    }

    fn told(&mut self, method: &str, params: &Value) -> Option<Event> {
        let child = self.child(params);
        match method {
            // A subagent is a thread of its own, and works by its turns.
            "turn/started" | "turn/completed" if child.is_some() => child.map(|id| match method {
                "turn/started" => {
                    self.children.insert(id.clone(), text(&params["turn"]["id"]));
                    let name = self.tasks.get(&id).cloned().unwrap_or_default();
                    let agent = Running::new(id, Kind::Agent, name, now_millis());
                    Event::Began(Running { stops: true, ..agent })
                }
                _ => Event::Over(
                    id,
                    Some(match turn_ended(&params["turn"]) {
                        End::Done => How::Finished,
                        End::Cancelled => How::Stopped,
                        End::Failed(_) => How::Failed,
                    }),
                ),
            }),
            "turn/plan/updated" if child.is_none() => {
                let step = |s: &Value| {
                    Some(Listed { text: text(&s["step"]), is: Is::of(s["status"].as_str()?)? })
                };
                let steps: Option<Vec<_>> = list(&params["plan"]).iter().map(step).collect();
                steps.map(Event::Listed)
            }
            // Paused, blocked or out of its budget, it does not go on either.
            "thread/goal/updated" if child.is_none() => {
                Some(Event::Goal(params["goal"]["status"] == "active"))
            }
            "thread/goal/cleared" if child.is_none() => Some(Event::Goal(false)),
            "thread/tokenUsage/updated" if child.is_none() => {
                let used = &params["tokenUsage"];
                let size = used["modelContextWindow"].as_u64().filter(|size| *size > 0);
                let used = used["last"]["totalTokens"].as_u64();
                Some(Event::Context(used.zip(size).map(|(used, size)| Context { used, size })))
            }
            "item/commandExecution/outputDelta" => {
                const KEPT: usize = 4096;
                let id = params["itemId"].as_str()?;
                let printed = &mut self.commands.iter_mut().find(|c| c.is.id == id)?.printed;
                printed.push_str(params["delta"].as_str()?);
                let over = printed.len().saturating_sub(KEPT);
                let from = (over..).find(|at| printed.is_char_boundary(*at)).unwrap_or_default();
                printed.drain(..from);
                None
            }
            // Told of a turn that is over, as a subagent's end is: nothing
            // starts with it.
            "item/started"
                if self.ended.is_some() && params["turnId"].as_str() == self.ended.as_deref() =>
            {
                None
            }
            "turn/started" => {
                self.turn = Some(text(&params["turn"]["id"]));
                None
            }
            "turn/completed" => {
                self.turn = None;
                self.ended = params["turn"]["id"].as_str().map(str::to_string);
                Some(Event::Ended(turn_ended(&params["turn"])))
            }
            "thread/settings/updated" if child.is_none() => {
                self.plans = params["threadSettings"]["collaborationMode"]["mode"] == "plan";
                let now = runs(&params["threadSettings"], "effort");
                (std::mem::replace(&mut self.runs, now.clone()) != now).then(|| self.in_effect())
            }
            "item/agentMessage/delta" => Some(Event::Words { text: text(&params["delta"]), child }),
            "item/reasoning/summaryTextDelta" | "item/reasoning/textDelta" => {
                Some(Event::Thinking { text: text(&params["delta"]), child })
            }
            "item/started" | "item/completed" => {
                let item = &params["item"];
                self.starts(item);
                if item["type"] == "fileChange" {
                    let id = text(&item["id"]);
                    if method == "item/started" {
                        self.changes.insert(id, item["changes"].clone());
                    } else {
                        self.changes.remove(&id);
                    }
                }
                let mut told = told_of(item, method == "item/started", child);
                if let Some(Event::Tool { since, .. }) = &mut told
                    && item["type"] == "commandExecution"
                {
                    *since = self.steps.get(&text(&params["threadId"])).copied();
                }
                told
            }
            _ => None,
        }
    }
}

fn turn_ended(turn: &Value) -> End {
    match turn["status"].as_str() {
        Some("interrupted") => End::Cancelled,
        Some("failed") => End::Failed(text(&turn["error"]["message"])),
        _ => End::Done,
    }
}

/// What asks for the account, with no thread opened.
pub(super) fn asks_account() -> Vec<Value> {
    vec![
        json!({"id": 1, "method": "initialize", "params": {"clientInfo": client()}}),
        json!({"method": "initialized", "params": {}}),
        json!({"id": 2, "method": "account/read", "params": {"refreshToken": false}}),
    ]
}

/// What is left of the person's plan.
fn reads_limits(id: Value) -> Value {
    json!({"id": id, "method": "account/rateLimits/read", "params": null})
}

pub(super) fn asks_limits() -> Vec<Value> {
    let mut asks = asks_account();
    asks.pop();
    asks.push(reads_limits(json!(2)));
    asks
}

/// With a provider of the person's own, no account is needed.
pub(super) fn signed_out(account: &Value) -> bool {
    account["account"].is_null() && account["requiresOpenaiAuth"] == true
}

/// How many hooks wait for the person's yes: new ones, and those that changed
/// since it.
fn to_review(listed: &Value) -> usize {
    let hooks = list(&listed["data"]).iter().flat_map(|folder| list(&folder["hooks"]));
    let waits = |h: &&Value| h["trustStatus"] == "untrusted" || h["trustStatus"] == "modified";
    hooks.filter(|h| h["enabled"] != false).filter(waits).count()
}

/// Whether a turn failed for want of a sign-in: the provider's status is kept
/// under the kind of failure it was.
fn unauthorized(error: &Value) -> bool {
    let kinds = error["codexErrorInfo"].as_object();
    kinds.into_iter().flatten().any(|(_, kind)| kind["httpStatusCode"] == 401)
}

fn lists_models() -> Value {
    json!({"id": MODELS, "method": "model/list", "params": {}})
}

fn reads_account() -> Value {
    json!({"id": ACCOUNT, "method": "account/read", "params": {}})
}

/// The model and the effort that a thread's settings name.
fn runs(settings: &Value, effort: &str) -> (String, Option<String>) {
    (text(&settings["model"]), settings[effort].as_str().map(str::to_string))
}

/// All that a request asks for, without the ids that only name it: what Weft
/// does not know of is shown as well.
fn scope(params: &Value) -> Value {
    let mut asked = params.clone();
    if let Some(fields) = asked.as_object_mut() {
        for name in ["threadId", "turnId", "itemId", "startedAtMs", "environmentId"] {
            fields.remove(name);
        }
        fields.retain(|_, v| !v.is_null());
    }
    asked
}

/// A change to files that was never told cannot be shown: no yes is asked for.
fn declined(message: &Value) -> Heard {
    Heard {
        events: vec![Event::Refused(cannot_show("a change to files"))],
        send: vec![json!({"id": message["id"], "result": {"decision": "decline"}})],
    }
}

/// What a thread's item says as it starts or is done.
fn told_of(item: &Value, starts: bool, child: Option<String>) -> Option<Event> {
    let id = text(&item["id"]);
    match item["type"].as_str()? {
        "userMessage" if !starts => match child {
            Some(child) => {
                let words = list(&item["content"]).iter().filter_map(|c| c["text"].as_str());
                Some(Event::task(&child, words.collect::<Vec<_>>().join("\n")))
            }
            None => item["clientId"].as_str().map(|id| Event::Arrived(id.into())),
        },
        "reasoning" if starts => Some(Event::Thinking { text: String::new(), child }),
        "userMessage" | "agentMessage" | "reasoning" => None,
        name if starts => {
            let input = item.get("command").unwrap_or(item).clone();
            Some(Event::Tool { id, name: name.into(), input, child, since: None })
        }
        _ => {
            let exit = item["exitCode"].as_i64().unwrap_or(0);
            Some(Event::ToolEnded { id, ok: item["status"] == "completed" && exit == 0, child })
        }
    }
}

/// The efforts of an entry of its list of models.
fn efforts(model: &Value) -> Vec<Named> {
    levels(list(&model["supportedReasoningEfforts"]).iter().map(|e| &e["reasoningEffort"]))
}

impl Protocol for AppServer {
    fn able(&self) -> Option<Vec<Model>> {
        Some(able(&self.models, "model", efforts))
    }

    fn limits(&mut self) -> Vec<Value> {
        vec![reads_limits(json!(LIMITS))]
    }

    fn open(&mut self) -> Vec<Value> {
        let hello = json!({"clientInfo": client(), "capabilities": {"experimentalApi": true}});
        vec![self.call("initialize", hello)]
    }

    fn hear(&mut self, message: &Value) -> Heard {
        match (message["method"].as_str(), message.get("id")) {
            (Some(_), Some(_)) => self.asks(message),
            (Some(method), None) => {
                let params = &message["params"];
                let mut heard = Heard::from(self.told(method, params));
                let thread = text(&params["threadId"]);
                let item = &params["item"];
                if item["type"] == "commandExecution" {
                    let starts = method == "item/started";
                    heard.events.extend(self.command_told(thread, item, starts));
                } else if item["type"] == "sleep" && self.child(params).is_none() {
                    heard.events.extend(self.slept(item, method == "item/started"));
                } else if method == "turn/completed" {
                    if self.child(params).is_none() {
                        let sleep = self.sleep.take().map(|id| Event::Over(id, None));
                        heard.events.splice(0..0, sleep);
                    }
                    // Before the end of the turn: nobody may think that all is done.
                    let left = self.leaves(&thread);
                    heard.events.splice(0..0, left.events);
                    heard.send.extend(left.send);
                }
                if matches!(method, "turn/started" | "item/completed") {
                    self.steps.insert(text(&params["threadId"]), now_millis() as u64);
                }
                if method == "turn/completed" && unauthorized(&params["turn"]["error"]) {
                    heard.events.insert(0, Event::SignedOut);
                }
                heard
            }
            (None, _) => self.answered(message),
        }
    }

    /// A command of its own takes words alone.
    fn takes_pictures(&self, text: &str) -> bool {
        self.command(text).is_none()
    }

    fn prompt(&mut self, id: &str, text: &str, pictures: &[Picture]) -> Vec<Value> {
        if let Some((method, mut params)) = self.command(text) {
            self.plans |= method == "thread/settings/update";
            params["threadId"] = json!(self.thread);
            let turn = matches!(method, "thread/goal/set" | "review/start");
            let call = self.call(method, params);
            self.prompts.insert(self.calls, Prompt { id: id.into(), turn, command: true });
            return vec![call];
        }
        let to_plan = to_plan(text);
        let words = json!({"type": "text", "text": to_plan.unwrap_or(text), "text_elements": []});
        let shown = pictures.iter().map(|p| json!({"type": "localImage", "path": p.path}));
        let input: Vec<_> = std::iter::once(words).chain(shown).collect();
        let mut params =
            json!({"threadId": self.thread, "input": input, "clientUserMessageId": id});
        if to_plan.is_some() {
            params["collaborationMode"] = self.works_in("plan");
            self.plans = true;
        }
        let call = self.call("turn/start", params);
        self.prompts.insert(self.calls, Prompt { id: id.into(), turn: true, command: false });
        vec![call]
    }

    /// It stays in it otherwise, and a goal set there never starts.
    fn leave_plan(&mut self) -> Vec<Value> {
        if !std::mem::take(&mut self.plans) {
            return Vec::new();
        }
        let work = json!({"threadId": self.thread, "collaborationMode": self.works_in("default")});
        vec![self.call("thread/settings/update", work)]
    }

    /// The turn, and the commands it left running: they outlive it here.
    fn cancel(&mut self) -> Vec<Value> {
        let Some(turn) = self.turn.clone() else { return Vec::new() };
        let thread = self.thread.clone();
        vec![
            self.call("turn/interrupt", json!({"threadId": thread, "turnId": turn})),
            self.call("thread/backgroundTerminals/clean", json!({"threadId": thread})),
        ]
    }

    /// A subagent's commands outlive its turn, as the session's own do.
    fn stop(&mut self, id: &str) -> Vec<Value> {
        if let Some(turn) = self.children.get(id).cloned() {
            return vec![
                self.call("turn/interrupt", json!({"threadId": id, "turnId": turn})),
                self.call("thread/backgroundTerminals/clean", json!({"threadId": id})),
            ];
        }
        let Some(c) = self.commands.iter().find(|c| c.left && c.is.id == id) else {
            return Vec::new();
        };
        let of = json!({"threadId": c.thread, "processId": c.process});
        vec![self.call("thread/backgroundTerminals/terminate", of)]
    }

    fn printed(&self) -> Vec<(String, Print)> {
        let left = self.commands.iter().filter(|c| c.left);
        left.map(|c| (c.is.id.clone(), Print::Said(c.printed.clone()))).collect()
    }

    fn pick(&mut self, pick: &Pick) -> Vec<Value> {
        let (what, id) = match pick {
            Pick::Model(id) => ("model", id),
            Pick::Effort(id) => ("effort", id),
        };
        let params = json!({"threadId": self.thread, what: id});
        vec![self.call("thread/settings/update", params)]
    }

    fn answer(&mut self, ask: &Ask, answer: &Answer) -> Value {
        let result = match &ask.what {
            What::Permission { .. } if *answer == Answer::Allow => json!({"decision": "accept"}),
            What::Permission { .. } => json!({"decision": "decline"}),
            What::Questions(_) => {
                let asked = list(&ask.raw["questions"]).iter();
                let answers: Map<String, Value> = asked
                    .zip(picked(answer))
                    .map(|(q, labels)| (text(&q["id"]), json!({"answers": labels})))
                    .collect();
                json!({"answers": answers})
            }
        };
        json!({"id": ask.id, "result": result})
    }
}
