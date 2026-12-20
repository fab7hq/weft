//! The Agent Client Protocol: JSON-RPC, where a turn is one long request and
//! its answer is the turn's end.

use serde_json::{Map, Value, json};

use weft_core::headless::Headless;

use super::{
    Answer, Ask, End, Event, Heard, Protocol, Question, Start, What, client, list, not_shown,
    picked, questions, text,
};

pub struct Acp {
    how: Headless,
    start: Start,
    session: Option<String>,
    calls: u64,
    /// The prompts the harness has not ended yet: the request, Weft's id of
    /// the prompt and its text.
    prompts: Vec<Prompt>,
}

struct Prompt {
    call: u64,
    id: String,
    text: String,
    arrived: bool,
}

const INITIALIZE: u64 = 1;
const SESSION: u64 = 2;

impl Acp {
    pub fn new(how: Headless, start: Start) -> Self {
        Acp { how, start, session: None, calls: 0, prompts: Vec::new() }
    }

    fn call(&mut self, method: &str, params: Value) -> Value {
        self.calls += 1;
        json!({"jsonrpc": "2.0", "id": self.calls, "method": method, "params": params})
    }

    /// The session, new or gone on with: without its history replayed where
    /// the harness can do that.
    fn begin(&mut self, abilities: &Value) -> Value {
        let mut at = json!({"cwd": self.start.folder, "mcpServers": []});
        let Some(id) = self.start.resume.clone() else { return self.call("session/new", at) };
        at["sessionId"] = json!(id);
        let resumes = !abilities["sessionCapabilities"]["resume"].is_null();
        self.call(if resumes { "session/resume" } else { "session/load" }, at)
    }

    fn answered(&mut self, message: &Value) -> Heard {
        let call = message["id"].as_u64().unwrap_or_default();
        if let Some(at) = self.prompts.iter().position(|p| p.call == call) {
            self.prompts.remove(at);
            return self.ended(end(message)).into();
        }
        if let Some(error) = message.get("error") {
            return Event::Refused(refusal(error)).into();
        }
        let result = &message["result"];
        match call {
            INITIALIZE => {
                let send = vec![self.begin(&result["agentCapabilities"])];
                Heard { events: Vec::new(), send }
            }
            SESSION => {
                let id = self.start.resume.clone().unwrap_or_else(|| text(&result["sessionId"]));
                self.session = Some(id.clone());
                Heard { events: vec![Event::Session(id), Event::Ready], send: Vec::new() }
            }
            _ => Heard::default(),
        }
    }

    /// Some end a prompt's request as soon as another one comes, its turn still
    /// running; others go on with the next. None is at rest until the last one
    /// is answered.
    fn ended(&self, end: End) -> Option<Event> {
        let rests = self.prompts.is_empty() || matches!(end, End::Failed(_));
        rests.then_some(Event::Ended(end))
    }

    /// The subagent a message is about: another session than this one, or a
    /// call whose id holds the subagent's own before it.
    fn child(&self, params: &Value) -> Option<String> {
        let named = self.how.child.as_ref().and_then(|at| params.pointer(at)?.as_str());
        let of = named.or(params["sessionId"].as_str()).map(str::to_string);
        let id =
            params["toolCall"]["toolCallId"].as_str().or(params["update"]["toolCallId"].as_str());
        of.filter(|of| self.session.as_ref() != Some(of))
            .or_else(|| id?.split_once(':').map(|(child, _)| child.to_string()))
    }

    fn asks(&self, message: &Value) -> Heard {
        let params = &message["params"];
        let what = match message["method"].as_str().unwrap_or_default() {
            "session/request_permission" => {
                let call = &params["toolCall"];
                What::Permission { tool: text(&call["title"]), input: call["rawInput"].clone() }
            }
            "elicitation/create" if params["mode"] == "form" => {
                What::Questions(fields(params).iter().map(|(_, q)| form(q)).collect())
            }
            method if self.how.question.as_deref() == Some(method) => {
                What::Questions(questions(&params["questions"]))
            }
            method => return not_shown(message, method),
        };
        let child = self.child(params);
        Event::Asks(Ask { id: message["id"].clone(), child, what, raw: params.clone() }).into()
    }

    /// The harness names the prompts it holds by their text alone, the ends
    /// trimmed: each is the first of those sent that it can be.
    fn arrived(&mut self, message: &Value) -> Heard {
        let Some(queue) = self.how.queue.as_ref().filter(|q| message["method"] == *q.method) else {
            return Heard::default();
        };
        let params = &message["params"];
        let waiting = list(&params[&queue.waiting]).iter().map(|e| &e["text"]);
        let mut events = Vec::new();
        let texts = waiting.chain([&params[&queue.running]]).filter_map(Value::as_str);
        let mut left: Vec<&str> = texts.map(str::trim).collect();
        for prompt in &mut self.prompts {
            let Some(at) = left.iter().position(|t| *t == prompt.text.trim()) else { continue };
            left.remove(at);
            if !prompt.arrived {
                prompt.arrived = true;
                events.push(Event::Arrived(prompt.id.clone()));
            }
        }
        Heard { events, send: Vec::new() }
    }
}

