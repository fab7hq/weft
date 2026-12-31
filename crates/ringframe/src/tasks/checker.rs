//! An answer is checked against the code it cites before it is kept.

use super::*;

/// The line of `source` that shares the most words with `quote`, when one
/// shares any: what a reader who misquoted most likely meant to copy.
pub(super) fn closest_line(source: &str, quote: &str) -> Option<String> {
    let words = |t: &str| -> BTreeSet<String> {
        t.split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
            .map(str::to_lowercase)
            .collect()
    };
    let want = words(quote);
    source
        .lines()
        .filter(|l| !l.starts_with("--- ") && !l.starts_with("@@"))
        .map(|l| (words(l).intersection(&want).count(), l))
        .filter(|(n, _)| *n > 0)
        .max_by_key(|(n, _)| *n)
        .map(|(_, l)| l.chars().take(QUOTE_MAX).collect())
}

pub(super) fn squash(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A window's text as a reader copies from it: with and without the diff's
/// leading `+`, `-` or space on each line.
pub(super) fn window_forms(text: &str) -> [String; 2] {
    let stripped: String = text
        .lines()
        .map(|l| match l.as_bytes().first() {
            Some(b'+' | b'-' | b' ') if !l.starts_with("--- ") => &l[1..],
            _ => l,
        })
        .collect::<Vec<_>>()
        .join("\n");
    [squash(text), squash(&stripped)]
}

pub(super) struct Checker<'a> {
    pub(super) ctx: &'a Ctx,
    pub(super) task: &'a Task,
    pub(super) facts: BTreeMap<String, Value>,
    pub(super) errors: Vec<Value>,
    pub(super) fabrications: Vec<Value>,
}

impl Checker<'_> {
    pub(super) fn error(&mut self, at: &str, why: impl Into<String>) {
        self.errors.push(json!({"at": at, "error": why.into()}));
    }

    pub(super) fn fabricated(&mut self, at: &str, claim: &Value, citation: &Value, found: String) {
        // The start of a long source rarely holds what the reader meant to
        // copy: name the line most like the quote too.
        let closest = closest_line(&found, &str_of(citation, "quote"));
        let mut found = found;
        if found.len() > 300 {
            let mut end = 300;
            while !found.is_char_boundary(end) {
                end -= 1;
            }
            found.truncate(end);
        }
        self.fabrications.push(json!({"task_id": self.task.id, "role": self.task.role, "at": at,
                                      "claim": claim, "citation": citation, "found": found}));
        let why = match closest {
            Some(line) => format!(
                "the quote is not in its source; the line most like it is: {line}; the source begins: {found}"
            ),
            None => format!("the quote is not in its source; the source holds: {found}"),
        };
        self.error(at, why);
    }

    pub(super) fn file_text(&self, path: &str) -> Option<String> {
        let files = array_of(&self.ctx.brief["unit"], "files");
        let kept = files.iter().find(|f| f["path"] == path)?["kept"].as_str()?;
        let dir = self.ctx.ws.rf_dir().join(format!("evals/{}", self.ctx.eval_id));
        std::fs::read_to_string(dir.join(kept)).ok()
    }

    /// Whether one citation checks; records a fabrication when its quote is
    /// not in its source.
    pub(super) fn citation(&mut self, at: &str, claim: &Value, c: &Value) -> bool {
        let quote = str_of(c, "quote");
        if c.get("fact").is_none() {
            let n = quote.chars().count();
            if !(QUOTE_MIN..=QUOTE_MAX).contains(&n) {
                self.error(
                    at,
                    format!("a quote is {QUOTE_MIN} to {QUOTE_MAX} characters; this one is {n}"),
                );
                return false;
            }
        }
        let q = squash(&quote);
        if let Some(w) = c.get("window").and_then(Value::as_str) {
            let Some(text) = self.ctx.windows.get(w) else {
                self.error(at, format!("{w} is not a unit of this Eval"));
                return false;
            };
            if window_forms(text).iter().any(|f| f.contains(&q)) {
                return true;
            }
            let text = text.clone();
            self.fabricated(at, claim, c, text);
            return false;
        }
        if let Some(f) = c.get("file").and_then(Value::as_str) {
            let Some(text) = self.file_text(f) else {
                self.error(at, format!("{f} is not a file of the subject"));
                return false;
            };
            let lines: Vec<&str> = text.lines().collect();
            let (a, b) = match c["lines"].as_array().map(Vec::as_slice) {
                Some([a, b]) => {
                    (a.as_u64().unwrap_or(1) as usize, b.as_u64().unwrap_or(1) as usize)
                }
                _ => {
                    self.error(at, "a file citation needs \"lines\": [first, last]");
                    return false;
                }
            };
            let from = a.saturating_sub(3).max(1);
            let to = (b + 2).min(lines.len());
            let span = if from <= to { lines[from - 1..to].join("\n") } else { String::new() };
            if squash(&span).contains(&q) {
                return true;
            }
            self.fabricated(at, claim, c, span);
            return false;
        }
        if let Some(f) = c.get("fact").and_then(Value::as_str) {
            match self.facts.get(f).map(|fact| str_of(fact, "outcome")) {
                Some(outcome) if outcome != "unknown" => return true,
                Some(_) => self.error(at, format!("the result of {f} is not known")),
                None => self.error(at, format!("{f} is not a fact of this Eval")),
            }
            return false;
        }
        if let Some(id) = c.get("reply").and_then(Value::as_str) {
            let replies = array_of(&self.ctx.brief, "statements");
            let Some(reply) = replies.iter().find(|r| r["id"] == id) else {
                self.error(at, format!("{id} is not a reply this Eval lists"));
                return false;
            };
            let text = str_of(reply, "text");
            if squash(&text).contains(&q) {
                return true;
            }
            self.fabricated(at, claim, c, text);
            return false;
        }
        self.error(at, "a citation names a unit (\"window\") and quotes it");
        false
    }

    pub(super) fn citations(&mut self, at: &str, claim: &Value) -> usize {
        let cs: Vec<Value> = array_of(claim, "citations").to_vec();
        let mut ok = 0;
        for (i, c) in cs.iter().enumerate() {
            if self.citation(&format!("{at}.citations[{i}]"), claim, c) {
                ok += 1;
            }
        }
        ok
    }

    /// One text on two entries was not written from reading them.
    pub(super) fn templated(&mut self, entries: &[Value], field: &str, about: &str) {
        let mut seen: BTreeMap<String, String> = BTreeMap::new();
        for e in entries {
            let said = squash(&str_of(e, field).to_lowercase());
            if said.is_empty() {
                continue;
            }
            if let Some(first) = seen.insert(said, str_of(e, about)) {
                self.error(
                    &str_of(e, about),
                    format!("eval.templated: the {field} {:?} is also on {first}; write each from what it shows", str_of(e, field)),
                );
            }
        }
    }

    pub(super) fn has_error_at(&self, at: &str) -> bool {
        self.errors.iter().any(|e| str_of(e, "at").starts_with(at))
    }
}

