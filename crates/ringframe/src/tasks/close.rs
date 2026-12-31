//! The Eval ends: its record, and the report made of it.

use super::*;

/// The report as counts, for an event or a Seal: the faults, what cannot be
/// settled, what the agent declared, and what goes against a decision.
pub fn report_counts(record: &Value) -> Value {
    let r = &record["report"];
    if !r.is_object() {
        return Value::Null;
    }
    let mut counts = json!({
        "faults": array_of(r, "faults").len(),
        "cannot_settle": array_of(r, "cannot_settle").len(),
        "declared": array_of(r, "declared").len(),
        "against_decisions": array_of(r, "against_decisions").len(),
        "checks_removed": tests_that_lost(array_of(record, "test_integrity")).len(),
    });
    if let Some(earlier) = r["earlier"].as_array() {
        counts["earlier_open"] = json!(earlier.iter().filter(|f| f["now"] != "settled").count());
    }
    counts
}

/// The test files a change took a test or a check out of, in order.
pub(super) fn tests_that_lost(integrity: &[Value]) -> Vec<String> {
    let mut paths: Vec<String> = Vec::new();
    for f in integrity {
        let path = str_of(f, "path");
        if !paths.contains(&path) {
            paths.push(path);
        }
    }
    paths
}

/// How much the whole reading was given to read, once it was handed out:
/// `{"lines", "bytes"}`.
pub(super) fn size_of(ctx: &Ctx) -> Value {
    read_json(&state_path(&ctx.ws, &ctx.eval_id)).unwrap_or_default()["size"].clone()
}

/// End an Eval no reading came in for: it found nothing and asks nothing, and
/// the next one starts where this one did. `why` is `refused` when a reader
/// answered and no answer checked, else `no_answer`.
pub(super) fn fail(ctx: &Ctx, st: &Status, tasks: &[Task]) -> Result<Value, EvalError> {
    let answered = readings_of(tasks).any(|t| st.attempts.contains_key(&t.id));
    let state = read_json(&state_path(&ctx.ws, &ctx.eval_id)).unwrap_or_default();
    let reader = agent(&ctx.brief, "read");
    let host = readings_of(tasks).filter_map(|t| state["hosts"][&t.id].as_str()).last();
    let host = host.or_else(|| reader["harness"].as_str());
    let data = json!({
        "basis": crate::evaluate::basis_of(&ctx.brief),
        "why": if answered { "refused" } else { "no_answer" },
        "size": size_of(ctx),
        "reader": {"host": host, "model": reader["model"], "effort": reader["effort"]},
    });
    let actor = json!({"kind": "policy", "id": "ringframe"});
    let failed =
        crate::evaluate::event("eval.failed", &ctx.eval_id, Some(&actor), data.clone(), vec![])?;
    store::append(&ctx.ws, &failed)?;
    crate::evaluate::closed(&ctx.ws, &ctx.eval_id);
    Ok(data)
}

/// End an Eval whose readings are in: its record and its report are written,
/// and the ledger says so.
pub(super) fn close(ctx: &Ctx, st: &Status, tasks: &[Task]) -> Result<Value, EvalError> {
    let eval_id = &ctx.eval_id;
    let Settled { requirements, units, mut report } = settled(ctx, st, tasks);
    report["rule_changed"] = json!(rule_changed(ctx));
    let questions = questions_of(ctx, st, tasks);
    let kept = Kept::of(ctx)?;
    let limitations = limitations(ctx, st, tasks, &kept);
    let mut basis = crate::evaluate::basis_of(&ctx.brief);
    basis["anchor"] = ctx.brief["anchor"].clone();
    let record = json!({
        "schema": UNIT_RECORD_SCHEMA,
        "eval_id": eval_id, "time": sessions::now(),
        "basis": basis, "subject": ctx.brief["subject"],
        "unit": crate::unit::scope(&ctx.brief["unit"]),
        "brief": {"path": format!("evals/{eval_id}/brief.json")},
        "requirements": requirements, "units": units, "report": report,
        "questions_status": if questions.is_empty() { "none" } else { "asked" },
        "questions": questions,
        "readers": readers(ctx, st, tasks), "size": kept.size,
        "findings": array_of(&ctx.changes, "findings"),
        "fabrications": kept.fabrications, "templated": kept.templated,
        "failed_tasks": st.failed.iter().collect::<Vec<_>>(),
        "test_integrity": ctx.evidence["test_integrity"],
        "repos": ctx.evidence["repos"], "documents": array_of(&ctx.evidence, "documents").iter()
            .map(|d| json!({"id": d["id"], "path": d["path"], "sha256": d["sha256"]})).collect::<Vec<_>>(),
        "limitations": limitations,
    });
    let mut bytes = store::canonical(&record);
    bytes.push(b'\n');
    store::publish(&ctx.ws, &format!("evals/{eval_id}/record.json"), &bytes, "eval_record")?;
    note_closed(&ctx.ws, eval_id, &record)?;
    Ok(record)
}

