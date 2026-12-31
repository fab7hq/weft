//! The change DAG: the project's change as units and the edges between them.
//! An Eval publishes its view of it.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Value, json};

use crate::digest;
use crate::evaluate::EvalError;
use crate::evidence::{Evidence, FileDiff, MECHANICAL, hunk_item};
use crate::store;
use crate::workspace::Workspace;

mod links;
mod requirements;
#[cfg(test)]
mod tests;

pub use links::*;
pub use requirements::*;

/// One change to one syntactic item, as `git diff` names it, with the two
/// ends of any move it takes part in.
#[derive(Clone, Debug)]
pub struct Unit {
    /// `<path>#<item>`, the path as the Eval names it (another repository's
    /// paths carry its name first).
    pub key: String,
    pub repo: String,
    pub path: String,
    pub item: String,
    /// The first 12 hex of the SHA-256 of its changed lines, in order,
    /// without line numbers: a unit whose lines only shifted keeps it.
    pub hash: String,
    /// The keys merged into it: the other ends of its moves.
    pub also: Vec<String>,
    pub windows: Vec<String>,
    pub bytes: usize,
    /// `mechanical` when every window is, `test` when every window is test
    /// code, else `code`.
    pub class: String,
    /// Its removed and added lines, for names.
    pub(crate) lines: Vec<(u8, String)>,
}

impl Unit {
    pub fn to_json(&self) -> Value {
        json!({
            "key": self.key, "repo": self.repo, "path": self.path, "item": self.item,
            "hash": self.hash, "also": self.also, "windows": self.windows,
            "bytes": self.bytes, "class": self.class,
        })
    }
}

struct Part {
    repo: String,
    path: String,
    item: String,
    lines: Vec<(u8, String)>,
    moves: BTreeSet<usize>,
}

fn find(par: &mut BTreeMap<String, String>, x: &str) -> String {
    let mut x = x.to_string();
    loop {
        let p = par.get(&x).cloned().unwrap_or_else(|| x.clone());
        if p == x {
            return x;
        }
        let gp = par.get(&p).cloned().unwrap_or_else(|| p.clone());
        par.insert(x.clone(), gp.clone());
        x = gp;
    }
}

/// The units of a prepared change.
pub fn units(ev: &Evidence) -> Vec<Unit> {
    let mut parts: BTreeMap<String, Part> = BTreeMap::new();
    for f in &ev.files {
        collect(f, &mut parts);
    }
    // A file with no hunks (binary, renamed only) is one unit of its own.
    for w in &ev.windows {
        if w.items.is_empty() {
            let key = format!("{}#<file>", w.path);
            parts.entry(key).or_insert_with(|| Part {
                repo: w.repo.clone(),
                path: w.path.clone(),
                item: "<file>".into(),
                lines: Vec::new(),
                moves: BTreeSet::new(),
            });
        }
    }
    // The two ends of a move are one change.
    let mut par: BTreeMap<String, String> = BTreeMap::new();
    let mut by_move: BTreeMap<usize, Vec<String>> = BTreeMap::new();
    for (k, p) in &parts {
        for m in &p.moves {
            by_move.entry(*m).or_default().push(k.clone());
        }
    }
    for keys in by_move.values() {
        for k in &keys[1..] {
            let (a, b) = (find(&mut par, &keys[0]), find(&mut par, k));
            if a != b {
                par.insert(b, a);
            }
        }
    }
    let mut groups: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for k in parts.keys() {
        groups.entry(find(&mut par, k)).or_default().push(k.clone());
    }
    let windows: BTreeMap<&str, &crate::evidence::Window> =
        ev.windows.iter().map(|w| (w.id.as_str(), w)).collect();
    let mut out = Vec::new();
    for members in groups.values() {
        // Where the code is now names the unit: the member that added lines.
        let lead = members
            .iter()
            .max_by_key(|k| {
                (parts[*k].lines.iter().filter(|(t, _)| *t == b'+').count(), std::cmp::Reverse(*k))
            })
            .expect("a member");
        let p = &parts[lead];
        let mut text = String::new();
        let mut lines = Vec::new();
        for k in members {
            for (tag, l) in &parts[k].lines {
                text.push(*tag as char);
                text.push_str(l);
                text.push('\n');
                lines.push((*tag, l.clone()));
            }
        }
        let mut ws: Vec<String> = Vec::new();
        for w in &ev.windows {
            let hit = members.iter().any(|k| {
                let q = &parts[k];
                w.path == q.path
                    && (w.items.contains(&q.item) || (q.item == "<file>" && w.items.is_empty()))
            });
            if hit {
                ws.push(w.id.clone());
            }
        }
        let classes: Vec<&str> =
            ws.iter().filter_map(|w| windows.get(w.as_str())).map(|w| w.class.as_str()).collect();
        let class = if !classes.is_empty() && classes.iter().all(|c| MECHANICAL.contains(c)) {
            "mechanical"
        } else if !classes.is_empty() && classes.iter().all(|c| *c == "test") {
            "test"
        } else {
            "code"
        };
        out.push(Unit {
            key: lead.clone(),
            repo: p.repo.clone(),
            path: p.path.clone(),
            item: p.item.clone(),
            hash: digest::sha256_bytes(text.as_bytes())[..12].to_string(),
            also: members.iter().filter(|k| *k != lead).cloned().collect(),
            bytes: ws.iter().filter_map(|w| windows.get(w.as_str())).map(|w| w.text.len()).sum(),
            windows: ws,
            class: class.into(),
            lines,
        });
    }
    out.sort_by(|a, b| a.key.cmp(&b.key));
    out
}

