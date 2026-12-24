//! A team's rows as every screen draws them: the lead, then one row per
//! step in the order `team.md` lists them, each with its own agent app and
//! how it stands now, then the coach. Each step has a lane, and
//! the lines between rows are given, so a screen only draws a dot at
//! `(lane, row)` and a line for each edge; none of them lays anything out.

use serde_json::{Value, json};

/// The rows of a weave, from its view as clients are shown it:
/// `{"rows": [...], "edges": [{"from", "to", "back"}], "lanes": n,
/// "panes": [...]}`.
///
/// A row is `{"kind", "agent", "app", "mark", "pane", "lane", "for_each",
/// "back", "after", "changed", "missing"}`: `kind` is `lead`, `step` or
/// `coach` (last, joined to none); `mark` one of `working`, `reported`,
/// `not_asked`, `idle`, `needs_you` or null; `pane` its live pane.
/// Every open run counts, not only the newest: `at_work` is how many of the
/// row's steps are at work now, `items` the open runs it is on (the lead's,
/// those it decides: nothing at work, queued or set for a time), oldest
/// first, and `queued` each step of its that waits, with why and the steps it
/// waits `after`. An edge joins two rows by their index: a step to one that
/// waits for it; `back` is a step's findings going back to an earlier one.
///
/// `panes` are the lead's agents at work, one per pane that runs: `{"agent",
/// "pane", "item", "mark"}`, `item` the work of the newest step typed into
/// it and `mark` where that pane stands (the daemon's word). They come in
/// their agents' rows' order, each agent's oldest first.
pub fn of(view: &Value) -> Value {
    let agents: Vec<&Value> = list(&view["agents"]).collect();
    let team = &view["team"];
    let now = Now::of(view);
    let lead = agents.iter().find(|a| a["role"] == "lead");
    let change = view["making"]["kind"] == "change";
    let runs = Runs::of(view);
    let row = |kind: &str, name: &str, step: Option<&Value>| {
        let a = agents.iter().find(|a| a["name"] == name);
        let file = format!("agents/{name}.md");
        let (at_work, items) = match kind {
            "lead" => (0, runs.decided()),
            _ => runs.on(name),
        };
        json!({
            "at_work": at_work, "items": items, "queued": runs.queued(name),
            "kind": kind, "agent": name,
            "app": a.map_or(Value::Null, |a| a["execution"]["title"].clone()),
            "mark": a.map_or(Value::Null, |a| now.mark(a)),
            "pane": a.and_then(|a| list(&a["panes"]).last().cloned()),
            "lane": Value::Null,
            "for_each": step.map_or(Value::Null, |s| s["for_each"].clone()),
            "back": step.map_or(Value::Null, |s| s["back"].clone()),
            "after": step.map_or(json!([]), |s| s["after"].clone()),
            "changed": change && !view["making"]["files"][file].is_null(),
            "missing": a.is_none(),
        })
    };

    let mut rows: Vec<Value> = lead
        .and_then(|l| l["name"].as_str())
        .map(|name| row("lead", name, None))
        .into_iter()
        .collect();
    let lead_name = lead.and_then(|l| l["name"].as_str());
    let coach = agents.iter().find(|a| a["role"] == "coach").and_then(|a| a["name"].as_str());
    let declared: Vec<&Value> = list(&team["steps"]).collect();
    let first = rows.len();
    for step in &declared {
        let name = step["agent"].as_str().unwrap_or_default();
        rows.push(row("step", name, Some(step)));
    }
    // Agents the steps leave out (or every agent, with no steps): the lead
    // picks them, so they have no lines.
    let named = |n: &str| declared.iter().any(|s| s["agent"] == n);
    for a in &agents {
        let name = a["name"].as_str().unwrap_or_default();
        if Some(name) != lead_name && Some(name) != coach && !named(name) {
            rows.push(row("step", name, None));
        }
    }

    // Lanes: a step's depth is one more than the deepest step it waits for;
    // steps of one depth sit side by side, in the order listed.
    let mut depth: Vec<usize> = Vec::new();
    let mut lanes = 1;
    for (i, step) in declared.iter().enumerate() {
        let d = list(&step["after"])
            .filter_map(Value::as_str)
            .filter_map(|a| declared.iter().position(|s| s["agent"] == a))
            .filter(|&j| j < i)
            .map(|j| depth[j] + 1)
            .max()
            .unwrap_or(0);
        let lane = depth.iter().filter(|&&e| e == d).count();
        depth.push(d);
        lanes = lanes.max(lane + 1);
        rows[first + i]["lane"] = lane.into();
    }
    for r in rows.iter_mut().filter(|r| r["kind"] == "step" && r["lane"].is_null()) {
        r["lane"] = 0.into();
    }

    let index = |name: &str| rows.iter().position(|r| r["kind"] == "step" && r["agent"] == name);
    let mut edges: Vec<Value> = Vec::new();
    let edge = |from: usize, to: usize, back: bool| json!({"from": from, "to": to, "back": back});
    for (i, step) in declared.iter().enumerate() {
        for a in list(&step["after"]).filter_map(Value::as_str) {
            if let Some(from) = index(a) {
                edges.push(edge(from, first + i, false));
            }
        }
        if let Some(to) = step["back"].as_str().and_then(index) {
            edges.push(edge(first + i, to, true));
        }
    }
    // The coach takes no steps: it changes the team.
    if let Some(name) = coach {
        rows.push(row("coach", name, None));
    }
    let panes = panes(view, &rows);
    json!({"rows": rows, "edges": edges, "lanes": lanes, "panes": panes})
}

/// Each running pane of a step, by the newest step typed into it.
fn panes(view: &Value, rows: &[Value]) -> Vec<Value> {
    let mut panes: Vec<(u64, Value)> = Vec::new();
    for (item, i) in view["items"].as_object().into_iter().flatten() {
        for s in list(&i["steps"]).filter(|s| !s["mark"].is_null()) {
            let Some(pane) = s["pane"].as_u64() else { continue };
            let p = json!({"agent": s["agent"], "pane": pane, "item": item, "mark": s["mark"]});
            match panes.iter_mut().find(|(at, _)| *at == pane) {
                Some(found) => found.1 = p,
                None => panes.push((pane, p)),
            }
        }
    }
    let rank = |p: &Value| rows.iter().position(|r| r["agent"] == p["agent"]);
    panes.sort_by_key(|(_, p)| rank(p).unwrap_or(usize::MAX));
    panes.into_iter().map(|(_, p)| p).collect()
}

