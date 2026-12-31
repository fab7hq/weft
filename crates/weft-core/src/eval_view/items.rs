//! The rows of an Eval: each requirement, fault and change, and the code it
//! is about.

use super::*;

/// What the Eval reads against, as RingFrame does: `changes.json`'s
/// requirements, with the Asks' sentences replaced by the list a reader made
/// of them once that list is accepted. RingFrame names each by its Ask and the
/// words it quotes (`<ask>/f<digest>`, the text too when two quote the same
/// words).
pub(super) fn requirements(changes: &Value, outputs: &[Value]) -> Vec<Value> {
    use sha2::{Digest, Sha256};
    let mut all = list(changes, "requirements").to_vec();
    let Some(listed) = outputs.iter().find(|o| s(o, "kind") == "requirements") else {
        return all;
    };
    all.retain(|r| !is_sentence(&s(r, "id")));
    let mut ids: BTreeSet<String> = BTreeSet::new();
    for r in list(listed, "requirements") {
        let (ask, quote) = (s(r, "ask"), s(r, "quote"));
        let digest = |words: &str| {
            let squashed = words.split_whitespace().collect::<Vec<_>>().join(" ");
            let d = Sha256::digest(format!("{ask}\0{squashed}").as_bytes());
            let hex: String = d.iter().take(6).map(|b| format!("{b:02x}")).collect();
            format!("{ask}/f{hex}")
        };
        let mut id = digest(&quote);
        if ids.contains(&id) {
            id = digest(&format!("{quote}\0{}", s(r, "text")));
        }
        ids.insert(id.clone());
        all.push(serde_json::json!({"id": id, "kind": r["kind"], "text": r["text"]}));
    }
    all
}

/// A question carried from an earlier Seal.
pub(super) struct Carried {
    pub(super) key: String,
    pub(super) behaviour: String,
    pub(super) date: String,
    pub(super) windows: Vec<String>,
}

/// What the report adds to the readings.
#[derive(Default)]
pub(super) struct Report<'a> {
    pub(super) declared: Vec<(Vec<String>, String)>,
    pub(super) against: Vec<&'a Value>,
    pub(super) checks: BTreeMap<String, String>,
    pub(super) questions: &'a [Value],
    pub(super) carried: Vec<Carried>,
    /// What an earlier Eval of its unit found, that is open still.
    pub(super) earlier: Vec<&'a Value>,
    pub(super) again: BTreeSet<String>,
    pub(super) failed_checks: Vec<String>,
    /// Changes an earlier Eval of this work said a rule explained, whose rule
    /// has changed since.
    pub(super) changed: Vec<&'a Value>,
    /// What the change took out of its tests.
    pub(super) removed: &'a [Value],
}

impl Report<'_> {
    /// The question asked of this item alone.
    pub(super) fn sole(&self, key: &str) -> Option<&Value> {
        self.questions.iter().find(|q| strs(q, "items") == [key])
    }

    pub(super) fn of(&self, key: &str) -> Option<&Value> {
        self.questions.iter().find(|q| strs(q, "items").iter().any(|i| i == key))
    }

    pub(super) fn said(&self, id: &str) -> Option<String> {
        self.declared
            .iter()
            .find(|(items, _)| items.iter().any(|i| i == id))
            .map(|(_, q)| q.clone())
    }

    /// The person's decision a change goes against.
    fn decision_against(&self, r: &Read1) -> Option<&Value> {
        let of = |a: &&&Value| strs(a, "windows").iter().any(|w| w == r.id());
        self.against.iter().find(of).copied().filter(|_| r.unit)
    }

    /// Whether the rule that explained a change before has changed since.
    fn rule_changed(&self, r: &Read1) -> bool {
        r.unit && self.changed.iter().any(|c| s(c, "path") == r.what)
    }
}

/// Every item, "To look at" first, and the changes they point at.
pub(super) fn items_of(reads: &[Read1], rep: &Report<'_>) -> (Vec<Item>, Vec<(String, String)>) {
    let mut quoted: Vec<(String, String)> = Vec::new();
    let mut items: Vec<Item> = Vec::new();
    items.extend(rep.carried.iter().map(|c| carried(c, &mut quoted)));
    items.extend(rep.earlier.iter().map(|f| found_earlier(f, &mut quoted)));
    let mut lines = Lines::default();
    // Units before requirements, as the readings take them.
    for r in reads.iter().filter(|r| r.unit).chain(reads.iter().filter(|r| !r.unit)) {
        lines.add(r, rep, &mut quoted);
    }
    lines.look.extend(removed(reads, rep.removed, &lines.look, &mut quoted));
    lines.look.extend(rep.failed_checks.iter().map(|c| failed_check(c)));
    lines.settled.extend(rep.changed.iter().map(|c| ruled_before(c, reads, &mut quoted)));
    items.extend(lines.look);
    items.extend(lines.unsettled);
    items.extend(lines.unchecked);
    items.extend(lines.settled);
    if lines.explained > 0 {
        let said = if items.is_empty() {
            ["eval_view.explained_only_one", "eval_view.explained_only_n"]
        } else {
            ["eval_view.explained_one", "eval_view.explained_n"]
        };
        items.push(gathered("explained", lines.explained, said, "eval_view.explained_why"));
    }
    if lines.elsewhere > 0 {
        let said = ["eval_view.elsewhere_one", "eval_view.elsewhere_n"];
        items.push(gathered("elsewhere", lines.elsewhere, said, "eval_view.elsewhere_why"));
    }
    (items, quoted)
}