fn collect(f: &FileDiff, parts: &mut BTreeMap<String, Part>) {
    for h in &f.hunks {
        for l in h.lines.iter().filter(|l| l.tag != b' ') {
            let item = if l.item.is_empty() { hunk_item(&h.header) } else { l.item.clone() };
            let part = parts.entry(format!("{}#{}", f.path, item)).or_insert_with(|| Part {
                repo: f.repo.clone(),
                path: f.path.clone(),
                item: item.clone(),
                lines: Vec::new(),
                moves: BTreeSet::new(),
            });
            part.lines.push((l.tag, l.text.clone()));
            if let Some(m) = l.moved {
                part.moves.insert(m);
            }
        }
    }
}

// ---- hints ---------------------------------------------------------------------

/// An edge between two units, or from a requirement: what links them and how.
#[derive(Clone, Debug, PartialEq)]
pub struct Edge {
    pub kind: &'static str,
    pub from: String,
    pub to: String,
    pub via: String,
}

impl Edge {
    pub fn to_json(&self) -> Value {
        json!({"kind": self.kind, "from": self.from, "to": self.to, "via": self.via})
    }
}

const DEFINES: [&str; 12] = [
    "fn",
    "struct",
    "enum",
    "trait",
    "type",
    "const",
    "static",
    "mod",
    "def",
    "class",
    "func",
    "macro_rules",
];
/// A name defined in more units than this is too common to link by.
const DEFINED_AT_MOST: usize = 2;
/// A name used in more units than this links too much.
const USED_AT_MOST: usize = 10;

pub(crate) fn idents(line: &str) -> Vec<&str> {
    line.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .filter(|t| !t.is_empty() && !t.as_bytes()[0].is_ascii_digit())
        .collect()
}

/// The names a unit's changed lines define (`fn name`, `struct Name`, …).
pub(crate) fn defined(u: &Unit) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for (_, l) in &u.lines {
        let ts = idents(l);
        for w in ts.windows(2) {
            if DEFINES.contains(&w[0]) && !DEFINES.contains(&w[1]) {
                out.insert(w[1].to_string());
            }
        }
    }
    out
}

/// The names a unit's changed lines use, four characters or more.
pub(crate) fn used(u: &Unit) -> BTreeSet<String> {
    u.lines
        .iter()
        .flat_map(|(_, l)| idents(l))
        .filter(|t| t.len() >= 4 && !DEFINES.contains(t))
        .map(str::to_string)
        .collect()
}