/// What a round says of each agent now.
struct Now<'a> {
    /// The team runs, or a test round does.
    on: bool,
    /// The steps of every open run (a test round's, of every run), while
    /// there is one.
    round: Option<Vec<&'a Value>>,
    /// The agents a card is about: a step that may not have reached them,
    /// or one that failed.
    unproven: Vec<String>,
}

impl<'a> Now<'a> {
    fn of(view: &'a Value) -> Self {
        let trial = view["trial"] == true;
        let running = view["running"] == true;
        let items: Vec<(&String, &Value)> =
            view["items"].as_object().map(|m| m.iter().collect()).unwrap_or_default();
        let counted = |i: &Value| if trial { i["state"] != "sealed" } else { open(i) };
        let counting: Vec<&Value> = items.iter().map(|(_, i)| *i).filter(|i| counted(i)).collect();
        let in_round = trial || (running && !counting.is_empty());
        let round = in_round.then(|| counting.iter().flat_map(|i| list(&i["steps"])).collect());
        let steps: Vec<&Value> = items.iter().flat_map(|(_, i)| list(&i["steps"])).collect();
        let unproven = list(&view["cards"])
            .filter(|c| ["unproven", "not_the_ask", "failed"].iter().any(|k| c["kind"] == *k))
            .filter_map(|c| {
                let of = |s: &&&Value| {
                    (!c["step"].is_null() && s["id"] == c["step"])
                        || (!c["pane"].is_null() && s["pane"] == c["pane"])
                };
                steps.iter().rev().find(of).and_then(|s| s["agent"].as_str()).map(str::to_string)
            })
            .collect();
        Now { on: trial || running, round, unproven }
    }

    /// One state for the whole step, every copy of a `for_each` step
    /// counted: at work while any is, reported once the last one did.
    fn mark(&self, a: &Value) -> Value {
        if !self.on {
            return Value::Null;
        }
        let name = a["name"].as_str().unwrap_or_default();
        if self.unproven.iter().any(|u| u == name) {
            return "needs_you".into();
        }
        match a["state"].as_str().unwrap_or_default() {
            "working" => return "working".into(),
            "waits_for_you" | "stopped_twice" | "silent" | "stopped" => return "needs_you".into(),
            _ => {}
        }
        if a["role"] == "lead" {
            return Value::Null;
        }
        let Some(round) = self.round.as_ref() else { return "idle".into() };
        let mine: Vec<&&Value> = round.iter().filter(|s| s["agent"] == name).collect();
        match mine.last() {
            None => "not_asked".into(),
            Some(_) if mine.iter().all(|s| s["state"] == "reported") => "reported".into(),
            Some(_) => Value::Null,
        }
    }
}

/// A run still going: not ended, one way or another.
fn open(item: &Value) -> bool {
    !["ready", "done", "not_done", "stopped", "sealed"].iter().any(|s| item["state"] == *s)
}

/// A step its agent is at work on.
fn at_work(step: &Value) -> bool {
    ["sending", "delivered", "unproven", "unconfirmed"].iter().any(|s| step["state"] == *s)
}

/// The team's runs, oldest first, as the rows count them.
struct Runs<'a> {
    view: &'a Value,
    items: Vec<(&'a str, &'a Value)>,
}

impl<'a> Runs<'a> {
    fn of(view: &'a Value) -> Self {
        let mut items: Vec<(&str, &Value)> = view["items"]
            .as_object()
            .into_iter()
            .flatten()
            .map(|(id, i)| (id.as_str(), i))
            .collect();
        items.sort_by_key(|(id, i)| (i["at"].as_i64().unwrap_or(0), *id));
        Runs { view, items }
    }

    fn open(&self) -> impl Iterator<Item = &(&'a str, &'a Value)> {
        self.items.iter().filter(|(_, i)| open(i))
    }

    /// How many of `agent`'s steps are at work, and the open runs they are on.
    fn on(&self, agent: &str) -> (usize, Vec<&'a str>) {
        let mut n = 0;
        let mut on = Vec::new();
        for (id, i) in self.open() {
            let mine = list(&i["steps"]).filter(|s| s["agent"] == agent && at_work(s)).count();
            if mine > 0 {
                n += mine;
                on.push(*id);
            }
        }
        (n, on)
    }

    /// The open runs the lead decides: none of their steps at work, queued
    /// or set for a time.
    fn decided(&self) -> Vec<&'a str> {
        let waits = |id: &str| {
            list(&self.view["queued"]).chain(list(&self.view["wakes"])).any(|q| q["item"] == id)
        };
        self.open()
            .filter(|(id, i)| !list(&i["steps"]).any(at_work) && !waits(id))
            .map(|(id, _)| *id)
            .collect()
    }

    /// Each step of `agent`'s that waits: its run, why, and the steps
    /// `team.md` puts before it that have not all reported on that run.
    fn queued(&self, agent: &str) -> Vec<Value> {
        list(&self.view["queued"])
            .filter(|q| q["agent"] == agent)
            // What waits on stopped work waits for the person alone.
            .filter(|q| !stopped(&self.view["items"][q["item"].as_str().unwrap_or_default()]))
            .map(|q| json!({"item": q["item"], "why": q["why"], "after": self.after(agent, &q["item"])}))
            .collect()
    }

    /// The steps `agent` comes after in `team.md` that have not all reported
    /// on `item`.
    fn after(&self, agent: &str, item: &Value) -> Vec<Value> {
        let steps = item.as_str().map(|id| &self.view["items"][id]["steps"]);
        let reported = |a: &Value| {
            let mine: Vec<&Value> =
                steps.into_iter().flat_map(list).filter(|s| s["agent"] == *a).collect();
            !mine.is_empty() && mine.iter().all(|s| s["state"] == "reported")
        };
        let step = list(&self.view["team"]["steps"]).find(|s| s["agent"] == agent);
        step.map(|s| list(&s["after"]).filter(|a| !reported(a)).cloned().collect())
            .unwrap_or_default()
    }
}

