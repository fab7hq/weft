//! What the readers' answers come to.

use super::*;

/// One reading of one item: the kind of task it came in, and its answer
/// (`None` when the task asked and the reading gave none that checked).
#[derive(Clone, Debug)]
pub(super) struct Reading {
    pub(super) task: String,
    pub(super) kind: &'static str,
    pub(super) answer: Option<Value>,
}

/// What a reading said of an item, as its result counts it: a unit is
/// `explained` or `unexplained`; a requirement `met`, `not_met`
/// or `unknown`. None when it gave no answer.
pub(super) fn said(item: &str, r: &Reading) -> Option<&'static str> {
    let a = r.answer.as_ref()?;
    Some(if item.starts_with("w|") {
        match a["answer"].as_str() {
            Some("unexplained" | "conflicts") => "unexplained",
            _ => "explained",
        }
    } else {
        match a["vote"].as_str() {
            Some("met") => "met",
            Some("not_met") => "not_met",
            _ => "unknown",
        }
    })
}

/// Whether an item is read again: never read, or read once with no answer,
/// as `unexplained` or as `unknown`; or read twice and split. Every other
/// answer stands as given, and nothing is read a fourth time.
pub(super) fn open_again(item: &str, readings: &[Reading]) -> bool {
    let said: Vec<Option<&str>> = readings.iter().map(|r| said(item, r)).collect();
    match said.as_slice() {
        [] => true,
        [one] => matches!(one, None | Some("unexplained" | "unknown")),
        [a, b] => a.is_none() || a != b,
        _ => false,
    }
}

/// An item's result at face value: what most of its readings said, and how
/// many agree with it. No majority, or a majority of `unknown`, is
/// `unsettled`, with none agreeing.
pub(super) fn result_of(item: &str, readings: &[Reading]) -> (&'static str, usize) {
    let mut count: BTreeMap<&'static str, usize> = BTreeMap::new();
    for s in readings.iter().filter_map(|r| said(item, r)) {
        *count.entry(s).or_default() += 1;
    }
    let answered: usize = count.values().sum();
    match count.into_iter().find(|(_, n)| 2 * n > answered) {
        Some((s, n)) if s != "unknown" => (s, n),
        _ => ("unsettled", 0),
    }
}

/// Each item's readings, in the order the tasks were read: what an accepted
/// reading answered of it, `None` where that reading asked and kept no answer.
pub(super) fn readings(st: &Status, tasks: &[Task]) -> BTreeMap<String, Vec<Reading>> {
    let mut out: BTreeMap<String, Vec<Reading>> = BTreeMap::new();
    for t in readings_of(tasks) {
        let Some(doc) = st.accepted.get(&t.id) else { continue };
        let mut said: BTreeMap<String, Value> = BTreeMap::new();
        for w in array_of(doc, "windows") {
            said.insert(format!("w|{}", str_of(w, "id")), w.clone());
        }
        for r in array_of(doc, "requirements") {
            said.insert(format!("r|{}", str_of(r, "id")), r.clone());
        }
        for item in &t.items {
            out.entry(item.clone()).or_default().push(Reading {
                task: t.id.clone(),
                kind: t.kind,
                answer: said.get(item).cloned(),
            });
        }
    }
    out
}

/// A reading as the record keeps it: its task, and its answer.
pub(super) fn kept_reading(r: &Reading) -> Value {
    json!({"task": r.task, "kind": r.kind, "answer": r.answer})
}