/// `uses`: B uses a name A defines; `tests`: the same, where B is test code.
/// Hints only: they order and group, they decide nothing.
pub fn hints(units: &[Unit]) -> Vec<Edge> {
    let defs: Vec<BTreeSet<String>> = units.iter().map(defined).collect();
    let uses: Vec<BTreeSet<String>> = units.iter().map(used).collect();
    let mut defined_in: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    for (i, d) in defs.iter().enumerate() {
        for n in d {
            defined_in.entry(n.as_str()).or_default().push(i);
        }
    }
    let mut users: BTreeMap<&str, usize> = BTreeMap::new();
    for u in &uses {
        for n in u {
            *users.entry(n.as_str()).or_default() += 1;
        }
    }
    let mut out = Vec::new();
    for (n, at) in &defined_in {
        if at.len() > DEFINED_AT_MOST || users.get(n).copied().unwrap_or(0) > USED_AT_MOST {
            continue;
        }
        for (j, u) in uses.iter().enumerate() {
            if u.contains(*n) && !defs[j].contains(*n) {
                for &i in at {
                    if i != j {
                        let kind = if units[j].class == "test" { "tests" } else { "uses" };
                        out.push(Edge {
                            kind,
                            from: units[i].key.clone(),
                            to: units[j].key.clone(),
                            via: (*n).to_string(),
                        });
                    }
                }
            }
        }
    }
    out.sort_by(|a, b| (a.kind, &a.from, &a.to, &a.via).cmp(&(b.kind, &b.from, &b.to, &b.via)));
    out.dedup();
    out
}

// ---- requirements -----------------------------------------------------------

// ---- links ----------------------------------------------------------------------

// ---- findings -------------------------------------------------------------------

/// Something RingFrame found without a model, which a judge has to answer.
#[derive(Clone, Debug, PartialEq)]
pub struct Finding {
    /// `untouched_path`, `no_link`, `scaffolding`, `unlinked` or
    /// `test_integrity`.
    pub kind: &'static str,
    pub requirements: Vec<String>,
    pub units: Vec<String>,
    /// The windows it concerns, when narrower than its units.
    pub windows: Vec<String>,
    pub detail: String,
}

impl Finding {
    pub fn to_json(&self) -> Value {
        json!({"kind": self.kind, "requirements": self.requirements, "units": self.units,
               "windows": self.windows, "detail": self.detail})
    }
}

fn scaffolding_in(u: &Unit) -> Vec<String> {
    let path = u.path.to_lowercase();
    let prints_ok =
        path.ends_with("main.rs") || path.contains("examples/") || path.contains("tests/");
    let mut out = Vec::new();
    let mut commented = 0;
    for (tag, l) in &u.lines {
        if *tag != b'+' {
            continue;
        }
        let t = l.trim();
        let comment = t.strip_prefix("//").or_else(|| t.strip_prefix('#')).map(str::trim);
        if let Some(c) = comment
            && (c.ends_with(';')
                || c.ends_with('{')
                || c.ends_with('}')
                || (c.contains('(') && c.ends_with(')')))
        {
            commented += 1;
            if commented == 3 {
                out.push(format!("commented-out code: `{t}`"));
            }
        } else {
            commented = 0;
        }
        let marker = ["TODO", "FIXME", "XXX"]
            .iter()
            .find(|m| t.split(|c: char| !c.is_ascii_alphanumeric()).any(|w| w == **m));
        if let Some(m) = marker {
            out.push(format!("{m}: `{t}`"));
        } else if t.contains("dbg!(")
            || t.contains("console.log(")
            || t.starts_with("print(")
            || (t.contains("println!(") && !prints_ok)
        {
            out.push(format!("debug output: `{t}`"));
        }
    }
    out
}

