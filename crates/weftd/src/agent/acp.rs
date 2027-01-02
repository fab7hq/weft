//! The Agent Client Protocol: JSON-RPC, where a turn is one long request and
//! its answer is the turn's end.

use std::sync::mpsc::Sender;

use serde_json::{Map, Value, json};

use jiff::tz::TimeZone;
use weft_core::headless::Headless;
use weft_core::models::Model;
use weft_core::signal::Sent;

use super::delegated::Delegated;
use super::wakes::Wakes;
use super::{
    Answer, Ask, Choice, Context, End, Event, Heard, How, Is, Kind, Listed, Mode, Models, Named,
    Pick, Picture, Print, Protocol, Question, Running, Start, What, client, command_done, list,
    named, not_shown, picked, questions, text, to_plan,
};
use crate::turns::now_millis;

pub(super) struct Acp {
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
    /// Its model takes pictures.
    sees: bool,
    /// The change of mode that a typed command asked for and is not answered
    /// yet, and Weft's id of the prompt.
    command: Option<(u64, String)>,
    mode: Mode,
    /// The past it is asked for, as far as it has said it.
    past: Option<Past>,
    /// The models still to be asked for their efforts, and what the session
    /// began on.
    asking: Option<Asking>,
    /// Its entries of the models, for what each can hold.
    entries: Value,
    delegated: Delegated,
    wakes: Wakes,
    /// The commands left running, and what each printed.
    commands: Vec<(String, String)>,
    /// The commands whose calls are not done, where it says nothing else of
    /// one left running, and whether a turn ended with it.
    open: Vec<(Running, bool)>,
    /// Those of them that the person stopped: it says only that they failed.
    stopped: Vec<String>,
    /// A turn that it began itself runs.
    own: bool,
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
    text: String,
    arrived: bool,
}

const INITIALIZE: u64 = 1;
const SESSION: u64 = 2;