/// The items of the readings by where they are listed, and how many changes
/// are gathered in one line.
#[derive(Default)]
struct Lines {
    look: Vec<Item>,
    unsettled: Vec<Item>,
    unchecked: Vec<Item>,
    settled: Vec<Item>,
    explained: usize,
    elsewhere: usize,
}

impl Lines {
    /// One unit or requirement: an item of its own, or counted with the
    /// changes gathered in one line.
    fn add(&mut self, r: &Read1, rep: &Report<'_>, quoted: &mut Vec<(String, String)>) {
        let kind = match (r.result.as_str(), rep.decision_against(r)) {
            (_, Some(_)) | ("unexplained" | "not_met", _) => Kind::Look,
            ("unsettled", _) if r.agree() => Kind::Unchecked,
            ("unsettled", _) => Kind::Unsettled,
            ("explained" | "mechanical", _) => {
                // One whose rule has changed since has an item of its own.
                if !rep.rule_changed(r) {
                    self.explained += 1;
                }
                return;
            }
            ("elsewhere", _) => {
                self.elsewhere += 1;
                return;
            }
            _ => Kind::Settled,
        };
        let item = item_of(r, kind, rep, quoted);
        match kind {
            Kind::Look => self.look.push(item),
            Kind::Unsettled => self.unsettled.push(item),
            Kind::Unchecked => self.unchecked.push(item),
            _ => self.settled.push(item),
        }
    }
}

/// Keeps what is quoted, and gives the changes it is quoted from, once each.
fn point_at(
    quotes: impl IntoIterator<Item = (String, String)>,
    quoted: &mut Vec<(String, String)>,
) -> Vec<String> {
    let mut windows: Vec<String> = Vec::new();
    for (w, q) in quotes {
        if !windows.contains(&w) {
            windows.push(w.clone());
        }
        quoted.push((w, q));
    }
    windows
}

/// A question the person was not sure at, at an earlier Seal.
fn carried(c: &Carried, quoted: &mut Vec<(String, String)>) -> Item {
    let date = day(&c.date);
    quoted.extend(c.windows.iter().map(|w| (w.clone(), String::new())));
    Item {
        key: c.key.clone(),
        kind: Kind::Before,
        text: fill("eval_view.before_line", &[("what", &c.behaviour)]),
        count: 1,
        head: fill("eval_view.head.before", &[("date", &date)]),
        big: c.behaviour.clone(),
        why: vec![fill("eval_view.before_why", &[("date", &date)])],
        windows: c.windows.clone(),
        ..Item::default()
    }
}

/// What an earlier Eval of this unit found, and this one found open still.
fn found_earlier(f: &Value, quoted: &mut Vec<(String, String)>) -> Item {
    // It is kept as a finding is named in a record: a requirement's id and
    // its words, or a change's file and its id.
    let (text, reason) = (s(f, "text"), s(f, "reason"));
    let unit = s(f, "item").starts_with("w|");
    let big = match unit {
        true if reason.is_empty() => text.rsplit_once(' ').map_or(text.as_str(), |t| t.0),
        true => reason.as_str(),
        false => text.split_once(": ").map_or(text.as_str(), |t| t.1),
    };
    let big = first_sentence(big);
    let why = [if unit { String::new() } else { reason.clone() }, s(f, "why")];
    Item {
        key: format!("e|{}", s(f, "id")),
        kind: Kind::Before,
        text: fill("eval_view.earlier_line", &[("what", &big)]),
        count: 1,
        head: word("eval_view.head.earlier").into(),
        big,
        why: why.into_iter().filter(|w| !w.is_empty()).collect(),
        windows: point_at(cited(f), quoted),
        ..Item::default()
    }
}

