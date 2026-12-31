//! Handing a task out, back and in, and what a reader looked up.

use super::*;

pub(super) fn state_path(ws: &Workspace, eval_id: &str) -> PathBuf {
    tmp(ws, eval_id).join("state.json")
}

pub(super) fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

pub(super) fn write(path: &Path, bytes: &[u8]) -> Result<(), EvalError> {
    if let Some(p) = path.parent() {
        std::fs::create_dir_all(p)?;
    }
    std::fs::write(path, bytes)?;
    Ok(())
}

/// The task file: RingFrame's own record of what it handed out.
pub(super) fn task_file(ctx: &Ctx, t: &Task) -> Value {
    let dir = tmp(&ctx.ws, &ctx.eval_id);
    let mut v = json!({
        "task_id": t.id, "eval_id": ctx.eval_id, "kind": t.kind, "role": t.role,
        "items": t.items,
        "output": dir.join("out").join(format!("{}.json", t.id)).to_string_lossy(),
    });
    if let Some(effort) = agent(&ctx.brief, t.role)["effort"].as_str() {
        v["effort"] = json!(effort);
    }
    if t.kind == "requirements" {
        let said: Vec<&str> = ctx.said.iter().map(|m| m.text.as_str()).collect();
        v["asks"] = json!([{"id": ctx.key, "text": said[0], "later": said[1..]}]);
    }
    v
}

/// One task for a reader, of `role` when given: `running` with
/// the task, its brief and where its answer goes; `waiting` while every
/// ready task of the role is out, or none is ready yet; `done` once every task is in. A task out past its time goes out
/// once more, to a fresh session, then fails.
pub fn take(ws: &Workspace, eval_id: &str, role: Option<&str>) -> Result<Value, EvalError> {
    take_for(ws, eval_id, role, None, &[])
}

/// `take`, for a session of the harness `host`, which the record names as
/// the reader's, that has read `read` (items, as each task's `reads` names
/// them): only a task that reads none of them, so a second reading never
/// comes from the session that gave the first.
pub fn take_for(
    ws: &Workspace,
    eval_id: &str,
    role: Option<&str>,
    host: Option<&str>,
    read: &[String],
) -> Result<Value, EvalError> {
    if let Some(r) = role {
        need(ROLES.contains(&r), "eval.role", format!("{r} is not a role: {}", ROLES.join(", ")))?;
    }
    // Its state and the ledger are read, changed and written as one: two
    // readers at once would be handed one task, or settle twice.
    store::locked(ws, || hand_out(ws, eval_id, role, host, read))
}

pub(super) fn hand_out(
    ws: &Workspace,
    eval_id: &str,
    role: Option<&str>,
    host: Option<&str>,
    read: &[String],
) -> Result<Value, EvalError> {
    if let Some(record) = crate::evaluate::load_record(ws, eval_id)? {
        note_closed(ws, eval_id, &record)?;
        return Ok(json!({"state": "done", "eval_id": eval_id, "report": report_counts(&record)}));
    }
    need(
        !crate::evaluate::voided(ws)?.contains_key(eval_id),
        "eval.voided",
        format!("{eval_id} was voided"),
    )?;
    if let Some(data) = crate::evaluate::failed(ws)?.get(eval_id) {
        return Ok(json!({"state": "failed", "eval_id": eval_id, "why": data["why"]}));
    }
    let ctx = Ctx::load(ws, eval_id)?;
    crate::review::evidence_unchanged(ws, eval_id)?;
    let state_file = state_path(ws, eval_id);
    let mut st = status(&ctx)?;
    let mut state = read_json(&state_file).unwrap_or_else(|| json!({"handed": {}}));
    let now = now_secs();
    let is_out = |id: &str, state: &Value| {
        let last = state["handed"][id].as_array().and_then(|h| h.last()).and_then(Value::as_i64);
        last.is_some_and(|l| now - l <= TIMEOUT_SECS)
    };
    // A task out past its time goes out once more, then is recorded failed.
    for t in &plan(&ctx, &st) {
        if st.done(&t.id) {
            continue;
        }
        let handed = state["handed"][&t.id].as_array().map_or(0, Vec::len);
        if handed >= 2 && !is_out(&t.id, &state) {
            record(&ctx, t, "failed", 0, &[json!("not submitted in time, twice")], &[], None)?;
            st.failed.insert(t.id.clone());
        }
    }
    let tasks = plan(&ctx, &st);
    let open: Vec<&Task> = tasks.iter().filter(|t| !st.done(&t.id)).collect();
    if open.is_empty() && !any_read(&st, &tasks) {
        let data = fail(&ctx, &st, &tasks)?;
        return Ok(json!({"state": "failed", "eval_id": eval_id, "why": data["why"]}));
    }
    if open.is_empty() {
        let record = close(&ctx, &st, &tasks)?;
        return Ok(json!({"state": "done", "eval_id": eval_id, "report": report_counts(&record)}));
    }
    let unread = |t: &Task| t.reads().iter().all(|i| !read.contains(i));
    let Some(t) = open
        .iter()
        .find(|t| !is_out(&t.id, &state) && role.is_none_or(|r| t.role == r) && unread(t))
    else {
        return Ok(json!({"state": "waiting", "remaining": open.len()}));
    };
    let dir = tmp(ws, eval_id);
    // Where readers write: made here, since not every harness's write tool
    // makes the folders a path needs.
    std::fs::create_dir_all(dir.join("out"))?;
    std::fs::create_dir_all(dir.join("tasks/scratch"))?;
    let file = task_file(&ctx, t);
    let mut bytes = serde_json::to_vec_pretty(&file).unwrap_or_default();
    bytes.push(b'\n');
    let brief_path = dir.join(format!("tasks/{}.brief.md", t.id));
    write(&dir.join(format!("tasks/{}.json", t.id)), &bytes)?;
    let earlier = if t.kind == "reread" { readings(&st, &tasks) } else { BTreeMap::new() };
    let text = brief(&ctx, t, &file, &deny_of(&ctx.brief), &earlier);
    if t.kind == "read" {
        state["size"] = json!({"lines": text.lines().count(), "bytes": text.len()});
    }
    write(&brief_path, text.as_bytes())?;
    let slot = &mut state["handed"][&t.id];
    if !slot.is_array() {
        *slot = json!([]);
    }
    slot.as_array_mut().expect("an array").push(json!(now));
    if let Some(h) = host {
        state["hosts"][&t.id] = json!(h);
    }
    write(&state_file, &store::canonical(&state))?;
    let answer = dir.join("out").join(format!("{}.json", t.id));
    let mut task = json!({
        "task_id": t.id, "kind": t.kind, "role": t.role,
        "prompt": format!("Eval task {}: read {}; answer with ringframe --workspace {} eval submit \
                           --task {} --file {}.", t.id, brief_path.display(),
                          ctx.ws.root.display(), t.id, answer.display()),
        "brief": brief_path.to_string_lossy(),
        "answer": answer.to_string_lossy(),
        "reads": t.reads(),
    });
    for k in ["harness", "model", "effort"] {
        if let Some(v) = agent(&ctx.brief, t.role).get(k) {
            task[k] = v.clone();
        }
    }
    Ok(json!({"state": "running", "task": task, "remaining": open.len()}))
}