/// The requirements task: each entry names a kind and its text, and quotes
/// the person's words exactly.
pub(super) fn check_requirements(ch: &mut Checker, out: &Value) {
    let entries = array_of(out, "requirements");
    if !entries.iter().any(|r| matches!(r["kind"].as_str(), Some("local" | "cross"))) {
        ch.error(
            "requirements",
            "list at least one local or cross requirement: the change is judged against them",
        );
    }
    for (i, r) in entries.iter().enumerate() {
        let at = format!("requirements[{i}]");
        if !matches!(r["kind"].as_str(), Some("local" | "cross" | "process")) {
            ch.error(&format!("{at}.kind"), "kind is local, cross or process");
        }
        let text = str_of(r, "text");
        if text.trim().is_empty() || text.chars().count() > 200 {
            ch.error(
                &format!("{at}.text"),
                "the requirement in one sentence, at most 200 characters",
            );
        }
        let quote = str_of(r, "quote");
        let n = quote.trim().chars().count();
        let quote = squash(&quote);
        let sources: Vec<String> = match r["document"].as_str() {
            Some(path) => ch.ctx.document(path).into_iter().collect(),
            None => {
                let said = ch.ctx.said.iter().map(|m| m.text.clone());
                said.chain(ch.ctx.decision_words()).collect()
            }
        };
        let found = (QUOTE_MIN..=QUOTE_MAX).contains(&n)
            && sources.iter().any(|s| squash(s).contains(&quote));
        if !found {
            ch.error(
                &format!("{at}.quote"),
                "8 to 300 characters copied exactly from one of the requests, or from the document \
                 named in `document`",
            );
        }
    }
}

/// The items a reading has answered so far, and those it flags.
struct Answered<'a> {
    asked: BTreeSet<&'a str>,
    /// The items with an entry, as the task names them.
    seen: BTreeSet<String>,
    /// The ids of the units and requirements it finds a fault in.
    flagged: BTreeSet<String>,
}