impl Acp {
    pub(super) fn new(how: Headless, start: Start, own_model: Option<String>) -> Self {
        Acp {
            delegated: Delegated::new(how.delegates.clone()),
            wakes: Wakes::new(how.wakes.clone()),
            how,
            start,
            own_model,
            session: None,
            options: Value::Null,
            models: Vec::new(),
            calls: 0,
            prompts: Vec::new(),
            sees: false,
            command: None,
            mode: Mode::default(),
            past: None,
            asking: None,
            entries: Value::Null,
            commands: Vec::new(),
            open: Vec::new(),
            stopped: Vec::new(),
            own: false,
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
            // One added to a turn and refused: the turn goes on without it.
            if let Some(error) = message.get("error").filter(|_| at > 0 && !prompt.arrived) {
                events.extend(command_done(prompt.id, Some(refusal(error)), false));
                return Heard { events, send: Vec::new() };
            }
            // Its answer says that it was taken, where nothing said so before.
            if message.get("result").is_some() && !prompt.arrived {
                events.push(Event::Arrived(prompt.id));
            }
            events.extend(self.filled(&message["result"]));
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
            let begins = matches!(call, INITIALIZE | SESSION) && self.session.is_none();
            // Without a session it never works: it says why, and is over.
            events.push(match begins && events.is_empty() {
                true => Event::Gone(refusal(error)),
                false => Event::Refused(refusal(error)),
            });
            return Heard { events, send: Vec::new() };
        }
        let result = &message["result"];
        match call {
            INITIALIZE => {
                let signed_in = self.how.signed_in.as_ref();
                if self.start.only_lists && signed_in.is_some_and(|at| nobody(result, at)) {
                    return Event::SignedOut.into();
                }
                let can = &result["agentCapabilities"];
                self.sees = can["promptCapabilities"]["image"] == true;
                let send = vec![self.begin(can)];
                Heard { events: Vec::new(), send }
            }
            SESSION => {
                let id = self.start.resume.clone().unwrap_or_else(|| text(&result["sessionId"]));
                self.session = Some(id.clone());
                self.entries = result["models"]["availableModels"].clone();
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
            // A change answers with all that can be set, as it is now.
            _ => self.can_set(&result["configOptions"]).into(),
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

    fn say(&mut self, id: &str, text: &str, pictures: &[Picture]) -> Value {
        let shown =
            pictures.iter().map(|p| json!({"type": "image", "mimeType": p.mime, "data": p.data}));
        let words = json!({"type": "text", "text": text});
        let prompt: Vec<_> = std::iter::once(words).chain(shown).collect();
        let mut params = json!({"sessionId": self.session, "prompt": prompt});
        if self.how.queue.is_some() {
            params["_meta"] = json!({"promptId": id});
        }
        let request = self.call("session/prompt", params);
        self.prompts.push(Prompt {
            call: self.calls,
            id: id.into(),
            text: text.into(),
            arrived: false,
        });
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
    fn ended(&mut self, end: End) -> Vec<Event> {
        if !self.prompts.is_empty() && !matches!(end, End::Failed(_)) {
            return Vec::new();
        }
        let mut over = self.delegated.turn_over();
        over.extend(self.wakes.turn_over());
        self.own = false;
        for (command, left) in self.open.iter_mut().filter(|(_, left)| !left) {
            *left = true;
            over.push(Event::Began(command.clone()));
        }
        over.push(Event::Ended(end));
        over
    }

    /// A call that runs a command begins or is done. One that is not done as
    /// its turn ends goes on by itself.
    fn command(&mut self, update: &Value) -> Option<Event> {
        let id = text(&update["toolCallId"]);
        if update["sessionUpdate"] == "tool_call" {
            let request = self.how.request.command(&update["rawInput"]);
            if let Some(command) = request.filter(|_| self.how.left.is_none()) {
                let command = Running::new(id, Kind::Command, command.into(), now_millis());
                self.open.push((Running { stops: true, ..command }, false));
            }
            return None;
        }
        let how = match update["status"].as_str()? {
            "completed" if update["rawOutput"]["exit_code"].as_i64().is_none_or(|c| c == 0) => {
                How::Finished
            }
            "completed" => How::Failed,
            "failed" => How::Failed,
            _ => return None,
        };
        let at = self.open.iter().position(|(c, _)| c.id == id)?;
        let (_, left) = self.open.remove(at);
        let stopped = self.stopped.iter().position(|s| *s == id).map(|at| self.stopped.remove(at));
        let how = stopped.map_or(how, |_| How::Stopped);
        left.then_some(Event::Over(id, Some(how)))
    }

    /// How full the conversation is, by a prompt's answer and the entry of the
    /// model that gave it.
    fn filled(&self, result: &Value) -> Option<Event> {
        let how = self.how.context.as_ref()?;
        let model = result.pointer(&how.model)?;
        let entry = list(&self.entries).iter().find(|m| m["modelId"] == *model)?;
        let (used, size) = (result.pointer(&how.used)?.as_u64()?, entry.pointer(&how.size)?);
        let size = size.as_u64().filter(|size| *size > 0)?;
        Some(Event::Context(Some(Context { used, size })))
    }

    /// The harness took the first prompt these words are of, and not one that
    /// is the same as another it is on.
    fn took(&mut self, sent: &Sent) -> Option<Event> {
        let at = self.prompts.iter().position(|p| !p.arrived && sent.holds(&p.text))?;
        let (before, from) = self.prompts.split_at_mut(at);
        if before.iter().any(|p| p.arrived && p.text == from[0].text) {
            return None;
        }
        from[0].arrived = true;
        Some(Event::Arrived(from[0].id.clone()))
    }

    /// What a command left running printed so far.
    fn prints(&mut self, update: &Value) {
        let Some(at) = self.how.left.as_ref().and_then(|l| l.printed.as_ref()) else { return };
        let of = self.commands.iter_mut().find(|(id, _)| update["toolCallId"] == **id);
        if let Some(((_, printed), said)) = of.zip(update.pointer(at).and_then(Value::as_str)) {
            *printed = said.into();
        }
    }

    /// A call that starts a subagent, or sets when the agent wakes.
    fn calls_of_its_own(&mut self, update: &Value) -> Vec<Event> {
        let now = now_millis();
        match (update["sessionUpdate"].as_str(), update["status"].as_str()) {
            (Some("tool_call"), _) => {
                let tool = self.tool(update);
                let mut events = self.delegated.called(&tool, update, now);
                events.extend(self.wakes.called(&tool, update, now, &TimeZone::system()));
                events
            }
            (Some("tool_call_update"), Some("completed" | "failed")) => {
                self.wakes.done(&text(&update["toolCallId"]), now)
            }
            _ => Vec::new(),
        }
    }

    /// Its own list, by the protocol's message or by the tool it keeps it with.
    fn listed(&self, update: &Value) -> Option<Event> {
        let (steps, words) = match (update["sessionUpdate"].as_str()?, &self.how.list) {
            ("plan", _) => (&update["entries"], "content"),
            ("tool_call", Some(how)) if self.tool(update) == how.tool => {
                (&update["rawInput"][&how.steps], how.text.as_str())
            }
            _ => return None,
        };
        let step =
            |s: &Value| Some(Listed { text: text(&s[words]), is: Is::of(s["status"].as_str()?)? });
        let steps: Option<Vec<_>> = steps.as_array()?.iter().map(step).collect();
        steps.map(Event::Listed)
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
            let how = how.how.as_ref().and_then(|at| update[at].as_str());
            let how = match how {
                Some("completed") => Some(How::Finished),
                Some("failed") => Some(How::Failed),
                Some("cancelled") => Some(How::Stopped),
                _ => None,
            };
            return Some(Event::Over(id, how));
        }
        let name = how.name.as_ref().map(|at| text(&update[at])).unwrap_or_default();
        let since = now_millis();
        let agent = Running::new(id, Kind::Agent, name, since);
        let agent = Running { stops: how.stop.is_some(), ..agent };
        (kind == how.began).then_some(Event::Began(agent))
    }

    /// A command was left running or is done, as the harness says beside the
    /// protocol. One it takes up again, as it does when its session is loaded
    /// again, is told as done and as left once more.
    fn left(&mut self, message: &Value) -> Option<Event> {
        let how = self.how.left.as_ref()?;
        let method = message["method"].as_str()?;
        let said = |at: &str| message["params"].pointer(at).map(text).unwrap_or_default();
        if method == how.ended {
            let id = said(&how.ended_id);
            self.commands.retain(|(of, _)| *of != id);
            let at = |at: &Option<String>| message["params"].pointer(at.as_deref()?);
            let stopped = at(&how.stopped).is_some_and(|s| *s == true);
            let how = match at(&how.exit).and_then(Value::as_i64) {
                _ if stopped => Some(How::Stopped),
                Some(0) => Some(How::Finished),
                code => code.map(|_| How::Failed),
            };
            return Some(Event::Over(id, how));
        }
        let (kind, since) = (Kind::Command, now_millis());
        let (id, name) = (said(&how.id), said(&how.name));
        let command = Running { stops: how.stop.is_some(), ..Running::new(id, kind, name, since) };
        if method != how.began {
            return None;
        }
        self.commands.push((command.id.clone(), String::new()));
        Some(Event::Began(command))
    }

    /// What a call's tool is called: where the harness says it beside the
    /// protocol, whose title may be any words.
    fn tool(&self, update: &Value) -> String {
        let own = self.how.tool.as_ref().and_then(|at| update.pointer(at));
        text(own.or(update.get("name")).unwrap_or(&update["title"]))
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

fn update(update: &Value, tool: String, child: Option<String>) -> Option<Event> {
    let id = || text(&update["toolCallId"]);
    match update["sessionUpdate"].as_str()? {
        "agent_message_chunk" => {
            Some(Event::Words { text: text(&update["content"]["text"]), child })
        }
        "agent_thought_chunk" => {
            Some(Event::Thinking { text: text(&update["content"]["text"]), child })
        }
        // What its lead asked of it; the person's own come back only as a
        // session is loaded.
        "user_message_chunk" if update["_meta"]["hideFromScrollback"] != true => {
            child.map(|c| Event::task(&c, text(&update["content"]["text"])))
        }
        "tool_call" => Some(Event::Tool {
            id: id(),
            name: tool,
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
pub(super) fn asks_account() -> Vec<Value> {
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
            (Some(_), Some(_)) => {
                let mut heard = self.asks(message);
                for event in &mut heard.events {
                    if let Event::Asks(Ask { child: Some(child), .. }) = event {
                        *child = self.delegated.known(std::mem::take(child));
                    }
                }
                heard
            }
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
                    Some("usage_update") if child.is_none() => {
                        let of = |key: &str| params["update"][key].as_u64();
                        let filled = of("used").zip(of("size").filter(|size| *size > 0));
                        filled
                            .map(|(used, size)| Event::Context(Some(Context { used, size })))
                            .into()
                    }
                    _ => {
                        self.prints(&params["update"]);
                        let tool = self.tool(&params["update"]);
                        let own = child.is_none();
                        let child = child.map(|c| self.delegated.known(c));
                        let mut events: Vec<_> =
                            update(&params["update"], tool, child).into_iter().collect();
                        if own {
                            let works = |e: &Event| {
                                matches!(
                                    e,
                                    Event::Words { .. }
                                        | Event::Thinking { .. }
                                        | Event::Tool { .. }
                                )
                            };
                            self.own |= self.prompts.is_empty() && events.iter().any(works);
                            events.extend(self.command(&params["update"]));
                            events.extend(self.listed(&params["update"]));
                            events.extend(self.calls_of_its_own(&params["update"]));
                        }
                        Heard { events, send: Vec::new() }
                    }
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

    fn takes_pictures(&self, _text: &str) -> bool {
        self.sees
    }

    fn prompt(&mut self, id: &str, text: &str, pictures: &[Picture]) -> Vec<Value> {
        let mode = self.how.plan_mode.clone().filter(|_| !self.how.plan_typed);
        let Some((mode, text)) = mode.zip(to_plan(text)) else {
            return vec![self.say(id, text, pictures)];
        };
        let set = self.set_mode(&mode);
        self.mode.now = Some(mode);
        if text.is_empty() && pictures.is_empty() {
            self.command = Some((self.calls, id.into()));
            return vec![set];
        }
        vec![set, self.say(id, text, pictures)]
    }

    fn leave_plan(&mut self) -> Vec<Value> {
        let before = self.mode.leaves(self.how.plan_mode.as_ref());
        before.map(|mode| self.set_mode(&mode)).into_iter().collect()
    }

    fn cancel(&mut self) -> Vec<Value> {
        // It ends the commands left running too.
        self.stopped = self.open.iter().map(|(c, _)| c.id.clone()).collect();
        let params = json!({"sessionId": self.session});
        vec![json!({"jsonrpc": "2.0", "method": "session/cancel", "params": params})]
    }

    fn stop(&mut self, id: &str) -> Vec<Value> {
        self.stopped.extend(self.open.iter().find(|(c, _)| c.id == id).map(|(c, _)| c.id.clone()));
        let left = self.commands.iter().any(|(of, _)| of == id);
        let how = match left {
            true => self.how.left.as_ref().and_then(|l| l.stop.clone()),
            false => self.how.subagents.as_ref().and_then(|s| s.stop.clone()),
        };
        let Some(how) = how else { return Vec::new() };
        vec![self.call(&how.method, json!({"sessionId": self.session, how.id.as_str(): id}))]
    }

    fn runs(&self) -> Vec<(String, String)> {
        self.open.iter().map(|(c, _)| (c.id.clone(), c.name.clone())).collect()
    }

    fn rests(&mut self) -> Vec<Event> {
        let over = self.own && self.prompts.is_empty() && self.how.own_turn.is_none();
        if over { self.ended(End::Done) } else { Vec::new() }
    }

    fn hooked(&mut self, sent: &Sent) -> Vec<Event> {
        if sent.child.is_some() {
            return self.delegated.hooked(sent).into_iter().collect();
        }
        // Another session of the same app, begun inside this one, is not it.
        if self.session.as_ref() != Some(&sent.session) {
            return Vec::new();
        }
        match sent.state.as_deref() {
            Some("turn_ended") => {
                self.wakes.rest(self.open.is_empty() && !self.delegated.any());
                Vec::new()
            }
            Some("working") => {
                let prompt = self.prompts.iter().any(|p| !p.arrived);
                let took = self.took(sent);
                let mut events = self.wakes.works(prompt, now_millis(), &TimeZone::system());
                events.extend(took);
                events
            }
            _ => Vec::new(),
        }
    }

    fn printed(&self) -> Vec<(String, Print)> {
        let said = |(id, printed): &(String, String)| (id.clone(), Print::Said(printed.clone()));
        self.commands.iter().map(said).collect()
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