/// What RingFrame kept of the Eval beside the answers that count.
struct Kept {
    /// How much each whole reading had to read.
    size: Value,
    /// The citations that are not in their source, of every answer.
    fabrications: Vec<Value>,
    /// How many texts were given to two entries.
    templated: usize,
}

impl Kept {
    /// Read from the files of the Eval and its events.
    fn of(ctx: &Ctx) -> Result<Kept, EvalError> {
        let events = outcomes(&ctx.ws, &ctx.eval_id)?;
        let templated = events
            .iter()
            .flat_map(|e| array_of(&e["data"], "errors"))
            .filter(|e| str_of(e, "error").starts_with("eval.templated"))
            .count();
        Ok(Kept {
            size: size_of(ctx),
            fabrications: events
                .iter()
                .flat_map(|e| array_of(&e["data"], "fabrications").to_vec())
                .collect(),
            templated,
        })
    }
}

/// What the report cannot say, a sentence each: what the Eval opened with,
/// what gave no answer that counts, and what was not read.
fn limitations(ctx: &Ctx, st: &Status, tasks: &[Task], kept: &Kept) -> Vec<String> {
    let mut out: Vec<String> =
        array_of(&ctx.brief, "limitations").iter().map(str_of_value).collect();
    for (id, answer) in &st.accepted {
        let left = array_of(answer, "unjudged");
        if !left.is_empty() {
            out.push(format!(
                "{id}: kept without {} of its answers, whose checks failed on the last try",
                left.len()
            ));
        }
    }
    let lost = readings_of(tasks).filter(|t| st.failed.contains(&t.id)).count();
    if lost > 0 {
        let lines = kept.size["lines"].as_u64();
        out.push(format!(
            "{lost} of the readings gave no answer that checked; each had {} lines to read",
            lines.map_or("an unknown number of".to_string(), |n| n.to_string())
        ));
    }
    let not_judgeable: Vec<String> = ctx
        .requirements()
        .iter()
        .filter(|r| matches!(r["kind"].as_str(), Some("process" | "scope")))
        .map(|r| format!("{} ({})", str_of(r, "text"), str_of(r, "kind")))
        .collect();
    if !not_judgeable.is_empty() {
        out.push(format!(
            "not judgeable from the change, so not read: {}",
            not_judgeable.join("; ")
        ));
    }
    if !kept.fabrications.is_empty() {
        out.push(format!(
            "{} citations did not match their source and were not counted",
            kept.fabrications.len()
        ));
    }
    out.push(
        "the report is what the reader the person picked observed; how sure it is is how many of its \
         readings agree, and nothing here is certain"
            .to_string(),
    );
    if !crate::unit::changed_since(&ctx.ws, &ctx.brief["unit"]).is_empty() {
        out.push("subject.changed: the subject changed between open and close".into());
    }
    out
}

/// Who read, from what RingFrame knows: the harness each task was handed out
/// to, and the reader its role was opened with.
fn readers(ctx: &Ctx, st: &Status, tasks: &[Task]) -> Vec<Value> {
    let state = read_json(&state_path(&ctx.ws, &ctx.eval_id)).unwrap_or_default();
    let mut readers: Vec<Value> = Vec::new();
    for t in tasks.iter().filter(|t| st.accepted.contains_key(&t.id)) {
        let a = agent(&ctx.brief, t.role);
        let host = state["hosts"][&t.id].as_str().or_else(|| a["harness"].as_str());
        let reader =
            json!({"role": t.role, "host": host, "model": a["model"], "effort": a["effort"]});
        if !readers.contains(&reader) {
            readers.push(reader);
        }
    }
    readers
}