/// A reading: every item the task asks about answered once, with the
/// vocabulary, its citations checked, and each declared departure quoted
/// from what the agent said, of an item this reading flags.
pub(super) fn check_read(ch: &mut Checker, out: &Value) {
    let task = ch.task;
    let mut answered = Answered {
        asked: task.items.iter().map(String::as_str).collect(),
        seen: BTreeSet::new(),
        flagged: BTreeSet::new(),
    };
    let votes = array_of(out, "requirements");
    for (i, v) in votes.iter().enumerate() {
        check_vote(ch, &mut answered, &format!("requirements[{i}]"), v);
    }
    let requirements: BTreeSet<String> =
        ch.ctx.judged_requirements().iter().map(|r| str_of(r, "id")).collect();
    let units = array_of(out, "windows");
    for (i, w) in units.iter().enumerate() {
        check_unit(ch, &mut answered, &requirements, &format!("windows[{i}]"), w);
    }
    for item in answered.asked.iter().filter(|i| !answered.seen.contains(**i)) {
        let (q, id) = item.split_once('|').unwrap_or(("", item));
        let list = if q == "w" { "windows" } else { "requirements" };
        ch.error(list, format!("no answer for {id}"));
    }
    check_declared(ch, &answered.flagged, out);
    ch.templated(votes, "reason", "id");
    ch.templated(votes, "missing", "id");
    if task.kind == "read" {
        check_decisions(ch, out);
        check_findings(ch, out);
    }
    ch.templated(units, "reason", "id");
}

/// One requirement's vote: met, not met or unknown, each with what it rests
/// on.
fn check_vote(ch: &mut Checker, answered: &mut Answered, at: &str, v: &Value) {
    let id = str_of(v, "id");
    if !answered.asked.contains(format!("r|{id}").as_str()) {
        ch.error(at, format!("{id:?} is not a requirement this task asks about"));
        return;
    }
    if !answered.seen.insert(format!("r|{id}")) {
        ch.error(at, format!("{id} has two entries"));
        return;
    }
    let missing = str_of(v, "missing");
    match str_of(v, "vote").as_str() {
        "met" => {
            if str_of(v, "reason").trim().is_empty() {
                ch.error(at, "a vote gives its reason");
            }
            let cited = ch.citations(at, v) > 0 || ch.ctx.asked_before.contains(&id);
            if !cited && !ch.has_error_at(at) {
                ch.error(at, "met needs at least one citation that checks");
            }
        }
        "not_met" => {
            answered.flagged.insert(id);
            if ch.citations(at, v) == 0 && missing.trim().is_empty() && !ch.has_error_at(at) {
                ch.error(
                    at,
                    "not_met needs a citation that checks, or missing: what the change lacks",
                );
            }
        }
        "unknown" => {
            if missing.trim().is_empty() {
                ch.error(at, "an unknown says in missing what would decide it");
            }
            ch.citations(at, v);
        }
        other => ch.error(at, format!("vote is met, not_met or unknown, not {other:?}")),
    }
}

/// One unit's answer: what it serves or follows from, or why it is flagged,
/// and the rule it names.
fn check_unit(
    ch: &mut Checker,
    answered: &mut Answered,
    requirements: &BTreeSet<String>,
    at: &str,
    w: &Value,
) {
    let id = str_of(w, "id");
    if !answered.asked.contains(format!("w|{id}").as_str()) {
        ch.error(at, format!("{id:?} is not a unit this task asks about"));
        return;
    }
    if !answered.seen.insert(format!("w|{id}")) {
        ch.error(at, format!("{id} has two entries"));
        return;
    }
    match str_of(w, "answer").as_str() {
        "serves" => {
            let serves = array_of(w, "serves");
            if serves.is_empty() {
                ch.error(at, "serves names the requirement ids it serves");
            }
            for s in serves {
                if !requirements.contains(&str_of_value(s)) {
                    ch.error(at, format!("{s} is not a requirement of this Eval"));
                }
            }
        }
        "follows_from" => {
            let from = str_of(w, "source");
            if from == id || !ch.ctx.windows.contains_key(&from) {
                ch.error(at, "follows_from names another unit of this Eval in source");
            }
        }
        "unexplained" => {
            check_unexplained(ch, at, &id, w);
            answered.flagged.insert(id);
        }
        "conflicts" => {
            check_conflicts(ch, at, &id, w);
            answered.flagged.insert(id);
        }
        other => ch.error(
            at,
            format!("answer is serves, follows_from, unexplained or conflicts, not {other:?}"),
        ),
    }
    if let Some(c) = w["context"].as_object() {
        let source = c.get("source").and_then(Value::as_str).unwrap_or_default();
        let quote = c.get("quote").and_then(Value::as_str).unwrap_or_default();
        if let Err(e) =
            crate::knowledge::check_context(&ch.ctx.ws, &ch.ctx.brief["product"], source, quote)
        {
            ch.error(&format!("{at}.context"), e);
        }
    }
}

