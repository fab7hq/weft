//! An answer is taken: checked, and recorded or refused.

use super::*;

/// Record one submission, or a task's failure, with the answer as published.
pub(super) fn record(
    ctx: &Ctx,
    t: &Task,
    outcome: &str,
    attempt: usize,
    errors: &[Value],
    fabrications: &[Value],
    output: Option<&[u8]>,
) -> Result<Value, EvalError> {
    let artifact = match output {
        Some(bytes) => {
            let name = format!("evals/{}/tasks/{}.{attempt}", ctx.eval_id, t.id.replace('~', "."));
            let mut path = format!("{name}.json");
            if ctx.ws.rf_dir().join(&path).exists() {
                // Written before a stop that came before its event: it counts for nothing.
                path = format!("{name}.{}.json", crate::ids::random_hex(4));
            }
            store::publish(&ctx.ws, &path, bytes, "eval_task_output")?
        }
        None => Value::Null,
    };
    let data = json!({
        "eval_id": ctx.eval_id, "task_id": t.id, "kind": t.kind, "role": t.role,
        "outcome": outcome, "attempt": attempt, "errors": errors,
        "fabrications": fabrications, "artifact": artifact,
    });
    let actor = json!({"kind": "agent", "id": format!("reader:{}", t.role)});
    let ev = crate::evaluate::event("eval.task", &t.id, Some(&actor), data.clone(), vec![])?;
    store::append(&ctx.ws, &ev)?;
    Ok(data)
}

/// Check a task's answer. Accepted, it counts; refused, the reader is told
/// what to fix; refused a third time, the task is recorded failed.
pub fn submit(ws: &Workspace, task: &str) -> Result<(i32, Value), EvalError> {
    // Whether it is in yet, and recording it, are one step: a task is
    // recorded once.
    store::locked(ws, || check_and_record(ws, task, None))
}

/// `submit`, with the answer read from `file`.
pub fn submit_from(ws: &Workspace, task: &str, file: &Path) -> Result<(i32, Value), EvalError> {
    store::locked(ws, || check_and_record(ws, task, Some(file)))
}

pub(super) fn check_and_record(
    ws: &Workspace,
    task: &str,
    file: Option<&Path>,
) -> Result<(i32, Value), EvalError> {
    let Some(eval_id) = eval_of(task) else {
        return Err(ledger("eval.task_unknown", format!("{task} is not a task id")));
    };
    need(
        !crate::evaluate::voided(ws)?.contains_key(eval_id),
        "eval.voided",
        format!("{eval_id} was voided"),
    )?;
    need(
        !crate::evaluate::failed(ws)?.contains_key(eval_id),
        "eval.failed",
        format!("{eval_id} ended with nothing read"),
    )?;
    let ctx = Ctx::load(ws, eval_id)?;
    crate::review::evidence_unchanged(ws, eval_id)?;
    let st = status(&ctx)?;
    let Some(t) = plan(&ctx, &st).into_iter().find(|t| t.id == task) else {
        return Err(ledger("eval.task_unknown", format!("{task} is not a task of {eval_id} now")));
    };
    let path = match file {
        Some(f) => f.to_path_buf(),
        None => tmp(ws, eval_id).join("out").join(format!("{task}.json")),
    };
    let mut bytes = std::fs::read(&path).map_err(|_| {
        ledger("eval.no_output", format!("write your answer to {} first", path.display()))
    })?;
    // What RingFrame knows of the task it fills in itself: a reader's word for
    // its own task, host or model is not a fact.
    let given = serde_json::from_slice::<Value>(&bytes).map(|mut out| {
        if out.is_object() {
            out["schema"] = json!(TASK_SCHEMA);
            out["task_id"] = json!(task);
            out["kind"] = json!(t.kind);
            out["reader"] = json!({"role": t.role});
            as_recorded(t.kind, &ctx.key, &mut out);
        }
        out
    });
    let so_far = st.attempts.get(task).copied().unwrap_or(0);
    if st.done(task) {
        // The same answer sent again is told what it was told.
        need(
            given.as_ref().ok() == st.accepted.get(task),
            "eval.task_done",
            format!("{task} is already in"),
        )?;
        return Ok((
            0,
            json!({"task_id": task, "state": "accepted", "attempt": so_far,
                             "errors": [], "left": ATTEMPTS - so_far.min(ATTEMPTS)}),
        ));
    }
    let attempt = so_far + 1;
    let mut ch = Checker {
        ctx: &ctx,
        task: &t,
        facts: ctx.facts().iter().map(|f| (str_of(f, "id"), f.clone())).collect(),
        errors: Vec::new(),
        fabrications: Vec::new(),
    };
    let mut parsed = None;
    match given {
        Err(e) => ch.error("output", format!("not JSON: {e}")),
        Ok(out) if out.is_object() => {
            match t.kind {
                "requirements" => check_requirements(&mut ch, &out),
                "question" => check_question(&mut ch, &out),
                _ => check_read(&mut ch, &out),
            }
            bytes = store::canonical(&out);
            parsed = Some(out);
        }
        Ok(_) => ch.error("output", "the answer is one JSON object"),
    }
    let (errors, fabrications) = (ch.errors, ch.fabrications);
    let mut unjudged = Vec::new();
    let outcome = if errors.is_empty() {
        "accepted"
    } else if attempt >= ATTEMPTS {
        // The last try: what checks is kept, and only the entries that did
        // not are left unanswered, so one misquote does not lose a reading.
        match parsed.as_ref().and_then(|out| kept_part(&t, out, &errors)) {
            Some((kept, left)) => {
                bytes = store::canonical(&kept);
                unjudged = left;
                "accepted"
            }
            None => "failed",
        }
    } else {
        "refused"
    };
    let data = record(&ctx, &t, outcome, attempt, &errors, &fabrications, Some(&bytes))?;
    let code = match outcome {
        "accepted" => 0,
        "refused" => 2,
        _ => 3,
    };
    let mut reply = json!({"task_id": task, "state": outcome, "attempt": attempt,
                           "errors": data["errors"], "left": ATTEMPTS - attempt.min(ATTEMPTS)});
    if !unjudged.is_empty() {
        reply["unjudged"] = json!(unjudged);
    }
    Ok((code, reply))
}