/// The item of one unit or requirement, from its readings and what the report
/// says of it.
fn item_of(r: &Read1, kind: Kind, rep: &Report<'_>, quoted: &mut Vec<(String, String)>) -> Item {
    let against = rep.decision_against(r);
    let sole = rep.sole(&r.key);
    let own = own_words(r);
    let behaviour = sole.map(|q| s(q, "behaviour")).filter(|b| !b.is_empty());
    let text = match (kind, sole.map(|q| s(q, "quote")).filter(|q| !q.is_empty())) {
        (Kind::Unsettled, Some(quote)) => fill("eval_view.differ_line", &[("quote", &quote)]),
        _ => behaviour.clone().unwrap_or_else(|| own.clone()),
    };
    let big = match kind {
        Kind::Unsettled | Kind::Unchecked if !r.unit => own,
        _ => behaviour.unwrap_or(own),
    };
    // A change brought back against a decision that the readings did not
    // flag shows no dots: no reading agrees with it being here.
    let shows_reads = against.is_none() || r.result == "unexplained";
    let item = Item {
        key: r.key.clone(),
        kind,
        text,
        count: 1,
        dots: if shows_reads { r.dots() } else { Vec::new() },
        again: rep.again.contains(&r.key),
        head: match against {
            Some(a) => fill("eval_view.head.against", &[("date", &day(&s(a, "date")))]),
            None => kind.words().into(),
        },
        big,
        why: why_here(r, kind, rep),
        sure: if shows_reads { r.sure() } else { String::new() },
        said: rep.said(r.id()),
        check: rep
            .checks
            .get(&r.key)
            .filter(|c| !c.is_empty())
            .map(|c| fill("eval_view.settle_by", &[("check", c)])),
        windows: point_at(r.quotes(), quoted),
        reads: r.reads(),
        ..Item::default()
    };
    // A change against a rule of the project names the rule.
    match rule_broken(r) {
        Some(rule) if kind == Kind::Look && against.is_none() => Item {
            head: word("eval_view.head.rule").into(),
            text: fill("eval_view.rule_line", &[("what", &item.text)]),
            why: vec![word("eval_view.rule_why").into()],
            rule: Some(rule),
            ..item
        },
        _ => item,
    }
}

/// The reason given by the reading that decided a result.
fn reason_of(r: &Read1) -> String {
    r.deciding(class_word(&r.result)).map(|a| s(a, "reason")).unwrap_or_default()
}

/// What an item says when no question words it: why a change was flagged, else
/// its file; or a requirement's first sentence.
fn own_words(r: &Read1) -> String {
    match r.unit {
        true => Some(reason_of(r)).filter(|w| !w.is_empty()).unwrap_or_else(|| r.what.clone()),
        false => first_sentence(&r.what),
    }
}

/// Why an item is listed, a sentence each: the decision it goes against, its
/// question's reason or its reading's, and what the change lacks.
fn why_here(r: &Read1, kind: Kind, rep: &Report<'_>) -> Vec<String> {
    let mut why: Vec<String> = Vec::new();
    if let Some(a) = rep.decision_against(r) {
        let date = day(&s(a, "date"));
        why.push(fill("eval_view.against_why", &[("date", &date), ("what", &s(a, "behaviour"))]));
    }
    let reason = reason_of(r);
    let asked = rep.of(&r.key).map(|q| s(q, "why")).filter(|w| !w.is_empty());
    match (asked, kind) {
        (Some(w), _) => why.push(w),
        (None, Kind::Look | Kind::Settled) if !r.unit && !reason.is_empty() => why.push(reason),
        _ => {}
    }
    let deciding = r.deciding(class_word(&r.result));
    let missing = deciding.map(|a| s(a, "missing")).unwrap_or_default();
    if kind == Kind::Look && !r.unit && !missing.is_empty() {
        why.push(fill("eval_view.missing", &[("what", &missing)]));
    }
    why
}

/// The rule of the project the last reading to name one says a change goes
/// against.
fn rule_broken(r: &Read1) -> Option<Rule> {
    let conflicts = |a: &&Value| s(a, "answer") == "conflicts";
    let a = r.answers.iter().rev().flatten().find(conflicts).filter(|_| r.unit)?;
    Some(Rule { label: rule_file(&s(&a["context"], "source")), quote: s(&a["context"], "quote") })
}

/// A check that did not succeed.
fn failed_check(command: &str) -> Item {
    let text = fill("eval_view.check_failed", &[("check", command)]);
    Item {
        key: format!("check|{command}"),
        kind: Kind::Look,
        text: text.clone(),
        count: 1,
        head: Kind::Look.words().into(),
        big: text,
        ..Item::default()
    }
}

