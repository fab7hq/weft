//! The Agent Client Protocol: JSON-RPC, where a turn is one long request and
//! its answer is the turn's end.

use std::sync::mpsc::Sender;

use serde_json::{Map, Value, json};

use weft_core::headless::Headless;
use weft_core::models::Model;

use super::{
    Answer, Ask, Choice, End, Event, Heard, Kind, Mode, Models, Named, Pick, Protocol, Question,
    Running, Start, What, client, command_done, list, named, not_shown, picked, questions, text,
    to_plan,
};
use crate::turns::now_millis;

pub struct Acp {
    how: Headless,
    start: Start,
    own_model: Option<String>,
    session: Option<String>,
    /// What can be set in the session, as the harness said it last.
    options: Value,
    /// Each model with its efforts, once they were asked for.
    models: Vec<Model>,
    calls: u64,
    /// The prompts the harness has not ended yet: the request and Weft's id of
    /// the prompt.
    prompts: Vec<Prompt>,
    /// The change of mode that a typed command asked for and is not answered
    /// yet, and Weft's id of the prompt.
    command: Option<(u64, String)>,
    mode: Mode,
    /// The past it is asked for, as far as it has said it.
    past: Option<Past>,
    /// The models still to be asked for their efforts, and what the session
    /// began on.
    asking: Option<Asking>,
}

struct Past {
    call: u64,
    said: Vec<Value>,
    to: Sender<Vec<Value>>,
}

struct Asking {
    call: u64,
    on: Models,
    /// By their place among the models, the last of them asked for now.
    left: Vec<usize>,
}

