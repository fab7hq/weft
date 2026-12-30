//! `stream-json`: a line each way, and control requests beside the
//! conversation.

use std::collections::HashMap;

use serde_json::{Map, Value, json};

use weft_core::headless::Headless;
use weft_core::models::Model;

use super::{
    Answer, Ask, End, Event, Heard, Kind, Mode, Models, Named, Pick, Protocol, Running, Start,
    What, able, cannot_show, command_done, levels, list, named, picked, questions, text, to_plan,
};
use crate::turns::now_millis;

pub struct StreamJson {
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
    /// The commands the tools were given, by their call, during a turn: what
    /// is left running is told by its call.
    commands: HashMap<String, String>,
    /// What was left running, as it was last told.
    left: Vec<Running>,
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

/// Whether two names are of one model: one may say its context's size after
/// it, as `name[1m]`.
fn same(a: &str, b: &str) -> bool {
    let name = |s: &'_ str| s.split('[').next().unwrap_or_default().to_string();
    name(a) == name(b)
}

impl StreamJson {
    pub fn new(how: Headless, start: Start) -> Self {
        StreamJson {
            how,
            session: start.resume,
            asked: 0,
            prompts: Vec::new(),
            command: None,
            mode: Mode::default(),
            models: Value::Null,
            picked: None,
            commands: HashMap::new(),
            left: Vec::new(),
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
                known.unwrap_or_else(|| Running {
                    id,
                    kind: Kind::Command,
                    name: text(&t["description"]),
                    since: t["start_time"].as_i64().unwrap_or_else(now_millis),
                    at: None,
                })
            })
            .collect();
        let was = std::mem::replace(&mut self.left, now);
        let over = was.iter().filter(|r| !self.left.iter().any(|n| n.id == r.id));
        let mut events: Vec<_> = over.map(|r| Event::Over(r.id.clone())).collect();
        let new = self.left.iter().filter(|n| !was.iter().any(|r| r.id == n.id));
        events.extend(new.cloned().map(Event::Began));
        events
    }

    /// A task started: a subagent, or a command, whose call says the command
    /// itself. A command that its turn waits for is not left running.
    fn task_started(&mut self, message: &Value) -> Option<Event> {
        let call = text(&message["tool_use_id"]);
        if message["task_type"] == "local_agent" {
            return Some(Event::Began(Running {
                id: call,
                kind: Kind::Agent,
                name: text(&message["description"]),
                since: now_millis(),
                at: None,
            }));
        }
        let command = self.commands.get(&call)?;
        let left = self.left.iter_mut().find(|r| message["task_id"] == *r.id)?;
        left.name.clone_from(command);
        Some(Event::Began(left.clone()))
    }

    /// What a tool's result says of the session's own wake: when it is set
    /// for, or zero once it is taken back.
    fn wake(message: &Value) -> Option<Event> {
        let at = message["tool_use_result"]["scheduledFor"].as_i64()?;
        if at == 0 {
            return Some(Event::Over(WAKE.into()));
        }
        Some(Event::Began(Running {
            id: WAKE.into(),
            kind: Kind::Wake,
            name: String::new(),
            since: now_millis(),
            at: Some(at),
        }))
    }

    fn control(&mut self, request: Value) -> Value {
        self.asked += 1;
        let id = format!("r{}", self.asked);
        json!({"type": "control_request", "request_id": id, "request": request})
    }

    fn controlled(&mut self, response: &Value) -> Heard {
        let command = self.command.take_if(|(call, _)| *call == response["request_id"]);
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

    fn say(&mut self, id: &str, text: &str) -> Value {
        self.prompts.push(id.into());
        json!({
            "type": "user",
            "uuid": id,
            "session_id": self.session.as_deref().unwrap_or_default(),
            "parent_tool_use_id": null,
            "message": {"role": "user", "content": [{"type": "text", "text": text}]},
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
        Event::Asks(Ask {
            id: message["request_id"].clone(),
            child: request["agent_id"].as_str().map(str::to_string),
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
    /// one turn.
    fn ended(&mut self, message: &Value) -> Option<Event> {
        match message["user_message_uuids"].as_array() {
            Some(answered) => self.prompts.retain(|p| !answered.iter().any(|a| a == p)),
            None => self.prompts.clear(),
        }
        let how = message["terminal_reason"].as_str().unwrap_or_default();
        // A cancelled turn is marked as an error too.
        let cancelled = how.starts_with("aborted");
        if !cancelled && (message["is_error"] == true || how == "api_error") {
            let said = message["result"].as_str().map(str::to_string);
            let why = said.unwrap_or_else(|| text(&message["errors"][0]));
            return Some(Event::Ended(End::Failed(why)));
        }
        let end = if cancelled { End::Cancelled } else { End::Done };
        self.prompts.is_empty().then_some(Event::Ended(end))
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

    fn open(&mut self) -> Vec<Value> {
        vec![self.control(json!({"subtype": "initialize", "hooks": null}))]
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
            "control_request" => {
                let asked = self.asks(message);
                events.extend(asked.events);
                send.extend(asked.send);
            }
            "command_lifecycle" if message["state"] == "queued" => {
                events.push(Event::Arrived(text(&message["command_uuid"])));
            }
            // The wake that was set starts a turn. One of a schedule the
            // app keeps, and restores with the session, has another source.
            "command_lifecycle" if message["wakeup_source"] == "loop_wakeup" => {
                events.push(Event::Over(WAKE.into()));
            }
            // Our own prompt, said back.
            "user" if message["isReplay"] == true => {}
            "user" | "assistant" => {
                if message["error"] == "authentication_failed" {
                    events.push(Event::SignedOut);
                }
                let told = Self::said(message, child);
                for event in &told {
                    if let Event::Tool { id, input, .. } = event
                        && let Some(command) = self.how.request.command(input)
                    {
                        self.commands.insert(id.clone(), command.into());
                    }
                }
                events.extend(told);
                events.extend(Self::wake(message));
            }
            "stream_event" => {
                let event = &message["event"];
                if let Some(said) = event["delta"]["text"].as_str() {
                    events.push(Event::Words { text: said.into(), child });
                } else if event["delta"]["type"] == "thinking_delta"
                    || event["content_block"]["type"] == "thinking"
                {
                    events.push(Event::Thinking { child });
                }
            }
            "result" => {
                self.commands.clear();
                events.extend(self.ended(message));
            }
            "system" => match message["subtype"].as_str().unwrap_or_default() {
                "background_tasks_changed" => events.extend(self.left_running(&message["tasks"])),
                "task_started" => events.extend(self.task_started(message)),
                // A subagent's end, by the call that started it, as its words are.
                "task_notification" => events.push(Event::Over(text(&message["tool_use_id"]))),
                _ => {}
            },
            _ => {}
        }
        Heard { events, send }
    }

    fn prompt(&mut self, id: &str, text: &str) -> Vec<Value> {
        let mode = self.how.plan_mode.clone().zip(to_plan(text));
        let Some((mode, text)) = mode else { return vec![self.say(id, text)] };
        let set = self.control(json!({"subtype": "set_permission_mode", "mode": mode}));
        self.mode.now = Some(mode);
        if text.is_empty() {
            self.command = Some((set["request_id"].clone(), id.into()));
            return vec![set];
        }
        vec![set, self.say(id, text)]
    }

    fn leave_plan(&mut self) -> Vec<Value> {
        let before = self.mode.leaves(self.how.plan_mode.as_ref());
        let set = |mode| self.control(json!({"subtype": "set_permission_mode", "mode": mode}));
        before.map(set).into_iter().collect()
    }

    fn cancel(&mut self) -> Vec<Value> {
        if self.prompts.is_empty() {
            return Vec::new();
        }
        vec![self.control(json!({"subtype": "interrupt"}))]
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