/// The team's runs, newest first, each as its work row says it: `{"item",
/// "state", "over", "at_work", "needs", "stage", "next", "wake", "last",
/// "assigned"}`.
///
/// `state` is one of `trial` (a test round that ended), `testing`, `done`,
/// `not_done`, `stopped`, `held`, `needs_you`, `pending` (set for a time,
/// `wake`) or `working`; `over` says
/// nothing more is asked on it; `last` is, on one not done, the last agent
/// that reported and what it said, `{"agent", "said"}`, its step left out of
/// the stage; `needs` counts what is unread on it. `stage` is its steps in
/// the order sent, a list of groups one after the other, each group the steps
/// sent while one of them was still at work, an agent's copies one entry
/// `{"agent", "mark", "copies", "try"}`, `mark` one of `working`, `failed`,
/// `stopped` or `done`. `next` is what comes next on an open run that waits for no time,
/// `{"agent", "after", "why"}`: its queued step, else the first step
/// `team.md` lists that it has not asked. `assigned` is who it was given to:
/// see [`assigned`].
pub fn work(view: &Value) -> Vec<Value> {
    let runs = Runs::of(view);
    let held = view["held"] == true;
    let mut out: Vec<Value> = Vec::new();
    for (id, i) in runs.items.iter().rev() {
        let needs = needs_on(view, id);
        let wake = list(&view["wakes"])
            .filter(|w| w["item"] == *id)
            .filter_map(|w| w["at"].as_i64())
            .min();
        let state = match i["state"].as_str().unwrap_or_default() {
            "ready" | "done" | "not_done" if i["trial"] == true => "trial",
            // From before, one read and one decided were ends of their own.
            "ready" | "done" | "sealed" => "done",
            "not_done" => "not_done",
            "stopped" => "stopped",
            _ if held => "held",
            _ if needs > 0 => "needs_you",
            _ if i["trial"] == true => "testing",
            _ if wake.is_some() => "pending",
            _ => "working",
        };
        let next = (open(i) && wake.is_none()).then(|| next_of(&runs, id, i)).flatten();
        let last = (state == "not_done").then(|| last_said(i)).flatten();
        let mut stage = stage(i);
        if let Some(last) = &last {
            end_with(&mut stage, last);
        }
        out.push(json!({
            "item": id, "state": state, "over": !open(i),
            "at_work": list(&i["steps"]).filter(|s| at_work(s)).count(),
            "needs": needs, "stage": stage, "next": next, "wake": wake, "last": last,
            "assigned": assigned(&runs, id, i),
        }));
    }
    out
}

/// The person stopped it, and may resume it.
fn stopped(item: &Value) -> bool {
    item["state"] == "stopped"
}

/// The last agent to report on a run, and what it said.
fn last_said(item: &Value) -> Option<Value> {
    let said = list(&item["steps"]).filter(|s| s["reply"].is_string());
    let last = said.max_by_key(|s| s["reported_at"].as_i64().unwrap_or(0))?;
    Some(json!({"agent": last["agent"], "said": last["reply"]}))
}

/// `stage` without the step of the agent that spoke `last`: its words stand
/// in its place.
fn end_with(stage: &mut Vec<Value>, last: &Value) {
    if let Some(Value::Array(group)) = stage.last_mut() {
        group.retain(|e| e["agent"] != last["agent"]);
    }
    if stage.last().is_some_and(|g| list(g).next().is_none()) {
        stage.pop();
    }
}

/// What is unread on run `id`: its staged steps and its cards, but a
/// proposal and its ready card, which its row itself is.
fn needs_on(view: &Value, id: &str) -> usize {
    let unread = |v: &&Value| v["read"] != true;
    let staged = list(&view["staged"]).filter(unread).filter(|s| s["item"] == id).count();
    let steps = &view["items"][id]["steps"];
    let on = |c: &&Value| {
        c["item"] == id
            || (c["item"].is_null()
                && !c["step"].is_null()
                && list(steps).any(|s| s["id"] == c["step"]))
    };
    let cards = list(&view["cards"])
        .filter(unread)
        .filter(|c| c["kind"] != "proposal" && c["kind"] != "ready")
        .filter(on)
        .count();
    staged + cards
}

/// A run's steps in the order sent, grouped: see [`work`].
fn stage(item: &Value) -> Vec<Value> {
    let mut groups: Vec<(i64, Vec<Value>)> = Vec::new();
    for s in list(&item["steps"]).filter(|s| s["state"] != "superseded") {
        let sent = s["sent_at"].as_i64().unwrap_or(0);
        // When it stopped being at work: never yet, when it reported, or
        // when it was sent, for a step that ended without a report.
        let end = match at_work(s) {
            true => i64::MAX,
            false => s["reported_at"].as_i64().unwrap_or(sent),
        };
        let mark = match s["state"].as_str() {
            _ if at_work(s) => "working",
            Some("failed") => "failed",
            Some("stopped") => "stopped",
            _ => "done",
        };
        // Which send of it this is, while it is at work.
        let tried = if at_work(s) { list(&s["tried"]).count() + 1 } else { 1 };
        let entry = || json!({"agent": s["agent"], "mark": mark, "copies": 1, "try": tried});
        match groups.last_mut() {
            Some((until, group)) if *until > sent => {
                *until = (*until).max(end);
                match group.iter_mut().find(|e| e["agent"] == s["agent"]) {
                    Some(e) => {
                        e["try"] = e["try"].as_u64().unwrap_or(1).max(tried as u64).into();
                        e["copies"] = (e["copies"].as_u64().unwrap_or(1) + 1).into();
                        let rank = |m: &Value| {
                            ["done", "stopped", "failed", "working"].iter().position(|k| m == *k)
                        };
                        if rank(&mark.into()) > rank(&e["mark"]) {
                            e["mark"] = mark.into();
                        }
                    }
                    None => group.push(entry()),
                }
            }
            _ => groups.push((end, vec![entry()])),
        }
    }
    groups.into_iter().map(|(_, g)| Value::Array(g)).collect()
}

