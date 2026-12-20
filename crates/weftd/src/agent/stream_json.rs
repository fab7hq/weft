//! `stream-json`: a line each way, and control requests beside the
//! conversation.

use serde_json::{Map, Value, json};

use weft_core::headless::Headless;

use super::{
    Answer, Ask, End, Event, Heard, Protocol, Start, What, cannot_show, list, picked, questions,
    text,
};

pub struct StreamJson {
    how: Headless,
    /// The session's id, once it is known.
    session: Option<String>,
    /// Control requests sent so far.
    asked: u64,
    /// The prompts sent and not answered yet.
    prompts: Vec<String>,
}

/// The first control request: its answer says the harness takes prompts.
const INITIALIZE: &str = "r1";

impl StreamJson {
    pub fn new(how: Headless, start: Start) -> Self {
        StreamJson { how, session: start.resume, asked: 0, prompts: Vec::new() }
    }

    fn control(&mut self, request: Value) -> Value {
        self.asked += 1;
        let id = format!("r{}", self.asked);
        json!({"type": "control_request", "request_id": id, "request": request})
    }

    fn controlled(response: &Value) -> Option<Event> {
        if response["subtype"] == "error" {
            return Some(Event::Refused(text(&response["error"])));
        }
        (response["request_id"] == INITIALIZE).then_some(Event::Ready)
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

impl Protocol for StreamJson {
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
            "control_response" => events.extend(Self::controlled(&message["response"])),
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
            "user" | "assistant" => events.extend(Self::said(message, child)),
            "stream_event" => {
                if let Some(said) = message["event"]["delta"]["text"].as_str() {
                    events.push(Event::Words { text: said.into(), child });
                }
            }
            "result" => events.extend(self.ended(message)),
            _ => {}
        }
        Heard { events, send }
    }

    fn prompt(&mut self, id: &str, text: &str) -> Value {
        self.prompts.push(id.into());
        json!({
            "type": "user",
            "uuid": id,
            "session_id": self.session.as_deref().unwrap_or_default(),
            "parent_tool_use_id": null,
            "message": {"role": "user", "content": [{"type": "text", "text": text}]},
        })
    }

    fn cancel(&mut self) -> Vec<Value> {
        if self.prompts.is_empty() {
            return Vec::new();
        }
        vec![self.control(json!({"subtype": "interrupt"}))]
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
