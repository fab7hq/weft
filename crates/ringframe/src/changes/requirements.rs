//! What the person's words require, sentence by sentence, and the code each
//! names.

use super::*;

/// A requirement: a step ("Done when" row) of a document part an Ask names,
/// or a sentence of an Ask's own text.
#[derive(Clone, Debug)]
pub struct Requirement {
    pub id: String,
    /// `local`, `cross`, `process` or `scope` (spec §4).
    pub kind: &'static str,
    pub ask: String,
    /// The document part (`<doc>#<part>`), or the Ask for its own sentences.
    pub part: String,
    pub text: String,
    pub done_when: String,
    /// The files and folders it names, lower case, without a leading `../`.
    pub paths: BTreeSet<String>,
    pub(super) names: BTreeSet<String>,
    pub(super) hint: BTreeSet<String>,
    pub(super) aliases: BTreeSet<String>,
}

impl Requirement {
    pub fn to_json(&self) -> Value {
        json!({"id": self.id, "kind": self.kind, "ask": self.ask, "part": self.part,
               "text": self.text, "done_when": self.done_when,
               "paths": self.paths})
    }
}

/// Ordinary words too common to link anything, four letters or more.
pub(super) const STOP: &[&str] = &[
    "also", "after", "again", "against", "almost", "along", "already", "always", "among",
    "another", "around", "because", "been", "before", "being", "below", "between", "both",
    "cannot", "change", "changes", "changed", "could", "does", "doing", "done", "down", "each",
    "either", "else", "every", "first", "from", "further", "gets", "given", "goes", "have",
    "having", "here", "into", "itself", "just", "keep", "kept", "know", "last", "least", "less",
    "like", "made", "make", "makes", "many", "more", "most", "much", "must", "need", "needs",
    "never", "next", "none", "nothing", "once", "only", "other", "over", "same", "says", "should",
    "since", "some", "still", "such", "than", "that", "their", "them", "then", "there", "these",
    "they", "thing", "this", "those", "though", "through", "under", "until", "upon", "used",
    "uses", "using", "very",
];

/// Words a plan uses about itself, not about the code.
pub(super) const PLAN_WORDS: &[&str] = &[
    "step", "steps", "test", "tests", "pass", "passes", "phase", "plan", "built", "line", "lines",
    "note", "notes", "file",
];

pub(super) const PATH_ENDS: [&str; 11] =
    [".rs", ".md", ".toml", ".sh", ".py", ".json", ".ts", ".js", ".mjs", ".snap", ".yml"];

/// The names a text links by, and which of them are code (snake_case,
/// CamelCase, a single backticked name, a path's stem): what `requirements`
/// learns and `links` reads.
#[derive(Clone, Debug, Default)]
pub struct Names {
    pub(super) code: BTreeSet<String>,
}

impl Names {
    pub(super) fn of(&mut self, text: &str) -> BTreeSet<String> {
        let mut out = BTreeSet::new();
        // Backticked: a single name is code; a phrase also gives its snake_case.
        let mut rest = text;
        while let Some(i) = rest.find('`') {
            let Some(j) = rest[i + 1..].find('`') else { break };
            let tick = &rest[i + 1..i + 1 + j];
            rest = &rest[i + 2 + j..];
            let t = tick.trim();
            if t.contains(' ') {
                let snake = t.split_whitespace().collect::<Vec<_>>().join("_").to_lowercase();
                if snake.len() <= 60 {
                    out.insert(snake.clone());
                    self.code.insert(snake);
                }
            } else if (3..=60).contains(&t.len()) {
                let name = t.rsplit("::").next().unwrap_or(t).split('.').next().unwrap_or(t);
                let name = name.trim_end_matches("()").to_lowercase();
                if name.len() >= 3 && idents(&name).len() == 1 {
                    self.code.insert(name);
                }
            }
        }
        for tok in text.split(|c: char| {
            !(c.is_ascii_alphanumeric() || c == '_' || c == '.' || c == '/' || c == '-')
        }) {
            for piece in tok.split('/') {
                let base = piece.split('.').next().unwrap_or(piece);
                if PATH_ENDS.iter().any(|e| piece.ends_with(e)) && !base.is_empty() {
                    let stem = base.to_lowercase();
                    out.insert(stem.clone());
                    self.code.insert(stem);
                }
            }
            for id in idents(tok) {
                let camel = id
                    .chars()
                    .zip(id.chars().skip(1))
                    .any(|(a, b)| a.is_ascii_lowercase() && b.is_ascii_uppercase());
                if id.contains('_') || camel {
                    self.code.insert(id.to_lowercase());
                }
                let mut parts = vec![id.to_string()];
                parts.extend(split_camel(id));
                for t in parts {
                    let t = t.to_lowercase();
                    if t.len() >= 4
                        && !STOP.contains(&t.as_str())
                        && !PLAN_WORDS.contains(&t.as_str())
                    {
                        out.insert(t);
                    }
                }
            }
        }
        out
    }

