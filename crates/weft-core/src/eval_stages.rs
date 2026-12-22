//! Which harness an Eval's readers run in, which model and effort each role
//! runs on, and how many readers run at once. The gather is Weft's own: it
//! opens the Eval through RingFrame's crate, which reads the change with Git
//! and records it as gathered. Each judge is a session of that harness Weft
//! starts; Weft calls no model and checks no model name — the harness owns
//! its catalogue. Weft ships no tiers: a role `config.toml` sets nothing for
//! is given RingFrame's own.

use serde_json::{Map, Value, json};

use crate::models::Offers;

/// The debate's roles, in the order they run: the whole reading of the
/// change (with its re-reads and the requirements task), then the questions
/// for the person.
pub const DEBATE_ROLES: [&str; 2] = ["read", "question"];

/// The effort a reader reads at with none set: Balanced's. Quick is `low`,
/// Thorough `high`.
pub const BALANCED: &str = "medium";

/// The debate, resolved: where it runs, and what each role that has a setting
/// was asked to run on. A role with neither is left out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stage {
    pub harness: String,
    pub roles: Vec<(String, Option<String>, Option<String>)>,
    /// The roles that run in a harness of their own, and that harness.
    pub hosts: Vec<(String, String)>,
    /// How many judges run at once.
    pub judges: usize,
}

impl Stage {
    /// The harness a task of `role` runs in: the role's own, else the
    /// debate's.
    pub fn harness_of(&self, role: &str) -> &str {
        self.hosts.iter().find(|(r, _)| r == role).map_or(&self.harness, |(_, h)| h)
    }

    /// Every harness the debate's judges run in, once each: the debate's,
    /// then each role's own in the order the roles run.
    pub fn harnesses(&self) -> Vec<&str> {
        let mut out = vec![self.harness.as_str()];
        for role in DEBATE_ROLES {
            let h = self.harness_of(role);
            if !out.contains(&h) {
                out.push(h);
            }
        }
        out
    }
}

/// How many judges run at once when the debate does not say.
pub const JUDGES: usize = 8;

/// The debate for this project: its harness is `[eval.debate] harness`, else
/// `routing.eval`, else `fallback`; each role is what `[eval.debate]` sets,
/// its own `harness` included. A model is one app's: with no app set, only a
/// role that names its own has one.
pub fn resolve(stages: Option<&Value>, eval: Option<&str>, fallback: &str) -> Stage {
    let route = stages.and_then(|e| e.get("debate"));
    let named = route.and_then(|r| r.get("harness")).and_then(Value::as_str).or(eval);
    let harness = named.unwrap_or(fallback).to_string();
    let roles = DEBATE_ROLES
        .iter()
        .filter_map(|role| {
            let set = route.and_then(|r| r.get(*role));
            let pick = |key: &str| {
                set.and_then(|s| s.get(key))
                    .and_then(Value::as_str)
                    .filter(|v| !v.is_empty())
                    .map(str::to_string)
            };
            let of_an_app = named.is_some() || pick("harness").is_some();
            let (model, effort) = (pick("model").filter(|_| of_an_app), pick("effort"));
            (model.is_some() || effort.is_some()).then(|| (role.to_string(), model, effort))
        })
        .collect();
    let hosts = DEBATE_ROLES
        .iter()
        .filter_map(|role| {
            let h = route?.get(*role)?.get("harness")?.as_str().filter(|h| !h.is_empty())?;
            Some((role.to_string(), h.to_string()))
        })
        .collect();
    let judges = route.and_then(|r| r.get("judges")).and_then(Value::as_u64);
    Stage { harness, roles, hosts, judges: judges.map_or(JUDGES, |n| n as usize) }
}

/// Who reads an Eval unless the person picks another, as `resolve` says,
/// and whether a setting said so (`[eval.debate] harness` or `routing.eval`)
/// rather than the work, whose latest Ask's harness is `work`.
pub fn reader(stages: Option<&Value>, eval: Option<&str>, work: &str) -> (String, bool) {
    let debate = stages.and_then(|e| e.get("debate")).and_then(|r| r.get("harness"));
    let set = debate.and_then(Value::as_str).is_some() || eval.is_some();
    (resolve(stages, eval, work).harness, set)
}

