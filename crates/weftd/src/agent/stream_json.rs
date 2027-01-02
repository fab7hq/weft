//! `stream-json`: a line each way, and control requests beside the
//! conversation.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use serde_json::{Map, Value, json};

use weft_core::headless::Headless;
use weft_core::models::Model;

use super::{
    Answer, Ask, Context, End, Event, Heard, How, Is, Kind, Listed, Mode, Models, Named, Pick,
    Picture, Print, Protocol, Running, Start, What, able, cannot_show, command_done, levels, list,
    named, picked, questions, text, to_plan,
};
use crate::turns::now_millis;

pub(super) struct StreamJson {
    how: Headless,
    /// The session's id, once it is known.
    session: Option<String>,
    /// Control requests sent so far.
    asked: u64,
    /// The prompts sent and not answered yet.
    prompts: Vec<String>,
    /// The change of mode that a typed command asked for and is not answered
    /// yet, and Weft's id of the prompt.
    command: Option<(Value, String)>,
    mode: Mode,
    /// The models the harness listed, and the one last picked.
    models: Value,
    picked: Option<String>,
    /// What the tools were given, by their call, during a turn: what is left
    /// running or set for later is told by its call.
    calls: HashMap<String, Value>,
    /// What was left running, as it was last told.
    left: Vec<Running>,
    /// Its own id of each subagent that works, by the call that started it.
    agents: HashMap<String, String>,
    /// The file that each command's output goes to, by the command's id.
    outputs: HashMap<String, PathBuf>,
    /// The turns it set for a time of the day, by its id of each.
    schedules: Vec<Running>,
    /// Those of them that repeat.
    repeats: HashSet<String>,
    /// Its own list of steps, by its id of each.
    list: Vec<(String, Listed)>,
    /// The model of its last words, the tokens that went to it, and what it
    /// can hold.
    filled: (String, u64),
    size: Option<u64>,
}

/// The first control request: its answer says the harness takes prompts.
const INITIALIZE: &str = "r1";
/// The one wake a session can have set.
const WAKE: &str = "wake";
/// Asks what is in effect.
const SETTINGS: &str = "settings";

fn settings() -> Value {
    let request = json!({"subtype": "get_settings"});
    json!({"type": "control_request", "request_id": SETTINGS, "request": request})
}

const LIMITS: &str = "limits";

/// What its hook that lists the schedules is answered under.
const SCHEDULES: &str = "schedules";

/// Asks what is left of the person's plan. No model is called.
pub(super) fn asks_limits() -> Value {
    let request = json!({"subtype": "get_usage"});
    json!({"type": "control_request", "request_id": LIMITS, "request": request})
}

/// A time in milliseconds. That of a schedule it spreads has a fraction.
fn time(at: &Value) -> Option<i64> {
    at.as_f64().map(|at| at as i64)
}