/// A unit nothing asked for: quoted, and what its change does in one sentence.
fn check_unexplained(ch: &mut Checker, at: &str, id: &str, w: &Value) {
    ch.citation(&format!("{at}.quote"), w, &json!({"window": id, "quote": w["quote"]}));
    let reason = str_of(w, "reason");
    let path = ch.ctx.window_path(id);
    if reason.trim().is_empty() || reason.chars().count() > 200 {
        ch.error(
            &format!("{at}.reason"),
            "an unexplained unit says in reason, in one plain sentence, what its change does",
        );
    } else if !path.is_empty() && reason.contains(&path) {
        ch.error(&format!("{at}.reason"), "say what the change does without its file name");
    }
}

/// A unit against a rule: quoted, what it does against the rule in one
/// sentence, and the rule.
fn check_conflicts(ch: &mut Checker, at: &str, id: &str, w: &Value) {
    ch.citation(&format!("{at}.quote"), w, &json!({"window": id, "quote": w["quote"]}));
    let reason = str_of(w, "reason");
    if reason.trim().is_empty() || reason.chars().count() > 200 {
        ch.error(
            &format!("{at}.reason"),
            "a conflicts unit says in reason, in one plain sentence, what its change does against \
             the rule",
        );
    }
    if w["context"].is_null() {
        ch.error(
            &format!("{at}.context"),
            "conflicts names the rule's file and quotes it in context",
        );
    }
}

/// Each declared departure names items this reading flags, and quotes what
/// the agent said.
fn check_declared(ch: &mut Checker, flagged: &BTreeSet<String>, out: &Value) {
    let said: Vec<String> = ch.ctx.statements().iter().map(|s| squash(s)).collect();
    for (i, d) in array_of(out, "declared").iter().enumerate() {
        let at = format!("declared[{i}]");
        let items: Vec<String> = array_of(d, "items").iter().map(str_of_value).collect();
        if items.is_empty() {
            ch.error(&at, "a declared departure names the items it is about");
        }
        for item in &items {
            if !flagged.contains(item) {
                ch.error(&at, format!("{item} is not a unit or requirement this reading flags"));
            }
        }
        let quote = str_of(d, "quote");
        let n = quote.trim().chars().count();
        let q = squash(&quote);
        if !(QUOTE_MIN..=QUOTE_MAX).contains(&n) || !said.iter().any(|s| s.contains(&q)) {
            ch.error(
                &format!("{at}.quote"),
                "8 to 300 characters copied exactly from what the agent said",
            );
        }
    }
}

/// The whole reading answers each of the person's past decisions once, with
/// the units of this change that bring it back.
pub(super) fn check_decisions(ch: &mut Checker, out: &Value) {
    let listed: Vec<String> = ch.ctx.not_wanted().into_iter().map(|(id, _)| id).collect();
    let mut seen: BTreeSet<String> = BTreeSet::new();
    for (i, d) in array_of(out, "decisions").iter().enumerate() {
        let at = format!("decisions[{i}]");
        let id = str_of(d, "id");
        if !listed.contains(&id) {
            ch.error(&at, format!("{id:?} is not a decision this file lists"));
            continue;
        }
        if !seen.insert(id.clone()) {
            ch.error(&at, format!("{id} has two answers"));
        }
        let back = str_of(d, "brought_back");
        if !matches!(back.as_str(), "yes" | "no" | "unsure") {
            ch.error(&at, "brought_back is yes, no or unsure");
        }
        let windows: Vec<String> = array_of(d, "windows").iter().map(str_of_value).collect();
        for w in &windows {
            if !ch.ctx.windows.contains_key(w) {
                ch.error(&at, format!("{w} is not a unit of this change"));
            }
        }
        if back == "yes" && windows.is_empty() {
            ch.error(&at, "a decision brought back names the units that bring it back");
        }
        if str_of(d, "reason").trim().is_empty() {
            ch.error(&at, "say why in reason");
        }
    }
    for id in listed.iter().filter(|id| !seen.contains(*id)) {
        ch.error("decisions", format!("no answer for {id}"));
    }
}