/// Who a run was given to, each agent once, in the order first asked, then
/// those `team.md` lists that it has yet to ask: `{"agent", "app", "state",
/// "title", "said", "of", "times", "done", "failed", "try", "failed_at", "sent_at",
/// "reported_at", "cause", "after", "pane", "session"}`.
///
/// `state` is `working`, `failed`, `stopped`, `done`, `queued` or `waits`
/// (not asked yet). Its words are its newest step's: `title` what it was
/// asked, `said` what it reported; `try` counts that step's sends, and
/// `failed_at` holds when each that failed did. `of` counts its steps here,
/// `done` and `failed` how they went; `times` how often it was asked, 1 for
/// an agent that takes a step for each thing. `after` are the agents it waits for.
fn assigned(runs: &Runs, id: &str, item: &Value) -> Vec<Value> {
    let steps = || list(&item["steps"]).filter(|s| s["state"] != "superseded");
    let mut asked: Vec<&str> = Vec::new();
    for agent in steps().filter_map(|s| s["agent"].as_str()) {
        if !asked.contains(&agent) {
            asked.push(agent);
        }
    }
    let app = |agent: &str| {
        let of = list(&runs.view["agents"]).find(|a| a["name"] == agent);
        of.map_or(Value::Null, |a| a["execution"]["title"].clone())
    };
    let steps_of = || list(&runs.view["team"]["steps"]);
    let for_each =
        |agent: &str| steps_of().any(|s| s["agent"] == agent && !s["for_each"].is_null());
    let queued = runs.view["queued"].as_array();
    let queue =
        |agent: &str| queued.into_iter().flatten().find(|q| q["item"] == id && q["agent"] == agent);
    let queued = |agent: &str| queue(agent).is_some();
    let mut out: Vec<Value> = Vec::new();
    for agent in &asked {
        let mine: Vec<&Value> = steps().filter(|s| s["agent"] == *agent).collect();
        let failed = |s: &Value| matches!(s["state"].as_str(), Some("failed" | "not_the_ask"));
        let is = |of: &dyn Fn(&Value) -> bool| mine.iter().rev().find(|s| of(s)).copied();
        let (state, step) = None
            .or_else(|| is(&at_work).map(|s| ("working", s)))
            .or_else(|| is(&failed).map(|s| ("failed", s)))
            .or_else(|| is(&|s| s["state"] == "stopped").map(|s| ("stopped", s)))
            .or_else(|| is(&|s| s["state"] == "not_sent").map(|s| ("queued", s)))
            .unwrap_or_else(|| ("done", mine[mine.len() - 1]));
        let state = if state == "done" && queued(agent) { "queued" } else { state };
        out.push(json!({
            "agent": agent, "app": app(agent), "state": state, "title": step["title"],
            "said": mine.iter().rev().find_map(|s| s["reply"].as_str()),
            "of": mine.len(),
            "times": if for_each(agent) { 1 } else { mine.len() },
            "done": mine.iter().filter(|s| s["state"] == "reported").count(),
            "failed": mine.iter().filter(|s| failed(s)).count(),
            "try": list(&step["tried"]).count() + 1, "failed_at": step["failed_at"],
            "sent_at": step["sent_at"], "reported_at": step["reported_at"],
            "cause": step["cause"], "after": [],
            "pane": step["pane"], "session": step["session"],
        }));
    }
    let declared = steps_of().filter_map(|s| s["agent"].as_str());
    // On stopped work, only what was to go once it could.
    let on = |a: &str| open(item) || (stopped(item) && queued(a));
    let waiting = declared.filter(|a| on(a) && !asked.contains(a));
    out.extend(waiting.map(|agent| {
        let state = if queued(agent) { "queued" } else { "waits" };
        let words = queue(agent).and_then(|q| q["text"].as_str());
        let title = words.and_then(|t| t.lines().map(str::trim).find(|l| !l.is_empty()));
        json!({"agent": agent, "app": app(agent), "state": state, "title": title,
               "after": runs.after(agent, &id.into())})
    }));
    out
}

/// What comes next on an open run: see [`work`].
fn next_of(runs: &Runs, id: &str, item: &Value) -> Option<Value> {
    if let Some(q) = list(&runs.view["queued"]).find(|q| q["item"] == id) {
        let agent = q["agent"].as_str().unwrap_or_default();
        return Some(
            json!({"agent": agent, "after": runs.after(agent, &id.into()), "why": q["why"]}),
        );
    }
    // Its earlier steps are asked: `after` names only steps listed before.
    let asked = |a: &Value| list(&item["steps"]).any(|s| s["agent"] == *a);
    let step = list(&runs.view["team"]["steps"]).find(|s| !asked(&s["agent"]))?;
    let agent = step["agent"].as_str().unwrap_or_default();
    Some(json!({"agent": agent, "after": runs.after(agent, &id.into()), "why": null}))
}

/// The coach's changes (`coach.changes` in the view), each with what went
/// wrong of each kind before it (since the change before) and after it (until
/// the next): `"before"` and `"after"`, `{kind: count}`.
pub fn changes(view: &Value) -> Vec<Value> {
    let all = friction(view, 0);
    let changes: Vec<&Value> = list(&view["coach"]["changes"]).collect();
    let at = |c: Option<&&Value>| c.and_then(|c| c["at"].as_i64());
    let counts = |from: i64, to: i64| {
        let mut out = serde_json::Map::new();
        for g in list(&all) {
            let n = list(&g["cases"])
                .filter(|c| (from..to).contains(&c["at"].as_i64().unwrap_or(0)))
                .count();
            if n > 0 {
                out.insert(g["kind"].as_str().unwrap_or_default().into(), n.into());
            }
        }
        Value::Object(out)
    };
    (0..changes.len())
        .map(|n| {
            let start = n.checked_sub(1).and_then(|n| at(changes.get(n))).unwrap_or(0);
            let end = at(changes.get(n + 1)).unwrap_or(i64::MAX);
            let here = at(changes.get(n)).unwrap_or(0);
            let mut c = changes[n].clone();
            (c["before"], c["after"]) = (counts(start, here), counts(here, end));
            c
        })
        .collect()
}