fn update(update: &Value, child: Option<String>) -> Option<Event> {
    let id = || text(&update["toolCallId"]);
    match update["sessionUpdate"].as_str()? {
        "agent_message_chunk" => {
            Some(Event::Words { text: text(&update["content"]["text"]), child })
        }
        "tool_call" => Some(Event::Tool {
            id: id(),
            name: text(update.get("name").unwrap_or(&update["title"])),
            input: update["rawInput"].clone(),
            child,
        }),
        "tool_call_update" => {
            let ok = update["status"] == "completed";
            (ok || update["status"] == "failed").then(|| Event::ToolEnded { id: id(), ok, child })
        }
        _ => None,
    }
}

fn end(message: &Value) -> End {
    if let Some(error) = message.get("error") {
        return End::Failed(refusal(error));
    }
    match message["result"]["stopReason"].as_str().unwrap_or_default() {
        "end_turn" => End::Done,
        "cancelled" => End::Cancelled,
        why => End::Failed(why.replace('_', " ")),
    }
}

fn refusal(error: &Value) -> String {
    let detail = error["data"].as_str().or(error["data"]["message"].as_str());
    detail.map_or_else(|| text(&error["message"]), str::to_string)
}

/// A form's questions with options, by the name each is answered under.
fn fields(params: &Value) -> Vec<(&String, &Value)> {
    let fields = params["requestedSchema"]["properties"].as_object();
    fields.into_iter().flatten().filter(|(_, q)| !options(q).is_empty()).collect()
}

fn options(field: &Value) -> &[Value] {
    list(field.get("oneOf").unwrap_or(&field["items"]["anyOf"]))
}

fn form(field: &Value) -> Question {
    Question {
        text: text(&field["title"]),
        options: options(field).iter().map(|o| text(&o["title"])).collect(),
        many: field["type"] == "array",
    }
}

/// What a form's field is answered with: the values of the options picked.
fn chosen(field: &Value, labels: &[String]) -> Value {
    let picked = options(field).iter().filter(|o| labels.iter().any(|l| o["title"] == *l));
    let mut values = picked.map(|o| o["const"].clone());
    if field["type"] == "array" { values.collect() } else { values.next().unwrap_or_default() }
}

impl Protocol for Acp {
    fn open(&mut self) -> Vec<Value> {
        let able = json!({
            "fs": {"readTextFile": false, "writeTextFile": false},
            "terminal": false,
            "elicitation": {"form": {}},
            "subagents": {},
        });
        let hello =
            json!({"protocolVersion": 1, "clientInfo": client(), "clientCapabilities": able});
        vec![self.call("initialize", hello)]
    }

    fn hear(&mut self, message: &Value) -> Heard {
        match (message["method"].as_str(), message.get("id")) {
            (Some(_), Some(_)) => self.asks(message),
            (Some("session/update"), None) => {
                let params = &message["params"];
                update(&params["update"], self.child(params)).into()
            }
            (Some(_), None) => self.arrived(message),
            (None, _) => self.answered(message),
        }
    }

    fn prompt(&mut self, id: &str, text: &str) -> Value {
        let prompt = json!([{"type": "text", "text": text}]);
        let params = json!({"sessionId": self.session, "prompt": prompt});
        let request = self.call("session/prompt", params);
        let (id, text) = (id.to_string(), text.to_string());
        self.prompts.push(Prompt { call: self.calls, id, text, arrived: false });
        request
    }

    fn cancel(&mut self) -> Vec<Value> {
        if self.prompts.is_empty() {
            return Vec::new();
        }
        let params = json!({"sessionId": self.session});
        vec![json!({"jsonrpc": "2.0", "method": "session/cancel", "params": params})]
    }

    fn answer(&mut self, ask: &Ask, answer: &Answer) -> Value {
        let raw = &ask.raw;
        let result = match &ask.what {
            What::Permission { .. } => permitted(&raw["options"], *answer == Answer::Allow),
            What::Questions(_) if *answer == Answer::Deny => match raw.get("requestedSchema") {
                Some(_) => json!({"action": "decline"}),
                None => json!({"outcome": "cancelled"}),
            },
            What::Questions(_) if raw.get("requestedSchema").is_some() => {
                let content: Map<String, Value> = fields(raw)
                    .iter()
                    .zip(picked(answer))
                    .map(|((name, field), labels)| ((*name).clone(), chosen(field, labels)))
                    .collect();
                json!({"action": "accept", "content": content})
            }
            What::Questions(asked) => {
                let answers: Map<String, Value> = asked
                    .iter()
                    .zip(picked(answer))
                    .map(|(q, labels)| (q.text.clone(), json!(labels)))
                    .collect();
                json!({"outcome": "accepted", "answers": answers})
            }
        };
        json!({"jsonrpc": "2.0", "id": ask.id, "result": result})
    }
}

/// The harness's own option for a yes or a no to this request alone. Without
/// one, the request is cancelled: nothing wider is ever picked.
fn permitted(options: &Value, yes: bool) -> Value {
    let want = if yes { "allow_once" } else { "reject_once" };
    match list(options).iter().find(|o| o["kind"] == want) {
        Some(o) => json!({"outcome": {"outcome": "selected", "optionId": o["optionId"]}}),
        None => json!({"outcome": {"outcome": "cancelled"}}),
    }
}