    pub(super) fn is_code(&self, t: &str) -> bool {
        t.contains('_') || self.code.contains(t)
    }
}

pub(super) fn split_camel(id: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for c in id.chars() {
        if c == '_' {
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
        } else if c.is_ascii_uppercase()
            && cur.chars().last().is_some_and(|p| p.is_ascii_lowercase())
        {
            out.push(std::mem::take(&mut cur));
            cur.push(c);
        } else {
            cur.push(c);
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// The files and folders a text names: a token with a `/`, or one ending in a
/// known extension; lower case, without a leading `../` or a trailing `/`.
pub(crate) fn named_paths(text: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for tok in text.split(|c: char| c.is_whitespace() || "`()[],;:\"'*<>".contains(c)) {
        let t = tok.trim_end_matches(['.', '/']).trim_start_matches("./");
        let t = t.strip_prefix("../").unwrap_or(t);
        let word = t.chars().any(|c| c.is_ascii_alphabetic());
        let pathy =
            t.contains('/') && !t.contains("//") && !t.starts_with('/') && !t.starts_with('~');
        if word && (pathy || PATH_ENDS.iter().any(|e| t.ends_with(e))) && !t.starts_with("http") {
            out.insert(t.to_lowercase());
        }
    }
    out
}

pub(super) fn kind_of(sentence: &str) -> &'static str {
    let s = sentence.to_lowercase();
    let any = |words: &[&str]| words.iter().any(|w| s.contains(w));
    if s.starts_with("repositories:")
        || any(&[
            "work spans",
            "terminal condition",
            "priority order",
            "read the phase",
            "read them,",
            "first and follow",
            "do not restate",
        ])
    {
        "scope"
    } else if any(&[
        "commit",
        "push",
        "co-author",
        "signature",
        "as built",
        "mark each",
        "marked built",
        "measure",
        " w5 ",
        "pause for",
        "ask the owner",
        "in the plan instead",
        "say so in the plan",
        "record the ",
        "record a ",
    ]) {
        "process"
    } else if any(&[
        "every ",
        "never ",
        " no ",
        "nothing ",
        "keep ",
        "do not ",
        "don't ",
        "only ",
        "without ",
        "each one ",
        "one home",
    ]) {
        "cross"
    } else {
        "local"
    }
}

/// An Ask's own sentences, less the one that names what to build.
pub(super) fn sentences(prompt: &str) -> Vec<String> {
    let flat = prompt.replace('\n', " ");
    let chars: Vec<char> = flat.chars().collect();
    let mut out = Vec::new();
    let mut cur = String::new();
    for (i, c) in chars.iter().enumerate() {
        cur.push(*c);
        let next = chars.get(i + 1).copied().unwrap_or(' ');
        let after = chars[i + 1..].iter().find(|c| !c.is_whitespace()).copied();
        if matches!(c, '.' | ';')
            && next.is_whitespace()
            && after.is_some_and(|a| a.is_ascii_uppercase() || "`\"(".contains(a))
        {
            out.push(std::mem::take(&mut cur));
        }
    }
    out.push(cur);
    out.into_iter()
        .map(|s| s.trim().trim_start_matches("/goal").trim().to_string())
        .filter(|s| s.len() >= 25)
        .filter(|s| {
            let low = s.to_lowercase();
            !(low.starts_with("build phase")
                || low.starts_with("build slice")
                || low.starts_with("implement phase")
                || low.starts_with("implement slice"))
        })
        .collect()
}

/// The requirements of the work an Eval judges: each step of the parts its
/// messages name, and their own sentences.
pub fn requirements(
    prompts: &[(String, String)],
    obligations: &[crate::documents::Obligation],
) -> (Vec<Requirement>, Names) {
    let mut names = Names::default();
    // Which harness a step names, and the folders its files are in: from the
    // installed profiles, never from this code.
    let harnesses = crate::profiles::aliases();
    let mut out = Vec::new();
    for o in obligations {
        let text = format!("{} {}", o.text, o.done_when);
        let low = text.to_lowercase();
        out.push(Requirement {
            id: o.id.clone(),
            kind: "local",
            ask: o.ask_id.clone(),
            part: o.id.rsplit_once('/').map_or(o.id.clone(), |(p, _)| p.to_string()),
            text: o.text.clone(),
            done_when: o.done_when.clone(),
            paths: named_paths(&text),
            names: names.of(&text),
            hint: names.of(&o.as_built),
            aliases: harnesses
                .iter()
                .filter(|(t, _)| low.contains(t.as_str()))
                .flat_map(|(_, p)| p.clone())
                .collect(),
        });
    }
    for (ask, prompt) in prompts {
        for (n, s) in sentences(prompt).into_iter().enumerate() {
            let kind = kind_of(&s);
            out.push(from_words(format!("{ask}/s{n}"), kind, ask, s, &mut names, &harnesses));
        }
    }
    (out, names)
}

/// A requirement in an Ask's own words: one of its sentences, or one the
/// requirements task listed from them.
pub(super) fn from_words(
    id: String,
    kind: &'static str,
    ask: &str,
    text: String,
    names: &mut Names,
    harnesses: &[(String, Vec<String>)],
) -> Requirement {
    let low = text.to_lowercase();
    Requirement {
        id,
        kind,
        ask: ask.to_string(),
        part: ask.to_string(),
        paths: named_paths(&text),
        names: names.of(&text),
        hint: BTreeSet::new(),
        aliases: harnesses
            .iter()
            .filter(|(t, _)| low.contains(t.as_str()))
            .flat_map(|(_, p)| p.clone())
            .collect(),
        text,
        done_when: String::new(),
    }
}

/// A requirement listed after the view was published: the requirements
/// task's, from an Ask's words.
pub struct Listed {
    pub id: String,
    pub kind: String,
    pub ask: String,
    /// The requirement as the task put it, and the words it quotes: the
    /// person's, or a document's their requests rest on.
    pub text: String,
    pub quote: String,
    pub document: Option<String>,
}

/// Requirements listed after the view was published, linked and checked as
/// its own sentences were, from what it kept of the change: each one's
/// requirement, its evidence links, and its `untouched_path` and `no_link`
/// findings. The view's requirements are the ones scored beside them.
pub fn link_listed(view: &Value, listed: &[Listed]) -> (Vec<Value>, Value, Vec<Value>) {
    let text = |v: &Value, k: &str| v[k].as_str().unwrap_or_default().to_string();
    let strs = |v: &Value, k: &str| -> Vec<String> {
        let list = v[k].as_array().into_iter().flatten();
        list.filter_map(|s| s.as_str().map(str::to_string)).collect()
    };
    let list = |v: &Value, k: &str| v[k].as_array().cloned().unwrap_or_default();
    let kept = &view["linking"];
    let mut names = Names { code: strs(kept, "code").into_iter().collect() };
    let units: Vec<Unit> = list(view, "units")
        .iter()
        .map(|u| Unit {
            key: text(u, "key"),
            repo: text(u, "repo"),
            path: text(u, "path"),
            item: text(u, "item"),
            hash: text(u, "hash"),
            also: strs(u, "also"),
            windows: Vec::new(),
            bytes: 0,
            class: text(u, "class"),
            lines: Vec::new(),
        })
        .collect();
    let unit_names: Vec<BTreeSet<String>> =
        units.iter().map(|u| strs(&kept["units"], &u.key).into_iter().collect()).collect();
    let harnesses = crate::profiles::aliases();
    // The view's own requirements are scored beside them, as at open, so a
    // long one weighs as it would have there.
    let mut reqs: Vec<Requirement> = list(view, "requirements")
        .iter()
        .filter(|r| r["kind"] == "local")
        .map(|r| {
            let words = format!("{} {}", text(r, "text"), text(r, "done_when"));
            from_words(text(r, "id"), "local", &text(r, "ask"), words, &mut names, &harnesses)
        })
        .collect();
    let theirs = reqs.len();
    for l in listed {
        let kind = match l.kind.as_str() {
            "local" => "local",
            "cross" => "cross",
            _ => "process",
        };
        let mut r = from_words(l.id.clone(), kind, &l.ask, l.text.clone(), &mut names, &harnesses);
        r.paths.extend(named_paths(&l.quote));
        r.names.extend(names.of(&l.quote));
        reqs.push(r);
    }
    let links = scored(&reqs, &names, &units, &unit_names);
    let touched = strs(kept, "touched");
    let mut evidence = serde_json::Map::new();
    let mut findings = Vec::new();
    for r in &reqs[theirs..] {
        let ls = links.evidence.get(&r.id).map_or(&[][..], Vec::as_slice);
        evidence.insert(r.id.clone(), ls.iter().map(Link::to_json).collect());
        // A view published by an earlier RingFrame kept nothing to link by.
        if r.kind == "local" && kept.is_object() {
            findings.extend(requirement_findings(r, &touched, &links).iter().map(Finding::to_json));
        }
    }
    let out = reqs[theirs..].iter().map(Requirement::to_json).collect();
    (out, Value::Object(evidence), findings)
}
