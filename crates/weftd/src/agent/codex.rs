//! Codex's app server: JSON-RPC, one thread for the session.

use serde_json::{Map, Value, json};

use super::{
    Answer, Ask, End, Event, Heard, Protocol, Start, What, client, not_shown, picked, questions,
    text,
};

pub struct Codex {
    start: Start,
    thread: Option<String>,
    turn: Option<String>,
    /// The item that started last: a request about files names it and holds
    /// nothing of the change itself.
    item: Value,
    calls: u64,
}

const INITIALIZE: u64 = 1;
const THREAD: u64 = 2;

impl Codex {
    pub fn new(start: Start) -> Self {
        Codex { start, thread: None, turn: None, item: Value::Null, calls: 0 }
    }

    fn call(&mut self, method: &str, params: Value) -> Value {
        self.calls += 1;
        json!({"id": self.calls, "method": method, "params": params})
    }

    fn answered(&mut self, message: &Value) -> Heard {
        if let Some(error) = message.get("error") {
            return Event::Refused(text(&error["message"])).into();
        }
        match message["id"].as_u64() {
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
                Heard { events: vec![Event::Session(id), Event::Ready], send: Vec::new() }
            }
            _ => Heard::default(),
        }
    }

    /// The subagent a message is about: another thread than the session's.
    fn child(&self, params: &Value) -> Option<String> {
        let of = params["threadId"].as_str()?;
        (self.thread.as_deref() != Some(of)).then(|| of.to_string())
    }

    fn asks(&self, message: &Value) -> Heard {
        let params = &message["params"];
        let what = match message["method"].as_str().unwrap_or_default() {
            "item/tool/requestUserInput" => What::Questions(questions(&params["questions"])),
            "item/commandExecution/requestApproval" => {
                What::Permission { tool: "command".into(), input: params["command"].clone() }
            }
            "item/fileChange/requestApproval" => {
                let known = self.item["id"] == params["itemId"];
                let input = if known { &self.item["changes"] } else { &params["reason"] };
                What::Permission { tool: "files".into(), input: input.clone() }
            }
            method => return not_shown(message, method),
        };
        let child = self.child(params);
        Event::Asks(Ask { id: message["id"].clone(), child, what, raw: params.clone() }).into()
    }

    fn told(&mut self, method: &str, params: &Value) -> Option<Event> {
        let child = self.child(params);
        match method {
            "turn/started" if child.is_none() => {
                self.turn = Some(text(&params["turn"]["id"]));
                None
            }
            "turn/completed" if child.is_none() => {
                self.turn = None;
                Some(Event::Ended(match params["turn"]["status"].as_str() {
                    Some("interrupted") => End::Cancelled,
                    Some("failed") => End::Failed(text(&params["turn"]["error"]["message"])),
                    _ => End::Done,
                }))
            }
            "item/agentMessage/delta" => Some(Event::Words { text: text(&params["delta"]), child }),
            "item/started" | "item/completed" => {
                if method == "item/started" {
                    self.item = params["item"].clone();
                }
                item(&params["item"], method == "item/started", child)
            }
            _ => None,
        }
    }
}

/// What a thread's item says as it starts or is done.
fn item(item: &Value, starts: bool, child: Option<String>) -> Option<Event> {
    let id = text(&item["id"]);
    match item["type"].as_str()? {
        "userMessage" if !starts => Some(Event::Arrived(text(&item["clientId"])))
            .filter(|_| child.is_none() && item["clientId"].is_string()),
        "userMessage" | "agentMessage" | "reasoning" => None,
        name if starts => {
            let input = item.get("command").unwrap_or(item).clone();
            Some(Event::Tool { id, name: name.into(), input, child })
        }
        _ => {
            let exit = item["exitCode"].as_i64().unwrap_or(0);
            Some(Event::ToolEnded { id, ok: item["status"] == "completed" && exit == 0, child })
        }
    }
}

impl Protocol for Codex {
    fn open(&mut self) -> Vec<Value> {
        let hello = json!({"clientInfo": client(), "capabilities": {"experimentalApi": true}});
        vec![self.call("initialize", hello)]
    }

    fn hear(&mut self, message: &Value) -> Heard {
        match (message["method"].as_str(), message.get("id")) {
            (Some(_), Some(_)) => self.asks(message),
            (Some(method), None) => self.told(method, &message["params"]).into(),
            (None, _) => self.answered(message),
        }
    }

    fn prompt(&mut self, id: &str, text: &str) -> Value {
        let input = json!([{"type": "text", "text": text, "text_elements": []}]);
        let params = json!({"threadId": self.thread, "input": input, "clientUserMessageId": id});
        self.call("turn/start", params)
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

    fn answer(&mut self, ask: &Ask, answer: &Answer) -> Value {
        let result = match &ask.what {
            What::Permission { .. } if *answer == Answer::Allow => json!({"decision": "accept"}),
            What::Permission { .. } => json!({"decision": "decline"}),
            What::Questions(_) => {
                let asked = super::list(&ask.raw["questions"]).iter();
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