/// The ledger says the Eval is complete, with its record and its report: what
/// a stop left out after the record was written is added.
pub(super) fn note_closed(ws: &Workspace, eval_id: &str, record: &Value) -> Result<(), EvalError> {
    let ends = ["eval.completed", "eval.voided", "eval.failed"];
    let noted = |e: &Value| e["id"] == eval_id && ends.iter().any(|t| e["type"] == *t);
    if store::events(ws)?.iter().any(noted) {
        return Ok(());
    }
    let kept = |name: &str, role: &str| {
        let path = format!("evals/{eval_id}/{name}");
        crate::digest::artifact_ref(role, &path, &ws.rf_dir().join(&path))
    };
    let eval_md = match kept("eval.md", "eval_md") {
        Ok(kept) => kept,
        Err(_) => store::publish(
            ws,
            &format!("evals/{eval_id}/eval.md"),
            render(record).as_bytes(),
            "eval_md",
        )?,
    };
    let data = json!({
        "basis": record["basis"], "subject": record["subject"],
        "report": report_counts(record),
        "artifact": kept("record.json", "eval_record").map_err(store::LedgerError::from)?,
        "eval_md": eval_md, "fabrications": array_of(record, "fabrications").len(),
        "limitations": record["limitations"],
    });
    let actor = json!({"kind": "policy", "id": "ringframe"});
    let event = crate::evaluate::event("eval.completed", eval_id, Some(&actor), data, vec![])?;
    store::append(ws, &event)?;
    crate::evaluate::closed(ws, eval_id);
    Ok(())
}

/// Changes an earlier Eval of the same unit of work explained by a rule whose
/// file has changed as of this Eval's start: an observation, which nothing
/// acts on.
pub(super) fn rule_changed(ctx: &Ctx) -> Vec<Value> {
    let ws = &ctx.ws;
    let Ok(anchor) = crate::evaluate::commit_of(&ws.root, &str_of(&ctx.brief["anchor"], "ref"))
    else {
        return Vec::new();
    };
    let mut out: Vec<Value> = Vec::new();
    for r in crate::evaluate::list_records(ws).unwrap_or_default() {
        let same_unit = r["basis"]["unit"] == ctx.key.as_str();
        if r["state"] != "completed" || !same_unit || r["eval_id"] == json!(ctx.eval_id) {
            continue;
        }
        let Ok(Some(rec)) = crate::evaluate::load_record(ws, &str_of(&r, "eval_id")) else {
            continue;
        };
        for u in array_of(&rec, "units").iter().filter(|u| u["result"] == "explained") {
            let cited = array_of(u, "readings").iter().find_map(|x| {
                let c = x["answer"]["context"].as_object()?;
                Some((
                    c.get("source")?.as_str()?.to_string(),
                    c.get("quote").and_then(Value::as_str).unwrap_or_default().to_string(),
                    str_of(&x["answer"], "reason"),
                ))
            });
            let Some((source, quote, reason)) = cited else { continue };
            let Some(pin) = crate::knowledge::pin_source(ws, &ctx.changes, &source) else {
                continue;
            };
            let root = crate::knowledge::repo_root(ws, &str_of(&pin, "repo"));
            if crate::knowledge::state(&root, &pin, &anchor)["stale"] != true {
                continue;
            }
            if !out.iter().any(|o| o["path"] == u["path"] && o["source"] == json!(source)) {
                out.push(json!({"eval_id": rec["eval_id"], "date": r["opened_at"],
                                "unit": u["id"], "path": u["path"],
                                "reason": crate::knowledge::scrub(&reason),
                                "source": source, "quote": crate::knowledge::scrub(&quote)}));
            }
        }
    }
    out
}

/// What an item is, in words: a requirement's text, a unit's path.
pub(crate) fn item_words(r: &Value, item: &str) -> String {
    let (q, id) = item.split_once('|').unwrap_or(("", item));
    if q == "r" {
        array_of(r, "requirements")
            .iter()
            .find(|x| x["id"] == id)
            .map(|x| format!("{id}: {}", str_of(x, "text")))
            .unwrap_or_else(|| id.to_string())
    } else {
        array_of(r, "units")
            .iter()
            .find(|x| x["id"] == id)
            .map(|x| format!("{} {id}", str_of(x, "path")))
            .unwrap_or_else(|| id.to_string())
    }
}