/// The questions for the person, in the question reader's order, each with
/// its id; an item the reader's answer left out is asked on its own, in the
/// Eval reader's own sentence.
pub(super) fn questions_of(ctx: &Ctx, st: &Status, tasks: &[Task]) -> Vec<Value> {
    let Some(t) = tasks.iter().find(|t| t.kind == "question") else { return Vec::new() };
    let mut out: Vec<Value> = Vec::new();
    let answer = st.accepted.get(&t.id);
    for q in answer.map_or(&[][..], |a| array_of(a, "questions")) {
        let mut q = json!({"ask": q["ask"], "behaviour": q["behaviour"], "why": q["why"],
                           "items": q["items"], "quote": q["quote"], "readings": q["readings"],
                           "from": "reader"});
        if q["readings"].is_null() {
            q["readings"] = json!([]);
        }
        out.push(q);
    }
    let asked: BTreeSet<String> =
        out.iter().flat_map(|q| array_of(q, "items").iter().map(str_of_value)).collect();
    for i in question_items(ctx, &settled(ctx, st, tasks)) {
        let key = str_of(&i, "key");
        if asked.contains(&key) {
            continue;
        }
        out.push(json!({"ask": i["kinds"][0], "behaviour": i["sentence"], "why": null,
                        "items": [key], "quote": null, "readings": [], "from": "eval_reader"}));
    }
    // Where a question comes from before this Eval, for the person to see:
    // one left not sure at an earlier Seal, or one about a behaviour that
    // goes against a decision they made.
    let settled_now = settled(ctx, st, tasks);
    let rules_of: BTreeMap<String, Value> = question_items(ctx, &settled_now)
        .into_iter()
        .filter(|i| i["rule"].is_object())
        .map(|i| (str_of(&i, "key"), i["rule"].clone()))
        .collect();
    let report = settled_now.report;
    let carried = array_of(&ctx.brief, "carried");
    for (n, q) in out.iter_mut().enumerate() {
        q["id"] = json!(format!("q{}", n + 1));
        let items: Vec<String> = array_of(q, "items").iter().map(str_of_value).collect();
        let before = items
            .iter()
            .filter_map(|i| i.strip_prefix("c|"))
            .find_map(|id| carried.iter().find(|d| d["id"] == id));
        q["asked_before"] = match before {
            Some(d) => json!({"decision": d["id"], "seal": d["seal"], "date": d["date"],
                              "answer": d["answer"], "stale": d["stale"] == json!(true),
                              "changed": d.get("changed").cloned().unwrap_or(json!([]))}),
            None => Value::Null,
        };
        let against = array_of(&report, "against_decisions").iter().find(|a| {
            array_of(a, "windows").iter().any(|w| items.contains(&format!("w|{}", str_of_value(w))))
        });
        q["against"] = match against {
            Some(a) => json!({"decision": a["decision"], "seal": a["seal"], "date": a["date"]}),
            None => Value::Null,
        };
        q["rules"] = json!(items.iter().filter_map(|i| rules_of.get(i)).collect::<Vec<_>>());
    }
    out
}

/// What the readings settled: each requirement and unit with its result, how
/// many readings agree and the readings themselves, and the report.
pub(super) struct Settled {
    pub(super) requirements: Vec<Value>,
    pub(super) units: Vec<Value>,
    pub(super) report: Value,
}

