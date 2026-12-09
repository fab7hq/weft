//! A team's rows as every screen draws them: the lead, then one row per
//! step in the order `team.md` lists them, each with its own agent app and
//! how it stands now, then the run's Eval and Seal. Each step has a lane, and
//! the lines between rows are given, so a screen only draws a dot at
//! `(lane, row)` and a line for each edge; none of them lays anything out.

use serde_json::{Value, json};

/// The rows of a weave, from its view as clients are shown it:
/// `{"rows": [...], "edges": [{"from", "to", "back"}], "lanes": n,
/// "panes": [...]}`.
///
/// A row is `{"kind", "agent", "app", "mark", "pane", "lane", "for_each",
/// "back", "after", "changed", "missing", "auto"}`: `kind` is `lead`, `step`,
/// `eval` or `seal`; `mark` one of `working`, `reported`, `not_asked`,
/// `idle`, `needs_you` or null; `pane` the live pane a click opens; `auto`
/// whether the Eval starts on its own (a Seal is always the person's). An edge joins two rows by
/// their index: a step to one that waits for it, the last steps to Eval,
/// Eval to Seal; `back` is a step's findings going back to an earlier one.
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
    let row = |kind: &str, name: &str, step: Option<&Value>| {
        let a = agents.iter().find(|a| a["name"] == name);
        let file = format!("agents/{name}.md");
        json!({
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
            "auto": false,
        })
    };

    let mut rows: Vec<Value> = lead
        .and_then(|l| l["name"].as_str())
        .map(|name| row("lead", name, None))
        .into_iter()
        .collect();
    let lead_name = lead.and_then(|l| l["name"].as_str());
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
        if Some(name) != lead_name && !named(name) {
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
    // The run's end: Eval after the last steps, then Seal. A team of one
    // runs into it as its one step; agents the lead picks do not.
    let one = lead.is_none() && agents.len() == 1;
    let last: Vec<usize> = if declared.is_empty() {
        if one { vec![first] } else { Vec::new() }
    } else {
        (0..declared.len())
            .filter(|&i| {
                let name = &declared[i]["agent"];
                !declared.iter().any(|s| list(&s["after"]).any(|a| a == name))
            })
            .map(|i| first + i)
            .collect()
    };
    let eval = rows.len();
    let end = |kind: &str, auto: bool| {
        json!({"kind": kind, "agent": null, "app": null, "mark": null, "pane": null, "lane": 0,
               "for_each": null, "back": null, "after": [], "changed": false, "missing": false,
               "auto": auto})
    };
    rows.push(end("eval", team["auto_eval"] == true));
    rows.push(end("seal", false));
    edges.extend(last.into_iter().map(|from| edge(from, eval, false)));
    edges.push(edge(eval, eval + 1, false));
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
    /// The newest work's steps, while it is not ready.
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
        // The newest work: the one whose first step sorts last.
        let first = |(id, i): &(&String, &Value)| {
            let ask = &i["steps"][0]["ask"];
            ask.as_str().map_or_else(|| id.to_string(), str::to_string)
        };
        let newest = items.iter().filter(|(_, i)| i["state"] != "sealed").fold(
            None::<&(&String, &Value)>,
            |a, b| match a {
                Some(a) if first(b) < first(a) => Some(a),
                _ => Some(b),
            },
        );
        let in_round = trial || (running && newest.is_some_and(|(_, i)| i["state"] != "ready"));
        let round =
            in_round.then(|| newest.map(|(_, i)| list(&i["steps"]).collect()).unwrap_or_default());
        let steps: Vec<&Value> = items.iter().flat_map(|(_, i)| list(&i["steps"])).collect();
        let unproven = list(&view["cards"])
            .filter(|c| ["unproven", "not_the_ask", "failed"].iter().any(|k| c["kind"] == *k))
            .filter_map(|c| {
                let of = |s: &&&Value| {
                    (!c["step"].is_null() && s["ask"] == c["step"])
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

fn list(v: &Value) -> impl Iterator<Item = &Value> {
    v.as_array().into_iter().flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn agent(name: &str, state: &str, panes: &[u32]) -> Value {
        json!({"name": name, "role": if name == "lead" { "lead" } else { "" },
               "state": state, "panes": panes, "execution": {"title": format!("{name} app")}})
    }

    fn step(agent: &str, after: &[&str], for_each: Option<&str>, back: Option<&str>) -> Value {
        json!({"agent": agent, "after": after, "for_each": for_each, "back": back})
    }

    fn view(steps: Vec<Value>, agents: Vec<Value>) -> Value {
        json!({"running": true, "trial": false, "team": {"steps": steps}, "agents": agents,
               "items": {}, "cards": []})
    }

    /// Each row as `agent:lane:mark`, the lead and the run's end by kind.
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
    /// back, then Eval and Seal; the marks of a round in progress.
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
            {"ask": "a1", "agent": "scout", "state": "reported"},
            {"ask": "a2", "agent": "analyst", "state": "delivered"},
            {"ask": "a3", "agent": "analyst", "state": "reported"},
            {"ask": "a4", "agent": "pricer", "state": "reported"}]}});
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
                "critic:0:not_asked",
                "eval",
                "seal"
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
                (6, 5, true),
                (6, 7, false),
                (7, 8, false)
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

    /// With no steps the lead picks among its agents: no lines but Eval to
    /// Seal. A team of one runs into its Eval. A stopped team says no state.
    #[test]
    fn without_steps_the_lead_picks_and_a_team_of_one_runs_into_its_eval() {
        let v =
            view(Vec::new(), vec![agent("lead", "stopped", &[]), agent("builder", "idle", &[4])]);
        let rows = of(&v);
        assert_eq!(names(&rows), ["lead", "builder:0:idle", "eval", "seal"]);
        assert_eq!(edges(&rows), [(2, 3, false)]);
        assert_eq!(rows["rows"][0]["mark"], "needs_you");
        assert_eq!(rows["rows"][1]["pane"], 4);

        let mut one = view(Vec::new(), vec![agent("writer", "working", &[9])]);
        one["team"]["auto_eval"] = true.into();
        let rows = of(&one);
        assert_eq!(names(&rows), ["writer:0:working", "eval", "seal"]);
        assert_eq!(edges(&rows), [(0, 1, false), (1, 2, false)]);
        assert_eq!(
            (&rows["rows"][1]["auto"], &rows["rows"][2]["auto"]),
            (&true.into(), &false.into())
        );

        one["running"] = false.into();
        assert_eq!(names(&of(&one))[0], "writer:0:-");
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
            "steps": [{"ask": "a1", "agent": "scout", "pane": 4, "state": "failed"}]}});
        v["cards"] = json!([{"kind": "failed", "step": "a1", "pane": 4}]);
        assert_eq!(names(&of(&v)), ["lead", "scout:0:needs_you", "eval", "seal"]);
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
        assert_eq!(
            names(&rows),
            ["lead", "researcher:0:-", "checker:0:-", "spare:0:-", "eval", "seal"]
        );
        assert_eq!(
            (&rows["rows"][2]["missing"], &rows["rows"][1]["changed"]),
            (&true.into(), &true.into())
        );
        assert_eq!(edges(&rows), [(1, 2, false), (2, 1, true), (2, 4, false), (4, 5, false)]);
    }
}