/// The findings of a view (spec §5).
pub fn findings(
    ev: &Evidence,
    units: &[Unit],
    reqs: &[Requirement],
    links: &Links,
) -> Vec<Finding> {
    let mut out = Vec::new();
    let touched = touched(ev, units);
    for r in reqs.iter().filter(|r| r.kind == "local") {
        out.extend(requirement_findings(r, &touched, links));
    }
    let added: BTreeSet<&str> =
        ev.files.iter().filter(|f| f.status == "added").map(|f| f.path.as_str()).collect();
    for u in units.iter().filter(|u| u.class != "mechanical") {
        let mut found = scaffolding_in(u);
        let name = u.path.rsplit('/').next().unwrap_or(&u.path).to_lowercase();
        if added.contains(u.path.as_str())
            && ["tmp", "scratch", "debug", "probe"].iter().any(|w| name.contains(w))
        {
            found.push(format!("a new file named like a probe: `{name}`"));
        }
        if !found.is_empty() {
            out.push(Finding {
                kind: "scaffolding",
                windows: vec![],
                requirements: vec![],
                units: vec![u.key.clone()],
                detail: found.join("; "),
            });
        }
    }
    let homed: BTreeSet<&str> = links.homes.iter().map(|l| l.unit.as_str()).collect();
    for u in units.iter().filter(|u| u.class != "mechanical" && !homed.contains(u.key.as_str())) {
        out.push(Finding {
            kind: "unlinked",
            windows: vec![],
            requirements: vec![],
            units: vec![u.key.clone()],
            detail: "no requirement shares a code name with it or names its path".into(),
        });
    }
    for f in &ev.integrity {
        let w = f["window"].as_str().unwrap_or_default();
        out.push(Finding {
            kind: "test_integrity",
            windows: vec![],
            requirements: vec![],
            units: units
                .iter()
                .filter(|u| u.windows.iter().any(|x| x == w))
                .map(|u| u.key.clone())
                .collect(),
            detail: format!(
                "{}: `{}` ({}:{})",
                f["kind"].as_str().unwrap_or_default(),
                f["text"].as_str().unwrap_or_default(),
                f["path"].as_str().unwrap_or_default(),
                f["line"]
            ),
        });
    }
    out
}

/// The paths a change touches. A file's old name counts as touched: a split,
/// a move out of it or a rename changed it, even when its lines now live
/// elsewhere.
fn touched<'a>(ev: &'a Evidence, units: &'a [Unit]) -> Vec<&'a str> {
    units
        .iter()
        .map(|u| u.path.as_str())
        .chain(units.iter().flat_map(|u| u.also.iter().map(|k| k.split('#').next().unwrap_or(k))))
        .chain(ev.files.iter().map(|f| f.path.as_str()))
        .chain(ev.files.iter().filter_map(|f| f.renamed_from.as_deref()))
        .collect()
}

/// A local requirement's own findings: every path it names is one the change
/// never touches, or no unit links to it.
fn requirement_findings<S: AsRef<str>>(
    r: &Requirement,
    touched: &[S],
    links: &Links,
) -> Vec<Finding> {
    let mut out = Vec::new();
    let untouched: Vec<&String> = r
        .paths
        .iter()
        .filter(|p| {
            !touched.iter().any(|t| names_path(&BTreeSet::from([(*p).clone()]), t.as_ref()))
        })
        .collect();
    if !r.paths.is_empty() && untouched.len() == r.paths.len() {
        out.push(Finding {
            kind: "untouched_path",
            windows: vec![],
            requirements: vec![r.id.clone()],
            units: vec![],
            detail: format!(
                "names {}, which the change never touches",
                untouched.iter().map(|p| format!("`{p}`")).collect::<Vec<_>>().join(", ")
            ),
        });
    }
    if links.evidence.get(&r.id).is_none_or(Vec::is_empty) {
        out.push(Finding {
            kind: "no_link",
            windows: vec![],
            requirements: vec![r.id.clone()],
            units: vec![],
            detail: "no unit of the change shares a code name with it or is in a path it names"
                .into(),
        });
    }
    out
}

// ---- requirements listed later --------------------------------------------------------

// ---- the view ---------------------------------------------------------------------

const VIEW_SCHEMA: &str = "ringframe.eval-changes/1";

/// The latest earlier view of any of these Asks, if one was published.
fn previous_view(ws: &Workspace, asks: &BTreeSet<String>) -> Option<(String, Value)> {
    let events = store::events(ws).ok()?;
    events.iter().rev().find_map(|e| {
        if e["type"] != "eval.opened" {
            return None;
        }
        let basis: BTreeSet<String> =
            crate::evaluate::basis_ids(&e["data"]["basis"]).into_iter().collect();
        let path = e["data"]["changes"]["path"].as_str()?;
        if basis.is_disjoint(asks) {
            return None;
        }
        let doc: Value =
            serde_json::from_slice(&std::fs::read(ws.rf_dir().join(path)).ok()?).ok()?;
        Some((e["id"].as_str()?.to_string(), doc))
    })
}

