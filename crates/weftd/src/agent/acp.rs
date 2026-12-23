//! The Agent Client Protocol: JSON-RPC, where a turn is one long request and
//! its answer is the turn's end.

use serde_json::{Map, Value, json};

use weft_core::headless::{Headless, Lists};
use weft_core::models::Model;

use super::{
    Answer, Ask, Choice, End, Event, Heard, Models, Pick, Protocol, Question, Start, What, client,
    command_done, list, named, not_shown, picked, questions, text, to_plan,
};

pub struct Acp {
    how: Headless,
    start: Start,
    own_model: Option<String>,
    session: Option<String>,
    /// What can be set in the session, as the harness said it last.
    options: Value,
    /// Each model with its efforts, where its first answer lists them.
    models: Vec<Model>,
    calls: u64,
    /// The prompts the harness has not ended yet: the request, Weft's id of
    /// the prompt and its text.
    prompts: Vec<Prompt>,
    /// The change of mode that a typed command asked for and is not answered
    /// yet, and Weft's id of the prompt.
    command: Option<(u64, String)>,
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
    pub fn new(how: Headless, start: Start, own_model: Option<String>) -> Self {
        Acp {
            how,
            start,
            own_model,
            session: None,
            options: Value::Null,
            models: Vec::new(),
            calls: 0,
            prompts: Vec::new(),
            command: None,
        }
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
            let prompt = self.prompts.remove(at);
            let mut events = signed_out(message);
            // Its answer says that it was taken, where nothing said so before.
            if message.get("result").is_some() && !prompt.arrived {
                events.push(Event::Arrived(prompt.id));
            }
            events.extend(self.ended(end(message)));
            return Heard { events, send: Vec::new() };
        }
        let command = self.command.take_if(|(asked, _)| *asked == call);
        if let Some((_, prompt)) = command {
            let refused = message.get("error").map(refusal);
            let events = command_done(prompt, refused, self.prompts.is_empty());
            return Heard { events, send: Vec::new() };
        }
        if let Some(error) = message.get("error") {
            let mut events = signed_out(message);
            events.push(Event::Refused(refusal(error)));
            return Heard { events, send: Vec::new() };
        }
        let result = &message["result"];
        match call {
            INITIALIZE => {
                let on = self.listed(result);
                if self.start.only_lists {
                    return if self.how.signed_in.as_ref().is_some_and(|at| nobody(result, at)) {
                        Event::SignedOut.into()
                    } else {
                        on.unwrap_or(Event::Refused("it lists no models".into())).into()
                    };
                }
                let send = vec![self.begin(&result["agentCapabilities"])];
                Heard { events: Vec::new(), send }
            }
            SESSION => {
                let id = self.start.resume.clone().unwrap_or_else(|| text(&result["sessionId"]));
                self.session = Some(id.clone());
                let mut events = vec![Event::Session(id), Event::Ready];
                events.extend(self.can_set(&result["configOptions"]));
                Heard { events, send: self.begin_on_own(&result["models"]) }
            }
            _ => Heard::default(),
        }
    }

    /// Its models, as its first answer lists them, and the one it starts on.
    fn listed(&mut self, answer: &Value) -> Option<Event> {
        let Some(Lists::Answered { at, efforts, effort }) = &self.how.lists else { return None };
        let said = answer.pointer(at)?;
        let models = list(&said["availableModels"]);
        let one = |m: &Value| Model {
            id: text(&m["modelId"]),
            name: text(&m["name"]),
            efforts: named(m.pointer(efforts).unwrap_or(&Value::Null), "value", "label"),
        };
        self.models = models.iter().map(one).collect();
        let on = models.iter().find(|m| m["modelId"] == said["currentModelId"]);
        Some(Event::Models(Models {
            model: text(&said["currentModelId"]),
            models: named(&said["availableModels"], "modelId", "name"),
            effort: on.and_then(|m| m.pointer(effort)?.as_str()).map(str::to_string),
            efforts: on.map(|m| one(m).efforts).unwrap_or_default(),
        }))
    }

    fn say(&mut self, id: &str, text: &str) -> Value {
        let prompt = json!([{"type": "text", "text": text}]);
        let params = json!({"sessionId": self.session, "prompt": prompt});
        let request = self.call("session/prompt", params);
        let (id, text) = (id.to_string(), text.to_string());
        self.prompts.push(Prompt { call: self.calls, id, text, arrived: false });
        request
    }

    /// The person's own model, for a harness that began on another one.
    fn begin_on_own(&mut self, models: &Value) -> Vec<Value> {
        let own = self.own_model.take();
        let listed = list(&models["availableModels"]).iter();
        let own = listed.clone().find(|m| m["name"].as_str() == own.as_deref());
        let Some(id) = own.map(|m| &m["modelId"]).filter(|id| **id != models["currentModelId"])
        else {
            return Vec::new();
        };
        let params = json!({"sessionId": self.session, "modelId": id});
        vec![self.call("session/set_model", params)]
    }

    fn can_set(&mut self, options: &Value) -> Option<Event> {
        if !options.is_array() || self.options == *options {
            return None;
        }
        self.options = options.clone();
        let model = self.option("model");
        let effort = self.option("thought_level");
        Some(Event::Models(Models {
            model: text(&model["currentValue"]),
            models: named(&model["options"], "value", "name"),
            effort: effort["currentValue"].as_str().map(str::to_string),
            efforts: named(&effort["options"], "value", "name"),
        }))
    }

    fn option(&self, category: &str) -> &Value {
        let of = |o: &&Value| o["category"] == category;
        list(&self.options).iter().find(of).unwrap_or(&Value::Null)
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
            method if self.how.plan_ready.as_deref() == Some(method) => {
                What::Permission { tool: method.into(), input: params.clone() }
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

    /// A subagent began its work or ended it, as the harness says beside the
    /// protocol.
    fn subagent(&self, message: &Value) -> Option<Event> {
        let how = self.how.subagents.as_ref().filter(|s| message["method"] == *s.method)?;
        let update = &message["params"]["update"];
        let kind = update["sessionUpdate"].as_str()?;
        let works = (kind == how.began).then_some(true).or((kind == how.ended).then_some(false))?;
        Some(Event::Child { id: text(&update[&how.id]), works })
    }

    /// A turn the harness began itself is over. One of a prompt ends with that
    /// prompt's answer.
    fn own_turn(&self, message: &Value) -> Option<Event> {
        let how = self.how.own_turn.as_ref().filter(|t| message["method"] == *t.method)?;
        let params = &message["params"];
        let over = params["update"]["sessionUpdate"] == *how.ended;
        let own = self.prompts.is_empty() && self.child(params).is_none();
        (over && own).then(|| Event::Ended(stopped(&params["update"][&how.how])))
    }
}

fn update(update: &Value, child: Option<String>) -> Option<Event> {
    let id = || text(&update["toolCallId"]);
    match update["sessionUpdate"].as_str()? {
        "agent_message_chunk" => {
            Some(Event::Words { text: text(&update["content"]["text"]), child })
        }
        "agent_thought_chunk" => Some(Event::Thinking { child }),
        "tool_call" => Some(Event::Tool {
            id: id(),
            name: text(update.get("name").unwrap_or(&update["title"])),
            input: update["rawInput"].clone(),
            child,
            since: None,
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
    stopped(&message["result"]["stopReason"])
}

fn stopped(why: &Value) -> End {
    match why.as_str().unwrap_or_default() {
        "end_turn" => End::Done,
        "cancelled" => End::Cancelled,
        why => End::Failed(why.replace('_', " ")),
    }
}

/// Its first answer says who is signed in, with no session opened.
pub fn asks_account() -> Vec<Value> {
    let params = json!({"protocolVersion": 1, "clientCapabilities": {}});
    vec![json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": params})]
}

fn nobody(answer: &Value, signed_in: &str) -> bool {
    answer.pointer(signed_in).is_none_or(Value::is_null)
}

/// The protocol's own error for it, or the provider's status beside another.
fn signed_out(message: &Value) -> Vec<Event> {
    const AUTH_REQUIRED: i64 = -32000;
    let error = &message["error"];
    let out = error["code"] == AUTH_REQUIRED || error["data"]["http_status"] == 401;
    out.then_some(Event::SignedOut).into_iter().collect()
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
        options: options(field)
            .iter()
            .map(|o| Choice { label: text(&o["title"]), about: text(&o["description"]) })
            .collect(),
        many: field["type"] == "array",
    }
}

/// What a form's field is answered with: the values of the options picked.
fn chosen(field: &Value, labels: &[&String]) -> Value {
    let picked = options(field).iter().filter(|o| labels.iter().any(|l| o["title"] == **l));
    let mut values = picked.map(|o| o["const"].clone());
    if field["type"] == "array" { values.collect() } else { values.next().unwrap_or_default() }
}

impl Protocol for Acp {
    fn able(&self) -> Option<Vec<Model>> {
        (!self.models.is_empty()).then(|| self.models.clone())
    }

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
                let child = self.child(params);
                match params["update"]["sessionUpdate"].as_str() {
                    Some("config_option_update") if child.is_none() => {
                        self.can_set(&params["update"]["configOptions"]).into()
                    }
                    _ => update(&params["update"], child).into(),
                }
            }
            (Some(_), None) => {
                let mut heard = self.arrived(message);
                heard.events.extend(self.subagent(message));
                heard.events.extend(self.own_turn(message));
                heard
            }
            (None, _) => self.answered(message),
        }
    }

    /// The protocol itself answers a prompt when its turn is over.
    fn signs_at_once(&self) -> bool {
        self.how.queue.is_some()
    }

    fn prompt(&mut self, id: &str, text: &str) -> Vec<Value> {
        let mode = self.how.plan_mode.clone().zip(to_plan(text));
        let Some((mode, text)) = mode else { return vec![self.say(id, text)] };
        let params = json!({"sessionId": self.session, "modeId": mode});
        let set = self.call("session/set_mode", params);
        if text.is_empty() {
            self.command = Some((self.calls, id.into()));
            return vec![set];
        }
        vec![set, self.say(id, text)]
    }

    fn cancel(&mut self) -> Vec<Value> {
        if self.prompts.is_empty() {
            return Vec::new();
        }
        let params = json!({"sessionId": self.session});
        vec![json!({"jsonrpc": "2.0", "method": "session/cancel", "params": params})]
    }

    fn pick(&mut self, pick: &Pick) -> Vec<Value> {
        let (category, value) = match pick {
            Pick::Model(id) => ("model", id),
            Pick::Effort(id) => ("thought_level", id),
        };
        let id = self.option(category)["id"].clone();
        let params = json!({"sessionId": self.session, "configId": id, "value": value});
        vec![self.call("session/set_config_option", params)]
    }

    fn answer(&mut self, ask: &Ask, answer: &Answer) -> Value {
        let raw = &ask.raw;
        let result = match &ask.what {
            What::Permission { tool, .. } if self.how.plan_ready.as_ref() == Some(tool) => {
                let yes = *answer == Answer::Allow;
                json!({"outcome": if yes { "approved" } else { "rejected" }})
            }
            What::Permission { .. } => permitted(&raw["options"], *answer == Answer::Allow),
            What::Questions(_) if *answer == Answer::Deny => match raw.get("requestedSchema") {
                Some(_) => json!({"action": "decline"}),
                None => json!({"outcome": "cancelled"}),
            },
            What::Questions(_) if raw.get("requestedSchema").is_some() => {
                let mut content = Map::new();
                for ((name, field), labels) in fields(raw).iter().zip(picked(answer)) {
                    let named = |l: &&String| options(field).iter().any(|o| o["title"] == ***l);
                    let (of_its, own): (Vec<&String>, Vec<&String>) =
                        labels.iter().partition(named);
                    if !of_its.is_empty() {
                        content.insert((*name).clone(), chosen(field, &of_its));
                    }
                    // The form's own field for the person's words.
                    if let Some(own) = own.first() {
                        content.insert(format!("{name}_other"), json!(own));
                    }
                }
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