/// A task whose reader waited for the person: its time starts again, so the
/// wait is not counted against it.
pub fn keep_out(ws: &Workspace, task: &str) -> Result<(), EvalError> {
    let Some(eval_id) = eval_of(task) else {
        return Err(ledger("eval.task_unknown", format!("{task} is not a task id")));
    };
    store::locked(ws, || {
        let path = state_path(ws, eval_id);
        let Some(mut state) = read_json(&path) else { return Ok(()) };
        if let Some(last) = state["handed"][task].as_array_mut().and_then(|h| h.last_mut()) {
            *last = json!(now_secs());
            write(&path, &store::canonical(&state))?;
        }
        Ok(())
    })
}

/// A task whose reader's session ended without its answer: no longer out, so
/// the next `take` hands it out again, or, handed out twice already, records
/// it failed.
pub fn hand_back(ws: &Workspace, task: &str) -> Result<(), EvalError> {
    let Some(eval_id) = eval_of(task) else {
        return Err(ledger("eval.task_unknown", format!("{task} is not a task id")));
    };
    store::locked(ws, || {
        let path = state_path(ws, eval_id);
        let mut state = read_json(&path).unwrap_or_else(|| json!({"handed": {}}));
        if let Some(last) = state["handed"][task].as_array_mut().and_then(|h| h.last_mut()) {
            *last = json!(now_secs() - TIMEOUT_SECS - 1);
            write(&path, &store::canonical(&state))?;
        }
        Ok(())
    })
}

/// Every task of an Eval out to a reader, handed back: the sessions they
/// went to are gone, as when the program that ran them started again.
/// Returns them.
pub fn hand_back_out(ws: &Workspace, eval_id: &str) -> Result<Vec<String>, EvalError> {
    store::locked(ws, || {
        let path = state_path(ws, eval_id);
        let Some(mut state) = read_json(&path) else { return Ok(Vec::new()) };
        let done: BTreeSet<String> = outcomes(ws, eval_id)?
            .iter()
            .filter(|e| matches!(e["data"]["outcome"].as_str(), Some("accepted" | "failed")))
            .map(|e| str_of(&e["data"], "task_id"))
            .collect();
        let now = now_secs();
        let mut back = Vec::new();
        for (task, handed) in state["handed"].as_object_mut().into_iter().flatten() {
            let Some(last) = handed.as_array_mut().and_then(|h| h.last_mut()) else { continue };
            if last.as_i64().is_some_and(|l| now - l <= TIMEOUT_SECS) && !done.contains(task) {
                *last = json!(now - TIMEOUT_SECS - 1);
                back.push(task.clone());
            }
        }
        if !back.is_empty() {
            write(&path, &store::canonical(&state))?;
        }
        Ok(back)
    })
}

/// Whether a task's answer is in: accepted, or recorded failed.
pub fn is_in(ws: &Workspace, task: &str) -> Result<bool, EvalError> {
    let Some(eval_id) = eval_of(task) else {
        return Err(ledger("eval.task_unknown", format!("{task} is not a task id")));
    };
    Ok(outcomes(ws, eval_id)?.iter().any(|e| {
        e["data"]["task_id"] == task
            && matches!(e["data"]["outcome"].as_str(), Some("accepted" | "failed"))
    }))
}

/// A window read on behalf of a task. A whole reading is handed every unit,
/// so reads are logged and kept for what they show, not to check a citation.
pub fn log_read(ws: &Workspace, task: &str, window: &str) -> Result<(), EvalError> {
    let Some(eval_id) = eval_of(task) else {
        return Err(ledger("eval.task_unknown", format!("{task} is not a task id")));
    };
    use std::io::Write;
    let path = tmp(ws, eval_id).join("reads.jsonl");
    if let Some(p) = path.parent() {
        std::fs::create_dir_all(p)?;
    }
    let mut f = std::fs::OpenOptions::new().create(true).append(true).open(&path)?;
    // One write per line, so reads logged at once never tear a line.
    f.write_all(format!("{}\n", json!({"task": task, "window": window})).as_bytes())?;
    Ok(())
}
