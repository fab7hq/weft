//! Finding a window by its words.

use super::*;

/// At most 20 lines, over every window and every named document part, that
/// contain `text` (case aside).
pub fn grep(ws: &Workspace, eval_id: &str, text: &str) -> Result<Vec<String>, EvalError> {
    if text.trim().chars().count() < 3 {
        return Err(ledger("eval.grep_short", "search for three characters or more"));
    }
    let doc = read_windows(ws, eval_id)?;
    let mut out = Vec::new();
    for (id, body) in doc["windows"].as_object().into_iter().flatten() {
        out.extend(grep_window(id, body.as_str().unwrap_or_default(), text));
        if out.len() >= 20 {
            out.truncate(20);
            return Ok(out);
        }
    }
    let evidence = ws.rf_dir().join(format!("evals/{eval_id}/evidence.json"));
    if let Ok(bytes) = std::fs::read(evidence) {
        let ev: Value = serde_json::from_slice(&bytes).unwrap_or_default();
        let needle = text.to_lowercase();
        for d in ev["documents"].as_array().into_iter().flatten() {
            for p in d["parts"].as_array().into_iter().flatten() {
                let first = p["line"].as_u64().unwrap_or(1);
                for (n, line) in p["text"].as_str().unwrap_or_default().lines().enumerate() {
                    if line.to_lowercase().contains(&needle) {
                        out.push(format!(
                            "{} {}:{} {}",
                            str_of(d, "id"),
                            str_of(d, "path"),
                            first + n as u64,
                            line.trim()
                        ));
                        if out.len() >= 20 {
                            return Ok(out);
                        }
                    }
                }
            }
        }
    }
    Ok(out)
}

/// The keys an obligation names: identifiers of five or more characters and
/// paths inside backticks.
pub fn keys(texts: &[&str]) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for text in texts {
        for (i, quoted) in text.split('`').enumerate() {
            if i % 2 == 0 {
                continue;
            }
            let q = quoted.trim();
            if q.contains('/') || q.contains('.') && q.len() > 4 {
                let path = q.split(':').next().unwrap_or(q);
                if path.len() >= 5 {
                    out.insert(path.to_string());
                }
            }
            let mut word = String::new();
            for c in q.chars().chain([' ']) {
                if c.is_alphanumeric() || c == '_' {
                    word.push(c);
                } else {
                    let starts = word.chars().next().is_some_and(|c| c.is_alphabetic() || c == '_');
                    if word.chars().count() >= 5 && starts {
                        out.insert(std::mem::take(&mut word));
                    }
                    word.clear();
                }
            }
        }
    }
    out
}

/// For each obligation, the windows that name its rare keys, best first, up to
/// the budget; and the windows no obligation claimed.
pub fn retrieve(
    obligations: &[(String, BTreeSet<String>)],
    windows: &[Window],
) -> (BTreeMap<String, Value>, Vec<String>) {
    let items: Vec<Item> = windows
        .iter()
        .filter(|w| !MECHANICAL.contains(&w.class.as_str()))
        .map(|w| Item { id: w.id.clone(), path: w.path.clone(), text: w.text.clone() })
        .collect();
    retrieve_items(obligations, &items, BUDGET)
}

/// A window as retrieval sees it.
pub struct Item {
    pub id: String,
    pub path: String,
    pub text: String,
}

/// `retrieve` over windows already read back from `windows.json`.
pub fn retrieve_items(
    obligations: &[(String, BTreeSet<String>)],
    items: &[Item],
    budget: usize,
) -> (BTreeMap<String, Value>, Vec<String>) {
    let read: Vec<&Item> = items.iter().collect();
    let limit = ((read.len() as f64) * RARE_SHARE).ceil().max(1.0) as usize;
    let hits = |key: &str| -> Vec<usize> {
        read.iter()
            .enumerate()
            .filter(|(_, w)| w.text.contains(key) || w.path.ends_with(key))
            .map(|(i, _)| i)
            .collect()
    };
    let mut cache: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    let mut sets = BTreeMap::new();
    let mut claimed: BTreeSet<usize> = BTreeSet::new();
    for (id, ks) in obligations {
        let mut score: BTreeMap<usize, usize> = BTreeMap::new();
        for k in ks {
            let h = cache.entry(k.clone()).or_insert_with(|| hits(k));
            if h.is_empty() || h.len() > limit {
                continue;
            }
            for &i in h.iter() {
                *score.entry(i).or_default() += 1;
            }
        }
        let mut ranked: Vec<(usize, usize)> = score.into_iter().collect();
        ranked.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        let mut chosen = Vec::new();
        let mut bytes = 0;
        for (i, _) in ranked {
            let w = read[i];
            if bytes + w.text.len() > budget {
                continue;
            }
            bytes += w.text.len();
            chosen.push(w.id.clone());
            claimed.insert(i);
        }
        sets.insert(id.clone(), json!({"windows": chosen, "bytes": bytes}));
    }
    let unclaimed = read
        .iter()
        .enumerate()
        .filter(|(i, _)| !claimed.contains(i))
        .map(|(_, w)| w.id.clone())
        .collect();
    (sets, unclaimed)
}

pub fn window_index(w: &Window) -> Value {
    let mut v = json!({"id": w.id, "repo": w.repo, "path": w.path, "class": w.class,
                       "changed": w.changed, "bytes": w.text.len(), "old": w.old, "new": w.new});
    if w.cut {
        v["cut"] = json!(true);
    }
    v
}

/// The lines of a window that contain `needle` (case aside), with the line
/// number on the side each is on.
pub fn grep_window(id: &str, text: &str, needle: &str) -> Vec<String> {
    let needle = needle.to_lowercase();
    let mut out = Vec::new();
    let mut path = String::new();
    let (mut old, mut new) = (0u32, 0u32);
    for line in text.lines() {
        if let Some(p) = line.strip_prefix("--- ") {
            path = p.to_string();
            continue;
        }
        if line.starts_with("@@ ") {
            (old, new) = hunk_starts(line);
            continue;
        }
        let (tag, body) = line.split_at(line.len().min(1));
        let at = if tag == "-" { old } else { new };
        if body.to_lowercase().contains(&needle) {
            out.push(format!("{id} {path}:{at} {tag}{body}"));
        }
        match tag {
            "-" => old += 1,
            "+" => new += 1,
            " " => {
                old += 1;
                new += 1;
            }
            _ => {}
        }
    }
    out
}