/// What went wrong on the team since `since` (milliseconds), from its record
/// only, grouped by kind, the largest group first:
/// `[{"kind", "count", "cases": [{"item", "agent", "step", "text", "by",
/// "at"}]}]`.
///
/// From each run's steps: `send_back`, a step to an agent on a run it already
/// reported on, `by` who reported last before it, its words the text; `failed`, its cause the text; `superseded`. From what the
/// daemon noted (`friction` in the view, each `{"kind", "item", "agent",
/// "text", "at"}`): a step `refused` or over a limit, a `not_done` ready, a
/// `stall`, the person having `typed` into one of the team's panes.
pub fn friction(view: &Value, since: i64) -> Value {
    let mut cases: Vec<(String, Value)> = Vec::new();
    let mut case = |kind: &str,
                    item: &Value,
                    agent: &Value,
                    step: &Value,
                    (text, by): (&Value, &Value),
                    at: i64| {
        if at >= since {
            let c = json!({"item": item, "agent": agent, "step": step, "text": text,
                               "by": by, "at": at});
            cases.push((kind.to_string(), c));
        }
    };
    for (id, i) in view["items"].as_object().into_iter().flatten() {
        let steps: Vec<&Value> = list(&i["steps"]).collect();
        for (n, s) in steps.iter().enumerate() {
            let at = s["sent_at"].as_i64().unwrap_or(0);
            let item = Value::from(id.as_str());
            let again =
                steps[..n].iter().any(|e| e["agent"] == s["agent"] && e["state"] == "reported");
            if again {
                // Sent back by the last other agent to report before it.
                let before = steps[..n].iter().filter(|e| e["agent"] != s["agent"]);
                let by = before
                    .filter(|e| e["reported_at"].as_i64().is_some_and(|t| t <= at))
                    .max_by_key(|e| e["reported_at"].as_i64());
                let (by, said) =
                    by.map_or((&Value::Null, &Value::Null), |e| (&e["agent"], &e["reply"]));
                case("send_back", &item, &s["agent"], &s["id"], (said, by), at);
            }
            match s["state"].as_str() {
                Some("failed") => {
                    case("failed", &item, &s["agent"], &s["id"], (&s["cause"], &Value::Null), at)
                }
                Some("superseded") => case(
                    "superseded",
                    &item,
                    &s["agent"],
                    &s["id"],
                    (&Value::Null, &Value::Null),
                    at,
                ),
                _ => {}
            }
        }
    }
    for f in list(&view["friction"]) {
        let kind = f["kind"].as_str().unwrap_or_default();
        case(
            kind,
            &f["item"],
            &f["agent"],
            &Value::Null,
            (&f["text"], &Value::Null),
            f["at"].as_i64().unwrap_or(0),
        );
    }
    let mut groups: Vec<(String, Vec<Value>)> = Vec::new();
    for (kind, c) in cases {
        match groups.iter_mut().find(|(k, _)| *k == kind) {
            Some((_, all)) => all.push(c),
            None => groups.push((kind, vec![c])),
        }
    }
    for (_, all) in &mut groups {
        all.sort_by_key(|c| c["at"].as_i64().unwrap_or(0));
    }
    groups.sort_by(|(a, x), (b, y)| y.len().cmp(&x.len()).then(a.cmp(b)));
    groups
        .into_iter()
        .map(|(kind, all)| json!({"kind": kind, "count": all.len(), "cases": all}))
        .collect()
}