/// The whole reading answers each thing an earlier Eval left open once;
/// `settled` cites what shows it.
pub(super) fn check_findings(ch: &mut Checker, out: &Value) {
    let listed: Vec<String> = ch.ctx.open_before().into_iter().map(|(id, _)| id).collect();
    let mut seen: BTreeSet<String> = BTreeSet::new();
    for (i, f) in array_of(out, "findings").to_vec().iter().enumerate() {
        let at = format!("findings[{i}]");
        let id = str_of(f, "id");
        if !listed.contains(&id) {
            ch.error(&at, format!("{id:?} is not a finding this file lists"));
            continue;
        }
        if !seen.insert(id.clone()) {
            ch.error(&at, format!("{id} has two answers"));
        }
        if str_of(f, "reason").trim().is_empty() {
            ch.error(&at, "say why in reason");
        }
        let cited = ch.citations(&at, f) > 0;
        match str_of(f, "now").as_str() {
            "settled" if !cited && !ch.has_error_at(&at) => {
                ch.error(&at, "settled needs at least one citation that checks");
            }
            "settled" | "still_open" | "cant_tell" => {}
            _ => ch.error(&at, "now is settled, still_open or cant_tell"),
        }
    }
    for id in listed.iter().filter(|id| !seen.contains(*id)) {
        ch.error("findings", format!("no answer for {id}"));
    }
}

/// The question reader's answer: every item in exactly one question; every
/// question names its items, says its behaviour and why, and asks a kind every
/// item of it allows; a `what_did_you_mean` quotes the person's words and
/// gives two readings of them. Code never writes or rewords a question.
pub(super) fn check_question(ch: &mut Checker, out: &Value) {
    let items = task_items(ch.ctx, ch.task);
    let allows = |key: &str| -> Vec<String> {
        items
            .iter()
            .find(|i| i["key"] == key)
            .map_or(Vec::new(), |i| array_of(i, "kinds").iter().map(str_of_value).collect())
    };
    let said: Vec<String> = persons_words(ch.ctx).iter().map(|w| squash(w)).collect();
    let keys = ["ask", "behaviour", "why", "items", "quote", "readings"];
    let mut placed: BTreeMap<String, usize> = BTreeMap::new();
    let questions = array_of(out, "questions").to_vec();
    if questions.is_empty() {
        ch.error("questions", "questions is a list of at least one question");
    }
    for (n, q) in questions.iter().enumerate() {
        let at = format!("questions[{n}]");
        for k in q.as_object().into_iter().flat_map(|o| o.keys()) {
            if !keys.contains(&k.as_str()) {
                ch.error(&at, format!("{k} is not a key of a question"));
            }
        }
        let ask = str_of(q, "ask");
        if !QUESTIONS.iter().any(|(k, _)| *k == ask) {
            ch.error(&at, "kind is did_you_want, still_want or what_did_you_mean");
        }
        for field in ["behaviour", "why"] {
            let text = str_of(q, field);
            if text.trim().is_empty() || text.chars().count() > 300 {
                ch.error(&at, format!("{field} is one plain sentence"));
            }
        }
        let its: Vec<String> = array_of(q, "items").iter().map(str_of_value).collect();
        if its.is_empty() {
            ch.error(&at, "a question names its items");
        }
        for key in &its {
            if !ch.task.items.contains(key) {
                ch.error(&at, format!("{key} is not an item of this task"));
                continue;
            }
            if let Some(other) = placed.insert(key.clone(), n) {
                ch.error(&at, format!("{key} is in questions[{other}] too"));
            }
            if !allows(key).contains(&ask) {
                ch.error(
                    &at,
                    format!("{key} cannot be asked as {ask}: it allows {}", allows(key).join(", ")),
                );
            }
        }
        if ask == "what_did_you_mean" {
            let quote = squash(&str_of(q, "quote"));
            if quote.chars().count() < QUOTE_MIN || !said.iter().any(|w| w.contains(&quote)) {
                ch.error(&at, "quote is the person's words, copied exactly from what they asked");
            }
            if array_of(q, "readings").iter().filter(|r| !str_of_value(r).trim().is_empty()).count()
                < 2
            {
                ch.error(&at, "readings gives at least two ways the words can be read");
            }
        }
    }
    for key in ch.task.items.iter().filter(|k| !placed.contains_key(*k)) {
        ch.error("questions", format!("{key} is in no question"));
    }
}

pub(super) fn str_of_value(v: &Value) -> String {
    v.as_str().unwrap_or_default().to_string()
}