/// What an earlier view already judged: units unchanged, units changed
/// again, and the requirements they were evidence for (spec §5).
fn reuse(previous: Option<&(String, Value)>, units: &[Unit]) -> Value {
    let Some((id, doc)) = previous else {
        return json!({"previous": null, "unchanged": [], "changed_again": [], "stale_requirements": []});
    };
    let before: BTreeMap<&str, &str> = doc["units"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|u| Some((u["key"].as_str()?, u["hash"].as_str()?)))
        .collect();
    let mut unchanged = Vec::new();
    let mut again = BTreeSet::new();
    for u in units {
        match before.get(u.key.as_str()) {
            Some(h) if *h == u.hash => unchanged.push(u.key.clone()),
            Some(_) => {
                again.insert(u.key.clone());
            }
            None => {}
        }
    }
    let mut stale = BTreeSet::new();
    for l in doc["links"]["homes"].as_array().into_iter().flatten() {
        if again.contains(l["unit"].as_str().unwrap_or_default()) {
            stale.insert(l["requirement"].as_str().unwrap_or_default().to_string());
        }
    }
    for (req, ls) in doc["links"]["evidence"].as_object().into_iter().flatten() {
        if ls
            .as_array()
            .into_iter()
            .flatten()
            .any(|l| again.contains(l["unit"].as_str().unwrap_or_default()))
        {
            stale.insert(req.clone());
        }
    }
    json!({"previous": id, "unchanged": unchanged, "changed_again": again, "stale_requirements": stale})
}

/// Build the change DAG of a prepared change and publish the Eval's view of
/// it as `evals/<id>/changes.json`. Returns a summary for the brief and the
/// reference the opened event carries.
pub fn view(
    ws: &Workspace,
    eval_id: &str,
    ev: &Evidence,
    asks: &[Value],
    prompts: &[(String, String)],
    obligations: &[crate::documents::Obligation],
) -> Result<(Value, Value), EvalError> {
    let us = units(ev);
    let edges = hints(&us);
    let (reqs, mut names) = requirements(prompts, obligations);
    let unit_names = units_names(&mut names, &us);
    let ls = scored(&reqs, &names, &us, &unit_names);
    let fs = findings(ev, &us, &reqs, &ls);
    let ask_ids: BTreeSet<String> =
        asks.iter().filter_map(|a| a["ask_id"].as_str().map(str::to_string)).collect();
    let previous = previous_view(ws, &ask_ids);
    let reused = reuse(previous.as_ref(), &us);
    let doc = json!({
        "schema": VIEW_SCHEMA,
        "eval_id": eval_id,
        "repos": ev.repos.iter().map(|r| json!({"name": r.name, "anchor": r.anchor,
            "subject": r.subject()})).collect::<Vec<_>>(),
        "units": us.iter().map(Unit::to_json).collect::<Vec<_>>(),
        "edges": edges.iter().map(Edge::to_json).collect::<Vec<_>>(),
        "requirements": reqs.iter().map(Requirement::to_json).collect::<Vec<_>>(),
        "links": {
            "homes": ls.homes.iter().map(Link::to_json).collect::<Vec<_>>(),
            "evidence": ls.evidence.iter().map(|(k, v)| (k.clone(), Value::Array(v.iter().map(Link::to_json).collect())))
                .collect::<serde_json::Map<_, _>>(),
        },
        "findings": fs.iter().map(Finding::to_json).collect::<Vec<_>>(),
        "reuse": reused,
        // What requirements listed later are linked by, as these were.
        "linking": {
            "code": names.code,
            "units": us.iter().zip(&unit_names).map(|(u, n)| (u.key.clone(), json!(n)))
                .collect::<serde_json::Map<_, _>>(),
            "touched": touched(ev, &us),
        },
    });
    let mut bytes = store::canonical(&doc);
    bytes.push(b'\n');
    let reference =
        store::publish(ws, &format!("evals/{eval_id}/changes.json"), &bytes, "eval_changes")?;
    let mut by_kind: BTreeMap<&str, usize> = BTreeMap::new();
    for f in &fs {
        *by_kind.entry(f.kind).or_default() += 1;
    }
    let summary = json!({
        "units": us.len(), "requirements": reqs.len(),
        "homed": ls.homes.len(), "findings": by_kind,
        "reuse": {"unchanged": reused["unchanged"].as_array().map_or(0, Vec::len),
                  "changed_again": reused["changed_again"].as_array().map_or(0, Vec::len),
                  "stale_requirements": reused["stale_requirements"].as_array().map_or(0, Vec::len)},
        "changes": reference,
    });
    Ok((summary, reference))
}