/// The settings that go once `key` was changed, `was` being the machine's
/// before and `now` after: a reader keeps no model that its app does not
/// offer, and no effort that its model does not have. With the work's own app
/// to read, each reader is as that app starts, however carefully it reads.
/// `offers` is what the app that reads now said, and `efforts` those its
/// harness file names, for one that has not said.
pub fn outdated(
    was: &Value,
    now: &Value,
    key: &[&str],
    offers: Option<&Offers>,
    efforts: &[String],
) -> Vec<Vec<String>> {
    let roles = match key {
        ["eval", "debate", "harness"] => &DEBATE_ROLES[..],
        ["eval", "debate", role, "model"] => std::slice::from_ref(role),
        _ => return Vec::new(),
    };
    let app = key.len() == 3;
    let of = |v: &Value| {
        let own = v["eval"]["debate"]["harness"].as_str();
        own.or(v["routing"]["eval"].as_str()).map(str::to_string)
    };
    let debate = &now["eval"]["debate"];
    let mut out: Vec<Vec<String>> = Vec::new();
    let mut go = |path: &[&str]| out.push(path.iter().map(|k| k.to_string()).collect());
    let own_app = app && debate["harness"].is_null();
    if own_app && !now["routing"]["eval"].is_null() {
        go(&["routing", "eval"]);
    }
    let set = |role: &str, field: &str| debate[role][field].as_str();
    let care = set(DEBATE_ROLES[0], "effort");
    let care = care.filter(|c| ["low", BALANCED, "high"].contains(c));
    let same = care.is_some() && DEBATE_ROLES.iter().all(|r| set(r, "effort") == care);
    for role in roles.iter().filter(|r| set(r, "harness").is_none()) {
        let mut model = set(role, "model");
        let offered = |m: &str| match offers {
            Some(o) => o.efforts(m).is_some(),
            None => of(was) == of(now),
        };
        if app && model.is_some_and(|m| own_app || !offered(m)) {
            go(&["eval", "debate", role, "model"]);
            model = None;
        }
        let has = |effort: &str| {
            let on = offers.and_then(|o| o.efforts(model.unwrap_or(&o.model)));
            match on {
                Some(on) => on.iter().any(|e| e.id == effort),
                None => efforts.is_empty() || efforts.iter().any(|e| e == effort),
            }
        };
        if set(role, "effort").is_some_and(|e| if own_app { !same } else { !has(e) }) {
            go(&["eval", "debate", role, "effort"]);
        }
    }
    out
}

/// The debate on the harness the person picked for this Eval. Another
/// harness than the project's reads alone: the roles' own models, efforts
/// and harnesses were set for the project's.
pub fn picked(stage: Stage, harness: Option<&str>) -> Stage {
    match harness.filter(|h| !h.is_empty() && *h != stage.harness) {
        Some(h) => Stage { harness: h.to_string(), roles: Vec::new(), hosts: Vec::new(), ..stage },
        None => stage,
    }
}

/// The debate on the model and effort the person picked for this Eval: they
/// are the picked harness's own, so every role runs there, on them.
pub fn on(stage: Stage, model: Option<&str>, effort: Option<&str>) -> Stage {
    let given = |v: Option<&str>| v.filter(|v| !v.is_empty()).map(str::to_string);
    let (model, effort) = (given(model), given(effort));
    if model.is_none() && effort.is_none() {
        return stage;
    }
    let role = |r: &str| (r.to_string(), model.clone(), effort.clone());
    Stage { roles: DEBATE_ROLES.map(role).into(), hosts: Vec::new(), ..stage }
}

/// Each reader with no effort set reads at Balanced's, unless `takes` says
/// its app's model has no such effort: that one reads as its app starts.
/// `takes` is given the reader's harness and the model set for it.
pub fn balanced(stage: Stage, takes: impl Fn(&str, Option<&str>) -> bool) -> Stage {
    let roles = DEBATE_ROLES
        .iter()
        .filter_map(|role| {
            let set = stage.roles.iter().find(|r| r.0 == *role).cloned();
            let (model, effort) = set.map_or((None, None), |r| (r.1, r.2));
            let effort = effort.or_else(|| {
                takes(stage.harness_of(role), model.as_deref()).then(|| BALANCED.to_string())
            });
            (model.is_some() || effort.is_some()).then(|| (role.to_string(), model, effort))
        })
        .collect();
    Stage { roles, ..stage }
}