/// Whether two names are of one model: one may say its context's size after
/// it, as `name[1m]`.
fn same(a: &str, b: &str) -> bool {
    let name = |s: &'_ str| s.split('[').next().unwrap_or_default().to_string();
    name(a) == name(b)
}

impl StreamJson {
    pub(super) fn new(how: Headless, start: Start) -> Self {
        StreamJson {
            how,
            session: start.resume,
            asked: 0,
            prompts: Vec::new(),
            command: None,
            mode: Mode::default(),
            models: Value::Null,
            picked: None,
            calls: HashMap::new(),
            left: Vec::new(),
            agents: HashMap::new(),
            outputs: HashMap::new(),
            schedules: Vec::new(),
            repeats: HashSet::new(),
            list: Vec::new(),
            filled: Default::default(),
            size: None,
        }
    }

    /// All that is left running, each time that changes. Subagents are told
    /// one by one, by the call that started them.
    fn left_running(&mut self, tasks: &Value) -> Vec<Event> {
        let commands = list(tasks).iter().filter(|t| t["task_type"] != "local_agent");
        let now: Vec<Running> = commands
            .map(|t| {
                let id = text(&t["task_id"]);
                let known = self.left.iter().find(|r| r.id == id).cloned();
                known.unwrap_or_else(|| {
                    let since = t["start_time"].as_i64().unwrap_or_else(now_millis);
                    let name = text(&t["description"]);
                    Running { stops: true, ..Running::new(id, Kind::Command, name, since) }
                })
            })
            .collect();
        let was = std::mem::replace(&mut self.left, now);
        let over = was.iter().filter(|r| !self.left.iter().any(|n| n.id == r.id));
        let mut events: Vec<_> = over.map(|r| Event::Over(r.id.clone(), None)).collect();
        let new = self.left.iter().filter(|n| !was.iter().any(|r| r.id == n.id));
        events.extend(new.cloned().map(Event::Began));
        events
    }

    /// A task started: a subagent, or a command, whose call says the command
    /// itself. A command that its turn waits for is not left running.
    fn task_started(&mut self, message: &Value) -> Vec<Event> {
        let call = text(&message["tool_use_id"]);
        if message["task_type"] == "local_agent" {
            self.agents.insert(call.clone(), text(&message["task_id"]));
            let name = text(&message["description"]);
            let agent = Running::new(call.clone(), Kind::Agent, name, now_millis());
            let began = Event::Began(Running { stops: true, ..agent });
            let asked = message["prompt"].as_str().map(String::from);
            return [began].into_iter().chain(asked.map(|t| Event::task(&call, t))).collect();
        }
        let command = self.calls.get(&call).and_then(|c| self.how.request.command(c));
        let left = self.left.iter_mut().find(|r| message["task_id"] == *r.id);
        let named = command.zip(left).map(|(command, left)| {
            left.name = command.into();
            Event::Began(left.clone())
        });
        named.into_iter().collect()
    }

    /// What a tool's result says of a turn the session is to begin itself: its
    /// one wake, with its time or zero once it is taken back, or a schedule,
    /// by its own id. Its words are in the call.
    fn wake(&mut self, message: &Value) -> Option<Event> {
        let result = &message["tool_use_result"];
        let call = self.calls.get(&text(&message["message"]["content"][0]["tool_use_id"]));
        let words = |key: &str| call.map(|c| text(&c[key])).filter(|w| !w.is_empty());
        let name = words("reason").or_else(|| words("prompt")).unwrap_or_default();
        let set = |id: String, at| Running {
            at: Some(at),
            ..Running::new(id, Kind::Wake, name, now_millis())
        };
        if let Some(at) = time(&result["scheduledFor"]) {
            return Some(match at {
                0 => Event::Over(WAKE.into(), None),
                at => Event::Began(set(WAKE.into(), at)),
            });
        }
        let id = result["id"].as_str()?;
        self.schedules.retain(|s| s.id != id);
        let Some(at) = time(&result["nextFireAt"]) else {
            return Some(Event::Over(id.into(), None));
        };
        let set = set(id.into(), at);
        if result["recurring"] == true {
            self.repeats.insert(id.into());
        }
        self.schedules.push(set.clone());
        Some(Event::Began(set))
    }

    /// A schedule began a turn, and the app does not say which: those whose
    /// time has come. One that repeats is on, its next time told as that turn
    /// ends.
    fn schedule_came(&mut self) -> Vec<Event> {
        let now = now_millis();
        let (come, wait) = std::mem::take(&mut self.schedules)
            .into_iter()
            .partition::<Vec<_>, _>(|s| s.at.is_some_and(|at| at <= now));
        self.schedules = wait;
        // One that repeats says no next time: it came, when no other can have.
        if come.is_empty()
            && let [one] = self.schedules.iter().filter(|s| s.at.is_none()).collect::<Vec<_>>()[..]
        {
            return vec![Event::Woke(one.id.clone())];
        }
        let mut events = Vec::new();
        for mut s in come {
            events.push(Event::Woke(s.id.clone()));
            if self.repeats.contains(&s.id) {
                s.at = None;
                events.push(Event::Began(s.clone()));
                self.schedules.push(s);
            } else {
                events.push(Event::Over(s.id, None));
            }
        }
        events
    }

    /// Every schedule it has as a turn ends, each with its next time.
    fn scheduled(&mut self, crons: &Value) -> Vec<Event> {
        let Some(crons) = crons.as_array() else { return Vec::new() };
        let mut events = Vec::new();
        let mut set = Vec::new();
        // Its one wake is there too, told of otherwise.
        for cron in crons.iter().filter(|c| c["loop"] != true) {
            let id = text(&cron["id"]);
            let at = time(&cron["next_fire_at"]);
            let was = self.schedules.iter().find(|s| s.id == id);
            let new = || Running::new(id.clone(), Kind::Wake, text(&cron["prompt"]), now_millis());
            let is = Running { at, ..was.cloned().unwrap_or_else(new) };
            if was != Some(&is) {
                events.push(Event::Began(is.clone()));
            }
            if cron["recurring"] == true {
                self.repeats.insert(id);
            }
            set.push(is);
        }
        let gone = self.schedules.iter().filter(|s| !set.iter().any(|now| now.id == s.id));
        events.extend(gone.map(|s| Event::Over(s.id.clone(), None)));
        self.schedules = set;
        events
    }

    /// The hook that lists the schedules: nothing is said of the turn.
    fn hooked_here(&mut self, message: &Value) -> Heard {
        let at = self.how.schedules.as_ref().map(|s| s.list.clone());
        let all = at.and_then(|at| message["request"]["input"].pointer(&at));
        let events = all.map(|all| self.scheduled(all)).unwrap_or_default();
        let id = &message["request_id"];
        let goes_on = json!({"subtype": "success", "request_id": id, "response": {}});
        Heard { events, send: vec![json!({"type": "control_response", "response": goes_on})] }
    }

    /// A step was added to its own list, or changed.
    fn listed(&mut self, message: &Value) -> Option<Event> {
        let result = &message["tool_use_result"];
        if let Some(id) = result["task"]["id"].as_str() {
            let step = Listed { text: text(&result["task"]["subject"]), is: Is::ToDo };
            self.list.push((id.into(), step));
        } else {
            let id = result["taskId"].as_str()?;
            let to = result["statusChange"]["to"].as_str();
            if to == Some("deleted") {
                self.list.retain(|(of, _)| of != id);
            }
            let call = self.calls.get(&text(&message["message"]["content"][0]["tool_use_id"]));
            let subject = call.and_then(|c| c["subject"].as_str());
            if let Some((_, step)) = self.list.iter_mut().find(|(of, _)| of == id) {
                step.is = to.and_then(Is::of).unwrap_or(step.is);
                step.text = subject.map_or_else(|| std::mem::take(&mut step.text), Into::into);
            }
        }
        Some(Event::Listed(self.list.iter().map(|(_, step)| step.clone()).collect()))
    }

    /// The agent's own words say what went to its model for them.
    fn fills(&mut self, message: &Value) -> Option<Event> {
        let (model, usage) = (text(&message["model"]), &message["usage"]);
        let parts = ["input_tokens", "cache_read_input_tokens", "cache_creation_input_tokens"];
        let used = parts.iter().filter_map(|p| usage[p].as_u64()).sum();
        if used == 0 {
            return None;
        }
        if !same(&model, &self.filled.0) {
            self.size = None;
        }
        self.filled = (model, used);
        self.context()
    }

    fn context(&self) -> Option<Event> {
        let size = self.size.filter(|size| *size > 0)?;
        Some(Event::Context(Some(Context { used: self.filled.1, size })))
    }

    /// The end of a turn says what each of its models can hold.
    fn holds(&mut self, message: &Value) -> Option<Event> {
        let mut models = message["modelUsage"].as_object()?.iter();
        let size = models.find(|(id, _)| same(id, &self.filled.0))?.1["contextWindow"].as_u64();
        if size == self.size {
            return None;
        }
        self.size = size;
        self.context()
    }

    fn control(&mut self, request: Value) -> Value {
        self.asked += 1;
        let id = format!("r{}", self.asked);
        json!({"type": "control_request", "request_id": id, "request": request})
    }

    fn controlled(&mut self, response: &Value) -> Heard {
        let command = self.command.take_if(|(call, _)| *call == response["request_id"]);
        if response["request_id"] == LIMITS {
            // One that does not tell it has refused nothing of the person's.
            let told = (response["subtype"] == "success").then(|| response["response"].clone());
            return told.map(Event::Limits).into();
        }
        let refused = (response["subtype"] == "error").then(|| text(&response["error"]));
        if let Some((_, prompt)) = command {
            let events = command_done(prompt, refused, self.prompts.is_empty());
            return Heard { events, send: Vec::new() };
        }
        if let Some(why) = refused {
            return Event::Refused(why).into();
        }
        match response["request_id"].as_str() {
            Some(INITIALIZE) => {
                self.models = response["response"]["models"].clone();
                Heard { events: vec![Event::Ready], send: vec![settings()] }
            }
            // `applied` alone: the rest of the answer is the person's settings.
            Some(SETTINGS) => self.in_effect(&response["response"]["applied"]).into(),
            // A change was made. Asked along with it, the answer comes first.
            _ => Heard { events: Vec::new(), send: vec![settings()] },
        }
    }

    fn say(&mut self, id: &str, text: &str, pictures: &[Picture]) -> Value {
        self.prompts.push(id.into());
        let shown = pictures.iter().map(|p| {
            let source = json!({"type": "base64", "media_type": p.mime, "data": p.data});
            json!({"type": "image", "source": source})
        });
        let words = json!({"type": "text", "text": text});
        let content: Vec<_> = std::iter::once(words).chain(shown).collect();
        json!({
            "type": "user",
            "uuid": id,
            "session_id": self.session.as_deref().unwrap_or_default(),
            "parent_tool_use_id": null,
            "message": {"role": "user", "content": content},
        })
    }

    /// Several names may stand for the model that runs: the one picked is
    /// said back, else the first.
    fn in_effect(&self, applied: &Value) -> Event {
        let runs = text(&applied["model"]);
        let stands = |m: &&Value| same(&text(&m["resolvedModel"]), &runs) || m["value"] == *runs;
        let mut able = list(&self.models).iter().filter(stands);
        let picked = able.clone().find(|m| m["value"].as_str() == self.picked.as_deref());
        let model = picked.or(able.next());
        Event::Models(Models {
            model: model.map_or(runs, |m| text(&m["value"])),
            models: named(&self.models, "value", "displayName"),
            effort: applied["effort"].as_str().map(str::to_string),
            efforts: model.map(efforts).unwrap_or_default(),
        })
    }

    fn asks(&self, message: &Value) -> Heard {
        let request = &message["request"];
        if request["subtype"] != "can_use_tool" {
            let (id, asked) = (&message["request_id"], text(&request["subtype"]));
            let no = json!({"subtype": "error", "request_id": id, "error": "not supported"});
            return Heard {
                events: vec![Event::Refused(cannot_show(&asked))],
                send: vec![json!({"type": "control_response", "response": no})],
            };
        }
        let what = match request["tool_name"].as_str().unwrap_or_default() {
            tool if self.how.question.as_deref() == Some(tool) => {
                What::Questions(questions(&request["input"]["questions"]))
            }
            tool => What::Permission { tool: tool.into(), input: request["input"].clone() },
        };
        // It names the subagent by its task, told of by the call that began it.
        let begun = |task: &str| self.agents.iter().find(|(_, t)| *t == task);
        let child = |task: &str| begun(task).map_or(task, |(call, _)| call).to_string();
        Event::Asks(Ask {
            id: message["request_id"].clone(),
            child: request["agent_id"].as_str().map(child),
            what,
            raw: request["input"].clone(),
        })
        .into()
    }

    fn said(message: &Value, child: Option<String>) -> Vec<Event> {
        let blocks = list(&message["message"]["content"]).iter();
        blocks
            .filter_map(|b| match b["type"].as_str()? {
                "tool_use" => Some(Event::Tool {
                    id: text(&b["id"]),
                    name: text(&b["name"]),
                    input: b["input"].clone(),
                    child: child.clone(),
                    since: None,
                }),
                "tool_result" => Some(Event::ToolEnded {
                    id: text(&b["tool_use_id"]),
                    ok: b["is_error"] != true,
                    child: child.clone(),
                }),
                // A subagent's words do not stream: they come whole.
                "text" if child.is_some() && message["type"] == "assistant" => {
                    Some(Event::Words { text: text(&b["text"]), child: child.clone() })
                }
                _ => None,
            })
            .collect()
    }

    /// A result names the prompts it answers: several when they came during
    /// one turn. That of a turn it began itself says what began it, and
    /// answers none: a prompt that came during it has its own turn next.
    fn ended(&mut self, message: &Value) -> Event {
        match message["user_message_uuids"].as_array() {
            Some(answered) => self.prompts.retain(|p| !answered.iter().any(|a| a == p)),
            None if message["origin"].is_object() => {
                if !self.prompts.is_empty() {
                    return Event::Next;
                }
            }
            None => self.prompts.clear(),
        }
        let how = message["terminal_reason"].as_str().unwrap_or_default();
        // A cancelled turn is marked as an error too.
        let cancelled = how.starts_with("aborted");
        if !cancelled && (message["is_error"] == true || how == "api_error") {
            let said = message["result"].as_str().map(str::to_string);
            let why = said.unwrap_or_else(|| text(&message["errors"][0]));
            return Event::Ended(End::Failed(why));
        }
        let end = if cancelled { End::Cancelled } else { End::Done };
        if self.prompts.is_empty() { Event::Ended(end) } else { Event::Next }
    }
}

/// The efforts of an entry of its list of models.
fn efforts(model: &Value) -> Vec<Named> {
    levels(list(&model["supportedEffortLevels"]).iter())
}

impl Protocol for StreamJson {
    fn able(&self) -> Option<Vec<Model>> {
        Some(able(&self.models, "value", efforts))
    }

    fn limits(&mut self) -> Vec<Value> {
        vec![asks_limits()]
    }

    fn open(&mut self) -> Vec<Value> {
        // Told here each time, with nothing for it to run.
        let told = self.how.schedules.as_ref();
        let hooks = told.map(|s| json!({&s.hook: [{"hookCallbackIds": [SCHEDULES]}]}));
        vec![self.control(json!({"subtype": "initialize", "hooks": hooks}))]
    }

    fn hear(&mut self, message: &Value) -> Heard {
        let (mut events, mut send) = (Vec::new(), Vec::new());
        if let Some(id) = message["session_id"].as_str().filter(|id| !id.is_empty())
            && self.session.as_deref() != Some(id)
        {
            self.session = Some(id.into());
            events.push(Event::Session(id.into()));
        }
        if let Some(mode) =
            message["permissionMode"].as_str().filter(|_| message["type"] == "system")
        {
            self.mode.is(mode, self.how.plan_mode.as_ref());
        }
        let child = message["parent_tool_use_id"].as_str().map(str::to_string);
        match message["type"].as_str().unwrap_or_default() {
            "control_response" => {
                let answered = self.controlled(&message["response"]);
                events.extend(answered.events);
                send.extend(answered.send);
            }
            "control_request" if message["request"]["callback_id"] == SCHEDULES => {
                return self.hooked_here(message);
            }
            "control_request" => {
                let asked = self.asks(message);
                events.extend(asked.events);
                send.extend(asked.send);
            }
            "command_lifecycle" if message["state"] == "queued" => {
                events.push(Event::Arrived(text(&message["command_uuid"])));
            }
            // The wake that was set starts a turn, or a schedule does.
            "command_lifecycle" if message["wakeup_source"] == "loop_wakeup" => {
                events.extend([Event::Woke(WAKE.into()), Event::Over(WAKE.into(), None)]);
            }
            "command_lifecycle" if message["wakeup_source"] == "schedule_wakeup" => {
                events.extend(self.schedule_came());
            }
            // Our own prompt, said back.
            "user" if message["isReplay"] == true => {}
            "user" | "assistant" => {
                if message["error"] == "authentication_failed" {
                    events.push(Event::SignedOut);
                }
                let own = child.is_none();
                let told = Self::said(message, child);
                for event in &told {
                    if let Event::Tool { id, input, .. } = event {
                        self.calls.insert(id.clone(), input.clone());
                    }
                }
                events.extend(told);
                let left = &message["tool_use_result"];
                if let Some(file) = left["backgroundOutputPath"].as_str() {
                    self.outputs.insert(text(&left["backgroundTaskId"]), file.into());
                }
                if own {
                    events.extend(self.wake(message));
                    events.extend(self.listed(message));
                    events.extend(self.fills(&message["message"]));
                }
            }
            "stream_event" => {
                let event = &message["event"];
                if let Some(said) = event["delta"]["text"].as_str() {
                    events.push(Event::Words { text: said.into(), child });
                } else if event["delta"]["type"] == "thinking_delta"
                    || event["content_block"]["type"] == "thinking"
                {
                    events.push(Event::Thinking { text: text(&event["delta"]["thinking"]), child });
                }
            }
            "result" => {
                self.calls.clear();
                events.extend(self.holds(message));
                events.push(self.ended(message));
            }
            "system" => match message["subtype"].as_str().unwrap_or_default() {
                "background_tasks_changed" => events.extend(self.left_running(&message["tasks"])),
                "task_started" => events.extend(self.task_started(message)),
                // Its end: a subagent's by the call that started it, as its words are.
                "task_notification" => {
                    let how = match message["status"].as_str() {
                        Some("completed") => Some(How::Finished),
                        Some("failed") => Some(How::Failed),
                        Some("stopped" | "killed") => Some(How::Stopped),
                        _ => None,
                    };
                    let (task, call) = (text(&message["task_id"]), text(&message["tool_use_id"]));
                    self.outputs.remove(&task);
                    self.agents.remove(&call);
                    // A command goes by its own id.
                    let left = self.left.iter().position(|r| r.id == task);
                    let id = left.map_or(call, |at| self.left.remove(at).id);
                    events.push(Event::Over(id, how));
                }
                // What was said of it is of before.
                "compact_boundary" => events.push(Event::Context(None)),
                _ => {}
            },
            _ => {}
        }
        Heard { events, send }
    }

    fn prompt(&mut self, id: &str, text: &str, pictures: &[Picture]) -> Vec<Value> {
        let mode = self.how.plan_mode.clone().zip(to_plan(text));
        let Some((mode, text)) = mode else { return vec![self.say(id, text, pictures)] };
        let set = self.control(json!({"subtype": "set_permission_mode", "mode": mode}));
        self.mode.now = Some(mode);
        if text.is_empty() && pictures.is_empty() {
            self.command = Some((set["request_id"].clone(), id.into()));
            return vec![set];
        }
        vec![set, self.say(id, text, pictures)]
    }

    fn leave_plan(&mut self) -> Vec<Value> {
        let before = self.mode.leaves(self.how.plan_mode.as_ref());
        let set = |mode| self.control(json!({"subtype": "set_permission_mode", "mode": mode}));
        before.map(set).into_iter().collect()
    }

    fn cancel(&mut self) -> Vec<Value> {
        vec![self.control(json!({"subtype": "interrupt"}))]
    }

    fn stop(&mut self, id: &str) -> Vec<Value> {
        let left = self.left.iter().any(|r| r.id == id).then(|| id.to_string());
        let task = self.agents.get(id).cloned().or(left);
        let stop = |task| self.control(json!({"subtype": "stop_task", "task_id": task}));
        task.map(stop).into_iter().collect()
    }

    fn printed(&self) -> Vec<(String, Print)> {
        let file =
            |r: &Running| Some((r.id.clone(), Print::File(self.outputs.get(&r.id)?.clone())));
        self.left.iter().filter_map(file).collect()
    }

    fn pick(&mut self, pick: &Pick) -> Vec<Value> {
        let change = match pick {
            Pick::Model(id) => {
                self.picked = Some(id.clone());
                json!({"subtype": "set_model", "model": id})
            }
            Pick::Effort(id) => {
                json!({"subtype": "apply_flag_settings", "settings": {"effortLevel": id}})
            }
        };
        vec![self.control(change)]
    }

    fn answer(&mut self, ask: &Ask, answer: &Answer) -> Value {
        let response = match (answer, &ask.what) {
            (Answer::Deny, _) => {
                json!({"behavior": "deny", "message": "The person denied this."})
            }
            (_, What::Permission { .. }) => {
                json!({"behavior": "allow", "updatedInput": ask.raw})
            }
            (_, What::Questions(asked)) => {
                let answers: Map<String, Value> = asked
                    .iter()
                    .zip(picked(answer))
                    .map(|(q, labels)| (q.text.clone(), json!(labels.join(", "))))
                    .collect();
                let mut input = ask.raw.clone();
                input["answers"] = json!(answers);
                json!({"behavior": "allow", "updatedInput": input})
            }
        };
        json!({
            "type": "control_response",
            "response": {"subtype": "success", "request_id": ask.id, "response": response},
        })
    }
}