/// The report, from the record alone: how many faults to expect, then the
/// faults found, what the agent declared, what cannot be settled, and what the
/// readings could not be trusted on. It says what was observed; it never says
/// the work is done.
pub fn render(r: &Value) -> String {
    let rep = &r["report"];
    let faults = array_of(rep, "faults");
    let mut out = format!(
        "# Eval {}\n\n{} faults found, {} that cannot be settled.\n",
        str_of(r, "eval_id"),
        faults.len(),
        array_of(rep, "cannot_settle").len(),
    );
    section(&mut out, "Faults", faults, |f| fault_line(r, f));
    section(&mut out, "What the agent declared", array_of(rep, "declared"), |d| {
        let items: Vec<String> = array_of(d, "items").iter().map(str_of_value).collect();
        format!("{}: \"{}\"", items.join(", "), str_of(d, "quote"))
    });
    let broken = faults.iter().filter(|f| f["rule"].is_object());
    section(&mut out, "Rules broken", broken, |f| {
        let rule = &f["rule"];
        format!(
            "{}: {} (\"{}\")",
            str_of(rule, "source"),
            str_of(f, "reason"),
            str_of(rule, "quote")
        )
    });
    let changed = array_of(rep, "rule_changed");
    section(&mut out, "Explained by a rule that changed", changed, |c| {
        format!(
            "{} (Eval {}): `{}` has changed since (\"{}\")",
            str_of(c, "path"),
            str_of(c, "eval_id"),
            str_of(c, "source"),
            str_of(c, "quote")
        )
    });
    section(&mut out, "Against your decisions", array_of(rep, "against_decisions"), |a| {
        format!(
            "goes against your decision of {} (Seal {}): {}",
            str_of(a, "date"),
            str_of(a, "seal"),
            str_of(a, "behaviour")
        )
    });
    section(&mut out, "Cannot be settled", array_of(rep, "cannot_settle"), |c| {
        let check = c["check"].as_str().map(|k| format!(": {k}")).unwrap_or_default();
        format!("{}{check}", item_words(r, &str_of(c, "item")))
    });
    section(&mut out, "From earlier Evals", array_of(rep, "earlier"), earlier_line);
    section(&mut out, "Fabricated citations", array_of(r, "fabrications"), |f| {
        format!(
            "{} at {}: cited {}, which does not hold that text.",
            str_of(f, "task_id"),
            str_of(f, "at"),
            f["citation"]
        )
    });
    section(&mut out, "Tests taken away", array_of(r, "test_integrity"), |f| {
        format!("{} {}:{} {}", str_of(f, "kind"), str_of(f, "path"), f["line"], str_of(f, "text"))
    });
    let failed = array_of(r, "failed_tasks");
    if !failed.is_empty() {
        out.push_str(&format!(
            "\nFailed tasks: {}\n",
            failed.iter().map(str_of_value).collect::<Vec<_>>().join(", ")
        ));
    }
    out.push_str("\n## Limitations\n\n");
    for l in array_of(r, "limitations") {
        out.push_str(&format!("- {}\n", str_of_value(l)));
    }
    out
}

/// A section of the report, a line for each of its entries; nothing when it
/// has none.
fn section<'a>(
    out: &mut String,
    title: &str,
    entries: impl IntoIterator<Item = &'a Value>,
    line: impl Fn(&Value) -> String,
) {
    let lines: String = entries.into_iter().map(|e| format!("- {}\n", line(e))).collect();
    if !lines.is_empty() {
        out.push_str(&format!("\n## {title}\n\n{lines}"));
    }
}

/// A fault, how many readings agree on it, and the lines that show it.
fn fault_line(r: &Value, f: &Value) -> String {
    let mut line = format!(
        "{} ({} of {} readings agree): {}",
        item_words(r, &str_of(f, "item")),
        f["agreed"],
        f["readings"],
        str_of(f, "reason")
    );
    for e in array_of(f, "evidence") {
        line.push_str(&format!("\n  - {}: `{}`", str_of(e, "window"), str_of(e, "quote")));
    }
    line
}

/// What an earlier Eval left open, and where it stands now.
fn earlier_line(f: &Value) -> String {
    let now = match f["now"].as_str() {
        Some("settled") => "settled",
        Some("still_open") => "still open",
        _ => "can't tell",
    };
    let why = f["why"].as_str().map(|w| format!(": {w}")).unwrap_or_default();
    format!("{now}: {} (Eval {}){why}", str_of(f, "text"), str_of(f, "eval_id"))
}