fn list(v: &Value) -> impl Iterator<Item = &Value> {
    v.as_array().into_iter().flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn agent(name: &str, state: &str, panes: &[u32]) -> Value {
        let role = if matches!(name, "lead" | "coach") { name } else { "" };
        json!({"name": name, "role": role,
               "state": state, "panes": panes, "execution": {"title": format!("{name} app")}})
    }

    fn step(agent: &str, after: &[&str], for_each: Option<&str>, back: Option<&str>) -> Value {
        json!({"agent": agent, "after": after, "for_each": for_each, "back": back})
    }

    fn view(steps: Vec<Value>, agents: Vec<Value>) -> Value {
        json!({"running": true, "trial": false, "team": {"steps": steps}, "agents": agents,
               "items": {}, "cards": []})
    }

    /// Each row as `agent:lane:mark`, the lead and the coach by kind.
    fn names(rows: &Value) -> Vec<String> {
        list(&rows["rows"])
            .map(|r| match r["kind"].as_str().unwrap() {
                "step" => format!(
                    "{}:{}:{}",
                    r["agent"].as_str().unwrap(),
                    r["lane"],
                    r["mark"].as_str().unwrap_or("-")
                ),
                kind => kind.to_string(),
            })
            .collect()
    }

    fn edges(rows: &Value) -> Vec<(u64, u64, bool)> {
        list(&rows["edges"])
            .map(|e| (e["from"].as_u64().unwrap(), e["to"].as_u64().unwrap(), e["back"] == true))
            .collect()
    }

    /// Fan-out to three different steps, a join that waits for them, a loop
    /// back; the marks of a round in progress.
    #[test]
    fn a_fan_out_its_join_and_a_loop_back_get_lanes_and_lines() {
        let mut v = view(
            vec![
                step("scout", &[], None, None),
                step("analyst", &["scout"], Some("rival"), None),
                step("pricer", &["scout"], None, None),
                step("listener", &["scout"], None, None),
                step("designer", &["analyst", "pricer", "listener"], None, None),
                step("critic", &["designer"], None, Some("designer")),
            ],
            ["lead", "scout", "analyst", "pricer", "listener", "designer", "critic"]
                .iter()
                .map(|n| agent(n, if *n == "analyst" { "working" } else { "idle" }, &[]))
                .collect(),
        );
        v["items"] = json!({"round": {"state": "working", "steps": [
            {"id": "a1", "agent": "scout", "state": "reported"},
            {"id": "a2", "agent": "analyst", "state": "delivered"},
            {"id": "a3", "agent": "analyst", "state": "reported"},
            {"id": "a4", "agent": "pricer", "state": "reported"}]}});
        let rows = of(&v);
        assert_eq!(
            names(&rows),
            [
                "lead",
                "scout:0:reported",
                "analyst:0:working",
                "pricer:1:reported",
                "listener:2:not_asked",
                "designer:0:not_asked",
                "critic:0:not_asked"
            ]
        );
        assert_eq!(rows["lanes"], 3);
        assert_eq!(
            edges(&rows),
            [
                (1, 2, false),
                (1, 3, false),
                (1, 4, false),
                (2, 5, false),
                (3, 5, false),
                (4, 5, false),
                (5, 6, false),
                (6, 5, true)
            ]
        );
        assert_eq!(rows["rows"][2]["for_each"], "rival");
        assert_eq!(rows["rows"][2]["app"], "analyst app");
    }

    /// Every pane that runs a step is listed, by its newest step's item: two
    /// copies of one agent both, in the steps' order; a pane gone, never.
    #[test]
    fn each_running_pane_of_a_step_is_listed_by_its_newest_item() {
        let mut v = view(
            vec![step("implementer", &[], None, None), step("watcher", &[], None, None)],
            ["lead", "implementer", "watcher"].iter().map(|n| agent(n, "working", &[])).collect(),
        );
        v["items"] = json!({
            "i1": {"steps": [{"agent": "watcher", "pane": 3, "mark": "reported"}]},
            "i2": {"steps": [{"agent": "implementer", "pane": 5, "mark": "reported"}]},
            "i3": {"steps": [{"agent": "implementer", "pane": 6, "mark": "working"},
                             {"agent": "implementer", "pane": 9, "mark": null}]},
            "i4": {"steps": [{"agent": "watcher", "pane": 3, "mark": "working"}]}});
        let panes: Vec<String> = list(&of(&v)["panes"])
            .map(|p| format!("{}:{}:{}:{}", p["agent"], p["pane"], p["item"], p["mark"]))
            .map(|s| s.replace('"', ""))
            .collect();
        assert_eq!(
            panes,
            ["implementer:5:i2:reported", "implementer:6:i3:working", "watcher:3:i4:working"]
        );
    }

    /// Each change says what went wrong before it and after it, until the
    /// next change.
    #[test]
    fn each_change_counts_what_went_wrong_before_and_after_it() {
        let mut v = view(Vec::new(), vec![agent("lead", "idle", &[])]);
        v["friction"] = json!([
            {"kind": "stall", "item": "i1", "agent": "a", "text": null, "at": 5},
            {"kind": "stall", "item": "i1", "agent": "a", "text": null, "at": 15},
            {"kind": "typed", "item": "i1", "agent": "a", "text": null, "at": 25}]);
        v["coach"] = json!({"changes": [{"line": "one", "at": 10}, {"line": "two", "at": 20}]});
        let c = changes(&v);
        assert_eq!((&c[0]["before"], &c[0]["after"]), (&json!({"stall": 1}), &json!({"stall": 1})));
        assert_eq!((&c[1]["before"], &c[1]["after"]), (&json!({"stall": 1}), &json!({"typed": 1})));
        assert_eq!(c[1]["line"], "two");
    }

    /// The coach takes no steps: its row comes last, joined to none, with
    /// its own state and pane.
    #[test]
    fn the_coach_is_the_last_row_joined_to_none() {
        let agents = vec![
            agent("lead", "idle", &[]),
            agent("builder", "idle", &[]),
            agent("coach", "working", &[7]),
        ];
        let rows = of(&view(vec![step("builder", &[], None, None)], agents));
        assert_eq!(names(&rows), ["lead", "builder:0:idle", "coach"]);
        assert_eq!(edges(&rows), []);
        let coach = &rows["rows"][2];
        assert_eq!(
            (&coach["agent"], &coach["mark"], &coach["pane"]),
            (&"coach".into(), &"working".into(), &7.into())
        );
    }

    /// With no steps the lead picks among its agents: no lines. A stopped
    /// team says no state.
    #[test]
    fn without_steps_the_lead_picks_and_no_row_is_joined() {
        let v =
            view(Vec::new(), vec![agent("lead", "stopped", &[]), agent("builder", "idle", &[4])]);
        let rows = of(&v);
        assert_eq!(names(&rows), ["lead", "builder:0:idle"]);
        assert_eq!(edges(&rows), []);
        assert_eq!(rows["rows"][0]["mark"], "needs_you");
        assert_eq!(rows["rows"][1]["pane"], 4);

        let mut one = view(Vec::new(), vec![agent("writer", "working", &[9])]);
        assert_eq!(names(&of(&one)), ["writer:0:working"]);

        one["running"] = false.into();
        assert_eq!(names(&of(&one))[0], "writer:0:-");
    }

    /// Four runs of the game research team: one scout is on, one with three
    /// analysts and a listener at work and the designer queued after them,
    /// one waiting on its own until a set time, one done.
    fn four_runs() -> Value {
        let mut v = view(
            vec![
                step("scout", &[], None, None),
                step("analyst", &["scout"], Some("rival"), None),
                step("pricer", &["scout"], None, None),
                step("listener", &["scout"], None, None),
                step("designer", &["analyst", "pricer", "listener"], None, None),
                step("critic", &["designer"], None, Some("designer")),
            ],
            ["lead", "scout", "analyst", "pricer", "listener", "designer", "critic"]
                .iter()
                .map(|n| {
                    let working = ["scout", "analyst", "listener"].contains(n);
                    agent(n, if working { "working" } else { "idle" }, &[])
                })
                .collect(),
        );
        let done = |ask: &str, agent: &str, sent: i64, reported: i64| json!({"id": ask, "agent": agent, "state": "reported", "sent_at": sent, "reported_at": reported});
        let open = |ask: &str, agent: &str, sent: i64| json!({"id": ask, "agent": agent, "state": "delivered", "sent_at": sent, "reported_at": null});
        v["items"] = json!({
            "bp": {"state": "working", "at": 30, "steps": [open("b1", "scout", 300)]},
            "r30": {"state": "working", "at": 20, "steps": [
                done("r1", "scout", 100, 150), open("r2", "analyst", 160), open("r3", "analyst", 161),
                open("r4", "analyst", 162), done("r5", "pricer", 163, 200), open("r6", "listener", 164)]},
            "pn": {"state": "working", "at": 15, "steps": [done("p1", "scout", 50, 60)]},
            "r29": {"state": "done", "at": 10, "steps": [done("q1", "scout", 1, 2)]},
            "old": {"state": "sealed", "at": 5, "steps": [done("o1", "scout", 0, 1)]}});
        v["queued"] = json!([{"id": "w/q-1", "agent": "designer", "item": "r30", "why": "after"}]);
        v["wakes"] = json!([{"item": "pn", "at": 900, "text": "check the store"}]);
        v
    }

    /// Each agent's row counts what it has at work now on every open run and
    /// names those runs; a queued step says after what; the lead is on the
    /// runs it decides.
    #[test]
    fn each_row_counts_and_names_every_open_run_it_is_on() {
        let rows = of(&four_runs());
        let row = |name: &str| list(&rows["rows"]).find(|r| r["agent"] == name).unwrap().clone();
        let on = |name: &str| (row(name)["at_work"].clone(), row(name)["items"].clone());
        assert_eq!(on("scout"), (json!(1), json!(["bp"])));
        assert_eq!(on("analyst"), (json!(3), json!(["r30"])));
        assert_eq!(on("listener"), (json!(1), json!(["r30"])));
        assert_eq!(on("pricer"), (json!(0), json!([])));
        assert_eq!(
            row("pricer")["mark"],
            "reported",
            "it reported on r30, an open run, not the newest"
        );
        assert_eq!(
            row("designer")["queued"],
            json!([{"item": "r30", "why": "after", "after": ["analyst", "listener"]}])
        );
        assert_eq!(
            row("lead")["items"],
            json!([]),
            "every open run has a step at work or a time set"
        );
    }

    /// Each run is a work row, newest first: its state, how many
    /// steps are at work, its steps in the order sent (side by side while an
    /// earlier one is still at work, an agent's copies one entry), and what
    /// comes next and what it waits for.
    #[test]
    fn each_work_row_says_its_state_and_its_stage() {
        let v = four_runs();
        let w = work(&v);
        let ids: Vec<&str> = w.iter().map(|w| w["item"].as_str().unwrap()).collect();
        assert_eq!(ids, ["bp", "r30", "pn", "r29", "old"]);
        let st =
            |w: &Value| (w["state"].as_str().unwrap().to_string(), w["at_work"].as_u64().unwrap());
        assert_eq!(
            w.iter().map(st).collect::<Vec<_>>(),
            [
                ("working".into(), 1),
                ("working".into(), 4),
                ("pending".into(), 0),
                ("done".into(), 0),
                ("done".into(), 0)
            ]
        );
        let over: Vec<bool> = w.iter().map(|w| w["over"] == true).collect();
        assert_eq!(over, [false, false, false, true, true]);
        assert_eq!(
            w[1]["stage"],
            json!([[{"agent": "scout", "mark": "done", "copies": 1, "try": 1}],
                   [{"agent": "analyst", "mark": "working", "copies": 3, "try": 1},
                    {"agent": "pricer", "mark": "done", "copies": 1, "try": 1},
                    {"agent": "listener", "mark": "working", "copies": 1, "try": 1}]])
        );
        assert_eq!(
            w[1]["next"],
            json!({"agent": "designer", "after": ["analyst", "listener"], "why": "after"})
        );
        assert_eq!(
            w[0]["next"],
            json!({"agent": "analyst", "after": ["scout"], "why": null}),
            "the first step team.md lists that it has not asked"
        );
        assert_eq!(
            (&w[2]["next"], &w[2]["wake"]),
            (&Value::Null, &json!(900)),
            "it waits on its own"
        );
        assert_eq!(w[3]["next"], Value::Null, "over: nothing comes next");

        // What needs the person on a run, and a held team.
        let mut v2 = v.clone();
        v2["cards"] = json!([{"id": "w/c-2", "kind": "failed", "step": "b1"}]);
        assert_eq!(
            (&work(&v2)[0]["state"], &work(&v2)[0]["needs"]),
            (&json!("needs_you"), &json!(1))
        );
        v2["held"] = true.into();
        let held: Vec<Value> = work(&v2).iter().map(|w| w["state"].clone()).collect();
        assert_eq!(held, ["held", "held", "held", "done", "done"]);

        let mut v3 = v.clone();
        v3["items"]["r29"]["state"] = "not_done".into();
        v3["items"]["r29"]["steps"][0]["reply"] = "No source for 2.".into();
        v3["items"]["r30"]["state"] = "stopped".into();
        v3["items"]["bp"]["trial"] = true.into();
        v3["items"]["bp"]["state"] = "ready".into();
        let states: Vec<Value> = work(&v3).iter().map(|w| w["state"].clone()).collect();
        assert_eq!(states, ["trial", "stopped", "pending", "not_done", "done"]);
        let last: Vec<Value> = work(&v3).iter().map(|w| w["last"].clone()).collect();
        assert_eq!(last[3], json!({"agent": "scout", "said": "No source for 2."}));
        assert_eq!(last[4], Value::Null);
        assert_eq!(work(&v3)[3]["stage"], json!([]), "its words stand for its step");
    }

    /// Who a run was given to, each agent once whatever its steps, then who
    /// it goes to next and after whom.
    #[test]
    fn a_run_says_who_it_was_given_to_with_each_one_s_tries() {
        let mut v = view(
            vec![
                step("scout", &[], None, None),
                step("analyst", &["scout"], Some("rival"), None),
                step("listener", &["scout"], None, None),
                step("designer", &["analyst", "listener"], None, None),
            ],
            vec![agent("scout", "idle", &[]), agent("designer", "idle", &[])],
        );
        v["items"] = json!({"r": {"state": "working", "at": 1, "steps": [
            {"id": "a1", "agent": "scout", "state": "reported", "title": "Look around.",
             "reply": "Found 3 rivals.", "reported_at": 20, "pane": 4},
            {"id": "a2", "agent": "analyst", "state": "reported", "reply": "Wrote 1 report."},
            {"id": "a3", "agent": "analyst", "state": "failed", "title": "Read rival 2.",
             "cause": "API error 529", "failed_at": [31]},
            {"id": "a4", "agent": "listener", "state": "superseded"},
            {"id": "a6", "tried": [["a5", null]], "agent": "listener", "state": "delivered",
             "title": "Read the threads.", "failed_at": [25], "sent_at": 30}]}});
        let w = work(&v);
        let given: Vec<&Value> = list(&w[0]["assigned"]).collect();
        let every = |k: &str| given.iter().map(|g| g[k].clone()).collect::<Vec<_>>();
        assert_eq!(every("agent"), ["scout", "analyst", "listener", "designer"]);
        assert_eq!(every("state"), ["done", "failed", "working", "waits"]);
        assert_eq!(
            (&given[0]["said"], &given[0]["app"], &given[0]["pane"]),
            (&json!("Found 3 rivals."), &json!("scout app"), &json!(4))
        );
        let a = given[1];
        assert_eq!(
            (&a["of"], &a["times"], &a["done"], &a["failed"], &a["cause"], &a["said"]),
            (
                &json!(2),
                &json!(1),
                &json!(1),
                &json!(1),
                &json!("API error 529"),
                &json!("Wrote 1 report.")
            )
        );
        let l = given[2];
        assert_eq!(
            (&l["of"], &l["try"], &l["failed_at"], &l["sent_at"]),
            (&json!(1), &json!(2), &json!([25]), &json!(30)),
            "a step taken back for another is no try"
        );
        assert_eq!(given[3]["after"], json!(["analyst", "listener"]));

        // One that is over waits for nobody.
        v["items"]["r"]["state"] = "done".into();
        assert_eq!(list(&work(&v)[0]["assigned"]).count(), 3);

        // One the person stopped keeps what was to go next, which waits for
        // them alone: its agent is not queued.
        v["items"]["r"]["state"] = "stopped".into();
        v["queued"] = json!([{"id": "w/q-1", "agent": "designer", "item": "r", "why": "after"}]);
        let w = work(&v);
        let last = &w[0]["assigned"][3];
        assert_eq!((&last["agent"], &last["state"]), (&json!("designer"), &json!("queued")));
        let rows = of(&v);
        let row = list(&rows["rows"]).find(|r| r["agent"] == "designer").unwrap();
        assert_eq!(row["queued"], json!([]), "{row}");
    }

    /// What went wrong since a time, from the record only, grouped by kind,
    /// the largest group first: a step to an agent on a run it already
    /// reported on, a failed or superseded step, and what the daemon noted.
    #[test]
    fn friction_is_counted_from_the_record_the_largest_group_first() {
        let mut v = view(Vec::new(), Vec::new());
        v["items"] = json!({
            "a": {"state": "ready", "steps": [
                {"id": "a1", "agent": "pricer", "state": "reported", "sent_at": 100},
                {"id": "a2", "agent": "critic", "state": "reported", "sent_at": 110,
                 "reported_at": 115, "reply": "A price has no source."},
                {"id": "a3", "agent": "pricer", "state": "reported", "sent_at": 120},
                {"id": "a4", "agent": "pricer", "state": "failed", "cause": "rate limit", "sent_at": 130}]},
            "b": {"state": "working", "steps": [
                {"id": "b1", "agent": "pricer", "state": "reported", "sent_at": 10},
                {"id": "b2", "agent": "pricer", "state": "superseded", "sent_at": 140},
                {"id": "b3", "agent": "pricer", "state": "delivered", "sent_at": 150}]}});
        v["friction"] = json!([
            {"kind": "stall", "item": "b", "agent": "pricer", "at": 160},
            {"kind": "typed", "item": null, "agent": "scout", "at": 170},
            {"kind": "refused", "item": "a", "agent": "critic", "text": "steps_per_item", "at": 50}]);
        let f = friction(&v, 100);
        let kinds: Vec<(String, u64)> = f
            .as_array()
            .unwrap()
            .iter()
            .map(|g| (g["kind"].as_str().unwrap().to_string(), g["count"].as_u64().unwrap()))
            .collect();
        assert_eq!(
            kinds,
            [
                ("send_back".into(), 4),
                ("failed".into(), 1),
                ("stall".into(), 1),
                ("superseded".into(), 1),
                ("typed".into(), 1)
            ],
            "the refusal came before the time asked for; b1 too"
        );
        assert_eq!(
            f[0]["cases"][0],
            json!({"item": "a", "agent": "pricer", "step": "a3",
                   "text": "A price has no source.", "by": "critic", "at": 120})
        );
        assert_eq!(f[1]["cases"][0]["text"], "rate limit");
    }

    /// A step its agent's app ended on an error holds the team: that agent
    /// needs the person.
    #[test]
    fn an_agent_whose_step_failed_needs_you() {
        let mut v = view(
            vec![step("scout", &[], None, None)],
            vec![agent("lead", "idle", &[1]), agent("scout", "idle", &[4])],
        );
        v["items"] = json!({"i1": {"state": "working",
            "steps": [{"id": "a1", "agent": "scout", "pane": 4, "state": "failed"}]}});
        v["cards"] = json!([{"kind": "failed", "step": "a1", "pane": 4}]);
        assert_eq!(names(&of(&v)), ["lead", "scout:0:needs_you"]);
    }

    /// While a team is made, a step whose agent is not written yet is
    /// missing; a change marks the steps it touched; agents the steps leave
    /// out follow with no lines.
    #[test]
    fn a_step_not_yet_written_is_missing_and_a_change_marks_what_it_touched() {
        let mut v = view(
            vec![
                step("researcher", &[], None, None),
                step("checker", &["researcher"], None, Some("researcher")),
            ],
            vec![
                agent("lead", "stopped", &[]),
                agent("researcher", "stopped", &[]),
                agent("spare", "stopped", &[]),
            ],
        );
        v["running"] = false.into();
        v["making"] = json!({"kind": "change", "files": {"agents/researcher.md": "changed"}});
        let rows = of(&v);
        assert_eq!(names(&rows), ["lead", "researcher:0:-", "checker:0:-", "spare:0:-"]);
        assert_eq!(
            (&rows["rows"][2]["missing"], &rows["rows"][1]["changed"]),
            (&true.into(), &true.into())
        );
        assert_eq!(edges(&rows), [(1, 2, false), (2, 1, true)]);
    }
}