/// A change settled by a rule that has changed since an earlier Eval of this
/// work read it: shown, never asked.
fn ruled_before(c: &Value, reads: &[Read1], quoted: &mut Vec<(String, String)>) -> Item {
    let path = s(c, "path");
    let now = reads.iter().find(|r| r.unit && r.what == path);
    let reason = s(c, "reason");
    let big = if reason.is_empty() { path.clone() } else { first_sentence(&reason) };
    let what = big.trim_end_matches('.').to_string();
    let date = day(&s(c, "date"));
    let windows: Vec<String> = now.map(|r| vec![r.id().to_string()]).unwrap_or_default();
    quoted.extend(windows.iter().map(|w| (w.clone(), String::new())));
    Item {
        key: format!("ruled|{}|{path}", s(c, "eval_id")),
        kind: Kind::Settled,
        text: fill("eval_view.ruled_line", &[("what", &what)]),
        count: 1,
        dots: now.map(Read1::dots).unwrap_or_default(),
        head: word("eval_view.head.ruled").into(),
        big,
        why: vec![fill("eval_view.ruled_why", &[("date", &date)])],
        sure: now.map(Read1::sure).unwrap_or_default(),
        windows,
        reads: now.map(Read1::reads).unwrap_or_default(),
        rule: Some(Rule {
            label: fill(
                "eval_view.rule_then",
                &[("file", &rule_file(&s(c, "source"))), ("date", &date)],
            ),
            quote: s(c, "quote"),
        }),
        ..Item::default()
    }
}

/// Settled changes gathered in one line, said as one or as many.
fn gathered(key: &str, n: usize, [one, many]: [&str; 2], why: &str) -> Item {
    let text = if n == 1 { word(one).into() } else { fill(many, &[("n", &n.to_string())]) };
    Item {
        key: format!("settled|{key}"),
        kind: Kind::Settled,
        text: text.clone(),
        count: n,
        head: Kind::Settled.words().into(),
        big: text,
        why: vec![word(why).into()],
        ..Item::default()
    }
}

/// The tests a change took tests or checks out of, an item for each file: a
/// fact of its lines. One whose change is listed already is not listed twice.
pub(super) fn removed(
    reads: &[Read1],
    all: &[Value],
    listed: &[Item],
    quoted: &mut Vec<(String, String)>,
) -> Vec<Item> {
    let mut paths: Vec<String> = Vec::new();
    for f in all {
        let (path, window) = (s(f, "path"), s(f, "window"));
        if !paths.contains(&path) && !listed.iter().any(|i| i.windows.contains(&window)) {
            paths.push(path);
        }
    }
    let item = |path: &String| {
        let of = || all.iter().filter(|f| s(f, "path") == *path);
        let tests = of().filter(|f| s(f, "kind") == "test_removed").count();
        let net = |f: &Value| {
            let n = |k: &str| f[k].as_u64().unwrap_or(0);
            n("removed").saturating_sub(n("added")) as usize
        };
        let checks: usize = of().map(net).sum();
        // A test that is gone took its checks with it.
        let (n, key) = match tests {
            0 => (checks, "eval_view.checks_removed"),
            n => (n, "eval_view.tests_removed"),
        };
        let file = path.rsplit('/').next().unwrap_or(path);
        let one = if n == 1 { "_one" } else { "" };
        let say = |key: String| fill(&key, &[("n", &n.to_string()), ("file", file)]);
        let mut windows: Vec<String> = Vec::new();
        let mut gone: Vec<String> = Vec::new();
        for f in of() {
            let window = s(f, "window");
            if !windows.contains(&window) {
                windows.push(window.clone());
            }
            let texts = match strs(f, "texts") {
                texts if texts.is_empty() => vec![s(f, "text")],
                texts => texts,
            };
            for text in texts.into_iter().filter(|t| !t.is_empty()) {
                quoted.push((window.clone(), text.clone()));
                if !gone.contains(&text) {
                    gone.push(text);
                }
            }
        }
        let read = reads.iter().find(|r| r.unit && windows.iter().any(|w| w == r.id()));
        Item {
            key: format!("gone|{path}"),
            kind: Kind::Look,
            text: say(format!("{key}{one}")),
            count: 1,
            head: word("eval_view.head.removed").into(),
            big: say(format!("{key}_big{one}")),
            windows,
            reads: read.map(Read1::reads).unwrap_or_default(),
            gone,
            ..Item::default()
        }
    };
    paths.iter().map(item).collect()
}

/// The changes quoted, in the order first pointed at.
pub(super) fn windows_of(
    quoted: Vec<(String, String)>,
    path: impl Fn(&str) -> String,
) -> Vec<Window> {
    let mut out: Vec<Window> = Vec::new();
    for (id, q) in quoted {
        if id.is_empty() {
            continue;
        }
        let at = match out.iter().position(|w| w.id == id) {
            Some(at) => at,
            None => {
                out.push(Window { id: id.clone(), path: path(&id), quotes: Vec::new() });
                out.len() - 1
            }
        };
        if !q.is_empty() && !out[at].quotes.contains(&q) {
            out[at].quotes.push(q);
        }
    }
    out
}