/// The roles as RingFrame takes them, when any is set.
pub fn agents(stage: &Stage) -> Option<Value> {
    let mut out = Map::new();
    for (role, model, effort) in &stage.roles {
        let mut keys = Map::new();
        if let Some(m) = model {
            keys.insert("model".into(), json!(m));
        }
        if let Some(e) = effort {
            keys.insert("effort".into(), json!(e));
        }
        out.insert(role.clone(), Value::Object(keys));
    }
    (!out.is_empty()).then_some(Value::Object(out))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn role(stage: &Stage, name: &str) -> Option<(Option<String>, Option<String>)> {
        stage.roles.iter().find(|r| r.0 == name).map(|r| (r.1.clone(), r.2.clone()))
    }

    #[test]
    fn the_debate_harness_wins_over_routing_eval_which_wins_over_the_fallback() {
        let split = json!({"debate": {"harness": "codex"}});
        assert_eq!(resolve(Some(&split), Some("claude-code"), "antigravity").harness, "codex");
        assert_eq!(resolve(None, Some("claude-code"), "antigravity").harness, "claude-code");
        assert_eq!(resolve(None, None, "antigravity").harness, "antigravity");
    }

    #[test]
    fn eight_judges_run_at_once_unless_the_debate_says() {
        assert_eq!(resolve(None, None, "codex").judges, JUDGES);
        assert_eq!(JUDGES, 8);
        let three = json!({"debate": {"judges": 3}});
        assert_eq!(resolve(Some(&three), None, "codex").judges, 3);
    }

    #[test]
    fn a_role_runs_on_what_the_debate_sets_and_nothing_else() {
        let stages = json!({"debate": {"question": {"effort": "xhigh"}, "read": {"model": "m"}}});
        let d = resolve(Some(&stages), Some("codex"), "codex");
        assert_eq!(role(&d, "question"), Some((None, Some("xhigh".into()))));
        assert_eq!(role(&d, "read"), Some((Some("m".into()), None)));
        assert_eq!(
            agents(&d),
            Some(json!({"read": {"model": "m"}, "question": {"effort": "xhigh"}}))
        );
        assert_eq!(agents(&resolve(None, None, "codex")), None, "nothing set");
        let earlier = json!({"debate": {"map": {"model": "m"}, "confirm": {"effort": "high"}}});
        assert_eq!(agents(&resolve(Some(&earlier), None, "codex")), None, "earlier roles are gone");
    }

    /// With no effort set a reader reads at Balanced's, where its app's model
    /// has it; an effort set stays.
    #[test]
    fn a_reader_with_no_effort_reads_balanced_where_its_model_has_it() {
        let stages = json!({"debate": {"harness": "codex",
            "read": {"model": "m"}, "question": {"effort": "high"}}});
        let all = balanced(resolve(Some(&stages), None, "grok"), |_, _| true);
        assert_eq!(role(&all, "read"), Some((Some("m".into()), Some("medium".into()))));
        assert_eq!(role(&all, "question"), Some((None, Some("high".into()))));
        let none = balanced(resolve(None, None, "grok"), |h, m| h == "grok" && m.is_none());
        assert_eq!(
            agents(&none),
            Some(json!({"read": {"effort": "medium"}, "question": {"effort": "medium"}}))
        );
        let lacks = balanced(resolve(Some(&stages), None, "grok"), |_, m| m != Some("m"));
        assert_eq!(role(&lacks, "read"), Some((Some("m".into()), None)), "its model has none");
    }

    /// A role may run in a harness of its own; one that names none runs in
    /// the debate's.
    #[test]
    fn a_role_runs_in_its_own_harness_else_the_debates() {
        let stages = json!({"debate": {"harness": "codex",
            "question": {"harness": "claude-code", "effort": "high"}}});
        let d = resolve(Some(&stages), None, "grok");
        assert_eq!(d.harness_of("read"), "codex");
        assert_eq!(d.harness_of("question"), "claude-code");
        assert_eq!(d.harnesses(), ["codex", "claude-code"]);
        assert_eq!(agents(&d), Some(json!({"question": {"effort": "high"}})), "no harness in it");
        assert_eq!(resolve(None, None, "codex").harnesses(), ["codex"]);
    }
    #[test]
    fn the_reader_says_whether_a_setting_or_the_work_picked_it() {
        assert_eq!(reader(None, None, "codex"), ("codex".into(), false));
        assert_eq!(reader(None, Some("grok"), "codex"), ("grok".into(), true));
        let stages = json!({"debate": {"harness": "claude-code"}});
        assert_eq!(reader(Some(&stages), Some("grok"), "codex"), ("claude-code".into(), true));
        let roles_only = json!({"debate": {"read": {"effort": "high"}}});
        assert_eq!(reader(Some(&roles_only), None, "codex"), ("codex".into(), false));
    }

    #[test]
    fn a_reader_s_model_and_effort_follow_the_app_that_reads() {
        use crate::models::Model;
        use crate::session::Named;
        let model = |id: &str, efforts: &[&str]| Model {
            id: id.into(),
            name: id.into(),
            efforts: efforts.iter().map(|e| Named { id: (*e).into(), name: (*e).into() }).collect(),
        };
        let sol = Offers {
            model: "sol".into(),
            effort: Some("high".into()),
            models: vec![model("sol", &["low", "high"]), model("luna", &["low"])],
        };
        let machine = |harness: Value, read: Value, question: Value| json!({"eval": {"debate": {"harness": harness, "read": read, "question": question}}});
        let gone = |now: &Value, key: &str, offers: Option<&Offers>| -> Vec<String> {
            let key: Vec<&str> = key.split('.').collect();
            let was = machine(json!("grok"), json!({}), json!({}));
            let efforts = ["low", "high"].map(String::from);
            outdated(&was, now, &key, offers, &efforts).iter().map(|k| k.join(".")).collect()
        };
        let app = "eval.debate.harness";
        let read = |field: &str| format!("eval.debate.read.{field}");

        let on = |read: Value| machine(json!("codex"), read, json!({"effort": "low"}));
        let from_grok = on(json!({"model": "grok-4", "effort": "max"}));
        assert_eq!(gone(&from_grok, app, Some(&sol)), [read("model"), read("effort")]);
        assert_eq!(gone(&from_grok, app, None), [read("model"), read("effort")], "not said yet");
        let kept = on(json!({"model": "luna", "effort": "low"}));
        assert!(gone(&kept, app, Some(&sol)).is_empty(), "offered there too");
        let other = on(json!({"model": "luna", "effort": "high"}));
        assert_eq!(gone(&other, &read("model"), Some(&sol)), [read("effort")], "luna has no high");
        let own_place = on(json!({"harness": "grok", "model": "grok-4", "effort": "max"}));
        assert!(gone(&own_place, app, Some(&sol)).is_empty(), "a reader with an app of its own");

        // The work's own app: as it starts, and as carefully as was chosen.
        let mut quick = machine(
            json!(null),
            json!({"model": "luna", "effort": "low"}),
            json!({"effort": "low"}),
        );
        quick["routing"] = json!({"eval": "codex"});
        assert_eq!(gone(&quick, app, None), ["routing.eval".to_string(), read("model")]);
        let custom = machine(json!(null), json!({"effort": "low"}), json!({}));
        assert_eq!(gone(&custom, app, None), [read("effort")]);
        let stage = resolve(Some(&quick["eval"]), None, "claude-code");
        assert_eq!(role(&stage, "read"), Some((None, Some("low".into()))), "a model is one app's");
    }

    #[test]
    fn a_harness_the_person_picked_reads_alone() {
        let stages = json!({"debate": {"harness": "claude-code",
            "map": {"model": "haiku"}, "reduce": {"harness": "codex"}}});
        let stage = resolve(Some(&stages), None, "grok");
        assert_eq!(picked(stage.clone(), None), stage, "no pick");
        assert_eq!(picked(stage.clone(), Some("claude-code")), stage, "the same harness");
        let other = picked(stage.clone(), Some("grok"));
        assert_eq!(other.harness, "grok");
        assert!(other.roles.is_empty() && other.hosts.is_empty(), "{other:?}");
        assert_eq!(other.judges, stage.judges);
        assert_eq!(on(stage.clone(), None, Some("")), stage, "no model picked");
        let both = on(stage.clone(), Some("m"), None);
        assert_eq!((both.harness.as_str(), both.hosts.len()), ("claude-code", 0));
        assert_eq!(role(&both, "question"), Some((Some("m".into()), None)));
    }
}