struct Prompt {
    call: u64,
    id: String,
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
            mode: Mode::default(),
            past: None,
            asking: None,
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
        if let Some(past) = self.past.take_if(|p| p.call == call) {
            // Without an answer that it did, nobody is told a part of it.
            if message.get("result").is_some() {
                let _ = past.to.send(past.said);
            }
            return Heard::default();
        }
        if self.asking.as_ref().is_some_and(|a| a.call == call) {
            return self.efforts_said(&message["result"]["configOptions"]);
        }
        if let Some(error) = message.get("error") {
            let mut events = signed_out(message);
            events.push(Event::Refused(refusal(error)));
            return Heard { events, send: Vec::new() };
        }
        let result = &message["result"];
        match call {
            INITIALIZE => {
                let signed_in = self.how.signed_in.as_ref();
                if self.start.only_lists && signed_in.is_some_and(|at| nobody(result, at)) {
                    return Event::SignedOut.into();
                }
                let send = vec![self.begin(&result["agentCapabilities"])];
                Heard { events: Vec::new(), send }
            }
            SESSION => {
                let id = self.start.resume.clone().unwrap_or_else(|| text(&result["sessionId"]));
                self.session = Some(id.clone());
                if self.start.only_lists {
                    let mut heard = self.ask_efforts(&result["configOptions"]);
                    heard.events.insert(0, Event::Session(id));
                    return heard;
                }
                if let Some(mode) = result["modes"]["currentModeId"].as_str() {
                    self.mode.is(mode, self.how.plan_mode.as_ref());
                }
                let mut events = vec![Event::Session(id), Event::Ready];
                events.extend(self.can_set(&result["configOptions"]));
                Heard { events, send: self.begin_on_own(&result["models"]) }
            }
            _ => Heard::default(),
        }
    }

    /// A session tells the efforts of the model it is on alone: put it on each
    /// of the others in turn. Nothing is said in it.
    fn ask_efforts(&mut self, options: &Value) -> Heard {
        self.options = options.clone();
        let on = self.in_effect();
        if on.models.is_empty() {
            return Event::Refused("it lists no models".into()).into();
        }
        let model = |m: &Named| Model {
            id: m.id.clone(),
            name: m.name.clone(),
            efforts: if m.id == on.model { on.efforts.clone() } else { Vec::new() },
        };
        self.models = on.models.iter().map(model).collect();
        let others = (0..on.models.len()).rev().filter(|n| on.models[*n].id != on.model);
        let left = others.collect();
        self.asking = Some(Asking { call: 0, on, left });
        self.ask_next()
    }

    /// The efforts of the one asked for last; none where it was refused.
    fn efforts_said(&mut self, options: &Value) -> Heard {
        let asked = self.asking.as_mut().and_then(|a| a.left.pop());
        if let Some(model) = asked.filter(|_| options.is_array()) {
            self.options = options.clone();
            self.models[model].efforts = self.in_effect().efforts;
        }
        self.ask_next()
    }

    fn ask_next(&mut self) -> Heard {
        let Some(mut asking) = self.asking.take() else { return Heard::default() };
        let Some(next) = asking.left.last() else { return Event::Models(asking.on).into() };
        let send = self.pick(&Pick::Model(self.models[*next].id.clone()));
        asking.call = self.calls;
        self.asking = Some(asking);
        Heard { events: Vec::new(), send }
    }

    fn set_mode(&mut self, mode: &str) -> Value {
        let params = json!({"sessionId": self.session, "modeId": mode});
        self.call("session/set_mode", params)
    }

    fn say(&mut self, id: &str, text: &str) -> Value {
        let prompt = json!([{"type": "text", "text": text}]);
        let mut params = json!({"sessionId": self.session, "prompt": prompt});
        if self.how.queue.is_some() {
            params["_meta"] = json!({"promptId": id});
        }
        let request = self.call("session/prompt", params);
        self.prompts.push(Prompt { call: self.calls, id: id.into(), arrived: false });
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
        Some(Event::Models(self.in_effect()))
    }

    fn in_effect(&self) -> Models {
        let model = self.option("model");
        let effort = self.option("thought_level");
        Models {
            model: text(&model["currentValue"]),
            models: named(&model["options"], "value", "name"),
            effort: effort["currentValue"].as_str().map(str::to_string),
            efforts: named(&effort["options"], "value", "name"),
        }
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

    /// The harness names the prompts it holds by the ids they were sent with.
    fn arrived(&mut self, message: &Value) -> Heard {
        let Some(queue) = self.how.queue.as_ref().filter(|q| message["method"] == *q.method) else {
            return Heard::default();
        };
        let params = &message["params"];
        let waiting = list(&params[&queue.waiting]).iter().map(|e| &e["id"]);
        let held: Vec<&Value> = waiting.chain([&params[&queue.running]]).collect();
        let new =
            self.prompts.iter_mut().filter(|p| !p.arrived && held.iter().any(|h| **h == p.id));
        let events = new.map(|p| {
            p.arrived = true;
            Event::Arrived(p.id.clone())
        });
        Heard { events: events.collect(), send: Vec::new() }
    }

    /// A subagent began its work or ended it, as the harness says beside the
    /// protocol.
    fn subagent(&self, message: &Value) -> Option<Event> {
        let how = self.how.subagents.as_ref().filter(|s| message["method"] == *s.method)?;
        let update = &message["params"]["update"];
        let kind = update["sessionUpdate"].as_str()?;
        let id = text(&update[&how.id]);
        if kind == how.ended {
            return Some(Event::Over(id));
        }
        let name = how.name.as_ref().map(|at| text(&update[at])).unwrap_or_default();
        let since = now_millis();
        let agent = Running { id, kind: Kind::Agent, name, since, at: None };
        (kind == how.began).then_some(Event::Began(agent))
    }

    /// A command was left running or is done, as the harness says beside the
    /// protocol. One it takes up again, as it does when its session is loaded
    /// again, is told as done and as left once more.
    fn left(&self, message: &Value) -> Option<Event> {
        let how = self.how.left.as_ref()?;
        let method = message["method"].as_str()?;
        let said = |at: &str| message["params"].pointer(at).map(text).unwrap_or_default();
        if method == how.ended {
            return Some(Event::Over(said(&how.ended_id)));
        }
        let (kind, since) = (Kind::Command, now_millis());
        let command = Running { id: said(&how.id), kind, name: said(&how.name), since, at: None };
        (method == how.began).then_some(Event::Began(command))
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
        if self.how.replay.as_ref().is_some_and(|r| r.marks(message)) {
            let own = message["params"]["sessionId"].as_str() == self.session.as_deref();
            if let Some(past) = self.past.as_mut().filter(|_| own) {
                past.said.push(message.clone());
            }
            return Heard::default();
        }
        match (message["method"].as_str(), message.get("id")) {
            (Some(_), Some(_)) => self.asks(message),
            (Some("session/update"), None) => {
                let params = &message["params"];
                let child = self.child(params);
                if let Some(mode) =
                    params["update"]["currentModeId"].as_str().filter(|_| child.is_none())
                {
                    self.mode.is(mode, self.how.plan_mode.as_ref());
                }
                match params["update"]["sessionUpdate"].as_str() {
                    Some("config_option_update") if child.is_none() && !self.start.only_lists => {
                        self.can_set(&params["update"]["configOptions"]).into()
                    }
                    _ => update(&params["update"], child).into(),
                }
            }
            (Some(_), None) => {
                let mut heard = self.arrived(message);
                heard.events.extend(self.subagent(message));
                heard.events.extend(self.left(message));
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
        let mode = self.how.plan_mode.clone().filter(|_| !self.how.plan_typed);
        let Some((mode, text)) = mode.zip(to_plan(text)) else { return vec![self.say(id, text)] };
        let set = self.set_mode(&mode);
        self.mode.now = Some(mode);
        if text.is_empty() {
            self.command = Some((self.calls, id.into()));
            return vec![set];
        }
        vec![set, self.say(id, text)]
    }

    fn leave_plan(&mut self) -> Vec<Value> {
        let before = self.mode.leaves(self.how.plan_mode.as_ref());
        before.map(|mode| self.set_mode(&mode)).into_iter().collect()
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

    fn past(&mut self, to: Sender<Vec<Value>>) -> Vec<Value> {
        if self.how.replay.is_none() || self.session.is_none() {
            return Vec::new();
        }
        let at = json!({"sessionId": self.session, "cwd": self.start.folder, "mcpServers": []});
        let load = self.call("session/load", at);
        self.past = Some(Past { call: self.calls, said: Vec::new(), to });
        vec![load]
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
