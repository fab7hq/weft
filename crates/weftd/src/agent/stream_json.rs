//! `stream-json`: a line each way, and control requests beside the
//! conversation.

use serde_json::{Map, Value, json};

use weft_core::headless::Headless;
use weft_core::models::Model;

use super::{
    Answer, Ask, End, Event, Heard, Models, Named, Pick, Protocol, Start, What, able, cannot_show,
    command_done, levels, list, named, picked, questions, text, to_plan,
};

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
    /// The models the harness listed, and the one last picked.
    models: Value,
    picked: Option<String>,
}

/// The first control request: its answer says the harness takes prompts.
const INITIALIZE: &str = "r1";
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
            models: Value::Null,
            picked: None,
        }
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
            // Our own prompt, said back.
            "user" if message["isReplay"] == true => {}
            "user" | "assistant" => {
                if message["error"] == "authentication_failed" {
                    events.push(Event::SignedOut);
                }
                events.extend(Self::said(message, child));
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
            "result" => events.extend(self.ended(message)),
            // A subagent's work, by the call that started it, as its words are.
            "system"
                if message["subtype"] == "task_started"
                    && message["task_type"] == "local_agent" =>
            {
                events.push(Event::Child { id: text(&message["tool_use_id"]), works: true });
            }
            "system" if message["subtype"] == "task_notification" => {
                events.push(Event::Child { id: text(&message["tool_use_id"]), works: false });
            }
            _ => {}
        }
        Heard { events, send }
    }

    fn prompt(&mut self, id: &str, text: &str) -> Vec<Value> {
        let mode = self.how.plan_mode.clone().zip(to_plan(text));
        let Some((mode, text)) = mode else { return vec![self.say(id, text)] };
        let set = self.control(json!({"subtype": "set_permission_mode", "mode": mode}));
        if text.is_empty() {
            self.command = Some((set["request_id"].clone(), id.into()));
            return vec![set];
        }
        vec![set, self.say(id, text)]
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