pub(super) fn settled(ctx: &Ctx, st: &Status, tasks: &[Task]) -> Settled {
    let all = readings(st, tasks);
    let none: Vec<Reading> = Vec::new();
    let of = |item: &str| all.get(item).unwrap_or(&none);
    let mut faults: Vec<Value> = Vec::new();
    let mut cannot_settle: Vec<Value> = Vec::new();
    let mut declared: Vec<Value> = Vec::new();
    // What every reading declared, quote by quote.
    for doc in tasks.iter().filter_map(|t| st.accepted.get(&t.id)) {
        for d in array_of(doc, "declared") {
            if !declared.iter().any(|x| x["quote"] == d["quote"]) {
                declared.push(json!({"items": d["items"], "quote": d["quote"]}));
            }
        }
    }
    let mut requirements: Vec<Value> = Vec::new();
    for r in ctx.judged_requirements() {
        let id = str_of(r, "id");
        let item = format!("r|{id}");
        let rs = of(&item);
        let (result, agreed) = result_of(&item, rs);
        requirements.push(json!({"id": id, "kind": r["kind"], "text": r["text"],
                                 "done_when": r["done_when"], "result": result, "agreed": agreed,
                                 "readings": rs.iter().map(kept_reading).collect::<Vec<_>>()}));
    }
    let mut units: Vec<Value> = Vec::new();
    for w in array_of(&ctx.evidence, "windows") {
        let id = str_of(w, "id");
        let class = str_of(w, "class");
        if crate::evidence::MECHANICAL.contains(&class.as_str()) {
            units.push(json!({"id": id, "path": w["path"], "class": class,
                              "result": "mechanical", "agreed": 0, "readings": []}));
            continue;
        }
        let item = format!("w|{id}");
        let rs = of(&item);
        let (result, agreed) = result_of(&item, rs);
        units.push(json!({"id": id, "path": w["path"], "class": class, "result": result,
                          "agreed": agreed,
                          "readings": rs.iter().map(kept_reading).collect::<Vec<_>>()}));
    }
    let is_declared = |id: &str| {
        declared.iter().any(|d| array_of(d, "items").iter().any(|i| i.as_str() == Some(id)))
    };
    // The answer that decided an item: the last reading that gave its result.
    let deciding = |rs: &[Value], want: &dyn Fn(&Value) -> bool| -> Value {
        rs.iter().rev().map(|r| r["answer"].clone()).find(|a| want(a)).unwrap_or(Value::Null)
    };
    for r in &requirements {
        let (id, result) = (str_of(r, "id"), str_of(r, "result"));
        let rs = array_of(r, "readings");
        match result.as_str() {
            "not_met" if !is_declared(&id) => {
                let a = deciding(rs, &|a| a["vote"] == "not_met");
                faults.push(json!({"item": format!("r|{id}"), "agreed": r["agreed"],
                                   "readings": rs.len(),
                                   "evidence": a["citations"].as_array().cloned().unwrap_or_default(),
                                   "reason": a["reason"], "missing": a["missing"]}));
            }
            "unknown" | "unsettled" => {
                let a = deciding(rs, &|a| a["vote"] == "unknown");
                cannot_settle.push(json!({"item": format!("r|{id}"), "check": a["missing"]}));
            }
            _ => {}
        }
    }
    for u in &units {
        let (id, result) = (str_of(u, "id"), str_of(u, "result"));
        let rs = array_of(u, "readings");
        match result.as_str() {
            "unexplained" if !is_declared(&id) => {
                let a =
                    deciding(rs, &|a| a["answer"] == "unexplained" || a["answer"] == "conflicts");
                let rule =
                    if a["answer"] == "conflicts" { a["context"].clone() } else { Value::Null };
                faults.push(json!({"item": format!("w|{id}"), "agreed": u["agreed"],
                                   "readings": rs.len(),
                                   "evidence": [{"window": id, "quote": a["quote"]}],
                                   "reason": a["reason"], "rule": rule}));
            }
            "unsettled" => {
                cannot_settle.push(json!({"item": format!("w|{id}"), "check": null}));
            }
            _ => {}
        }
    }
    // What the whole reading says comes back against the person's decisions.
    let read = tasks.iter().find(|t| t.kind == "read").and_then(|t| st.accepted.get(&t.id));
    let numbered = ctx.not_wanted();
    let against: Vec<Value> = read
        .map_or(&[][..], |r| array_of(r, "decisions"))
        .iter()
        .filter(|a| a["brought_back"] == "yes")
        .filter_map(|a| {
            let (_, d) = numbered.iter().find(|(id, _)| *id == str_of(a, "id"))?;
            Some(json!({"decision": d["id"], "date": d["date"], "seal": d["seal"],
                        "behaviour": d["behaviour"], "windows": a["windows"], "reason": a["reason"]}))
        })
        .collect();
    let report = json!({"faults": faults, "declared": declared, "against_decisions": against,
                        "cannot_settle": cannot_settle, "earlier": open_before_now(ctx, read)});
    Settled { requirements, units, report }
}

/// Each thing earlier Evals left open with what the whole reading says of it
/// now; one it gave no answer for cannot be told.
pub(super) fn open_before_now(ctx: &Ctx, read: Option<&Value>) -> Vec<Value> {
    let answers = read.map_or(&[][..], |r| array_of(r, "findings"));
    ctx.open_before()
        .into_iter()
        .map(|(id, f)| {
            let answer = answers.iter().find(|a| a["id"] == id.as_str());
            let mut f = f.clone();
            f.as_object_mut().expect("a finding").remove("change");
            f["now"] = answer.map_or(json!("cant_tell"), |a| a["now"].clone());
            f["why"] = answer.map_or(Value::Null, |a| a["reason"].clone());
            f["citations"] = json!(answer.map_or(&[][..], |a| array_of(a, "citations")));
            f
        })
        .collect()
}