/// A reader's list as the record names its keys: a requirement by the thread
/// it is of, a question's kind as `ask`.
pub(super) fn as_recorded(kind: &str, thread: &str, out: &mut Value) {
    let list = match kind {
        "requirements" => "requirements",
        "question" => "questions",
        _ => return,
    };
    let entries = out[list].as_array_mut().into_iter().flatten();
    for entry in entries.filter_map(Value::as_object_mut) {
        if kind == "requirements" {
            entry.insert("ask".into(), json!(thread));
        } else if let Some(kind) = entry.remove("kind") {
            entry.insert("ask".into(), kind);
        }
    }
}

/// An answer without the entries its errors name, and the items left
/// unanswered. None when an error is not about one entry (the answer's
/// shape) or nothing is left.
pub(super) fn kept_part(t: &Task, out: &Value, errors: &[Value]) -> Option<(Value, Vec<String>)> {
    // A list in part is not what was asked: the Eval keeps RingFrame's.
    if t.kind == "requirements" {
        return None;
    }
    if t.kind == "question" {
        // The questions that checked; their items are asked, and the rest are
        // asked in the Eval reader's own sentences.
        let index =
            |at: &str| at.strip_prefix("questions[")?.split(']').next()?.parse::<usize>().ok();
        let bad: BTreeSet<usize> = errors.iter().filter_map(|e| index(&str_of(e, "at"))).collect();
        let kept: Vec<Value> = array_of(out, "questions")
            .iter()
            .enumerate()
            .filter(|(i, _)| !bad.contains(i))
            .map(|(_, q)| q.clone())
            .collect();
        let asked: BTreeSet<String> =
            kept.iter().flat_map(|q| array_of(q, "items").iter().map(str_of_value)).collect();
        let left: Vec<String> = t.items.iter().filter(|i| !asked.contains(*i)).cloned().collect();
        let mut doc = out.clone();
        doc["questions"] = json!(kept);
        doc["unjudged"] = json!(left);
        return Some((doc, left));
    }
    let index = |at: &str, name: &str| {
        at.strip_prefix(name)?.strip_prefix('[')?.split(']').next()?.parse::<usize>().ok()
    };
    let mut drop: BTreeMap<&str, BTreeSet<usize>> = BTreeMap::new();
    let lists = ["requirements", "windows", "declared", "decisions", "findings"];
    for e in errors {
        let at = str_of(e, "at");
        let hit = lists.iter().find_map(|l| index(&at, l).map(|i| (*l, i)));
        match hit {
            Some((l, i)) => {
                drop.entry(l).or_default().insert(i);
            }
            None => {
                // An entry named by its id (a templated text), or a missing one.
                let by_id = ["requirements", "windows"].iter().find_map(|l| {
                    array_of(out, l).iter().position(|v| str_of(v, "id") == at).map(|i| (*l, i))
                });
                match by_id {
                    Some((l, i)) => {
                        drop.entry(l).or_default().insert(i);
                    }
                    None if lists.contains(&at.as_str()) => {}
                    None => return None,
                }
            }
        }
    }
    let mut doc = out.clone();
    let mut kept_items: BTreeSet<String> = BTreeSet::new();
    for l in lists {
        let kept: Vec<Value> = array_of(out, l)
            .iter()
            .enumerate()
            .filter(|(i, _)| !drop.get(l).is_some_and(|d| d.contains(i)))
            .map(|(_, v)| v.clone())
            .collect();
        let q = match l {
            "windows" => "w",
            "requirements" => "r",
            _ => "",
        };
        if !q.is_empty() {
            kept_items.extend(kept.iter().map(|v| format!("{q}|{}", str_of(v, "id"))));
        }
        doc[l] = json!(kept);
    }
    if kept_items.is_empty() {
        return None;
    }
    let left: Vec<String> = t.items.iter().filter(|i| !kept_items.contains(*i)).cloned().collect();
    doc["unjudged"] = json!(left);
    Some((doc, left))
}
