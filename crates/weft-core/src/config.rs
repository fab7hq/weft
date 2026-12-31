//! `~/.fab7/weft/config.toml`: where each RingFrame act goes, how an Eval is
//! split across harnesses, and RingFrame's overrides.
//!
//! One set for the machine: every project on it uses these. Weft ships no
//! model tiers: a role Weft sets nothing for runs on its plugin's own.
//!
//! A project could have tables of its own once (`[projects."<path>"]`). None
//! is applied; [`Config::retired`] says what each held.

use std::collections::BTreeMap;

use serde_json::{Map, Value};

use crate::eval_stages::DEBATE_ROLES;
use crate::routing::{ACTS, Routing};
use crate::steps::{Changed, Rule, Step};
use crate::voice::By;

/// What `weft --serve` writes when there is no file, and never again.
pub const STARTING: &str = r#"# Weft: where each RingFrame act goes, how an Eval is split, and RingFrame
# overrides. Weft's Settings change it at once; an edit by hand applies when a
# project opens.

# name = "Studio"              # what Weft and your devices call this machine:
#                              # its system's own name unless set
# notify = false               # no notification when an agent needs you
# turbo = true                 # agents run with every permission granted and no
#                              # question asked: each harness's `turbo` flag, from
#                              # its Weft harness file, which says what else it drops.

# [harnesses.<harness>]        # this machine: set from Weft's Updates
# program = "/path/to/it"      # where its program is, when it is not on PATH

# [remote]                     # Weft from your phone at weft.getfab7.com: Remote
# enabled = true               # set when you turn it on or off there
# tunnel = "cloudflared"       # the tunnel you picked there, by its tool file
# program = "/path/to/it"      # where its program is, when it is not on PATH

# [service]                    # Weft's own service on this machine: Start at login
# start_at_login = true        # start Weft when you log in, and again if it stops

# [sessions]                   # this machine's
# keep_days = 7                # an ended session quiet this many days is archived,
#                              # unless its work is not sealed; 0 keeps them all

# [files]                      # Weft's copies of the files sent with a message
# keep_days = 7                # one this old is deleted, unless its message
#                              # still waits; 0 keeps them all

[routing]                      # each act optional
# ask  = "<harness>"          # a harness, as its harness file is named
# eval = "<harness>"
# seal = "<harness>"

[eval.debate]                  # Weft gathers the Eval itself; the debate goes here
# harness = "<harness>"        # where every role runs, unless it names its own
# read     = { harness = "<harness>", model = "<model>", effort = "medium" }
# question = { model = "<model>", effort = "medium" }

# [voice]                      # who reads what you say: set in Settings
# by = "service"               # this computer, unless set
# address = "https://api.openai.com/v1"
# model = "gpt-transcribe"     # its key is kept apart, in voice/key

# [steps.plan]                 # a step of the message field's ring: brainstorm,
#                              # plan, implement or review. Set in Settings
# rules = [{ text = "Keep it short.", on = true }]     # replaces fab7's own list whole
# commands = { "<harness>" = "/plan" }                 # what goes before your message

[ringframe]                    # RingFrame overrides, in RingFrame's keys
# [ringframe.deltas."practices/software-development"]
# ...
# [ringframe.eval]             # what an Eval's readers must not do; replaces
# deny = ["Push to any remote."]   # RingFrame's own list whole, [] denies nothing
"#;

/// What the person said about one harness on this machine: where its
/// program is, when it is not on `PATH`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Choice {
    pub program: Option<String>,
}

/// `[remote]`: Weft from another device (remote.md D9). This machine's only.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Remote {
    /// The daemon keeps `weft remote` running.
    pub enabled: bool,
    /// The tunnel adapter chosen: a tool file's name.
    pub tunnel: Option<String>,
    /// Where its program is, when it is not on `PATH`.
    pub program: Option<String>,
}

/// What one project's own tables said, from when a project had some.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize)]
pub struct Retired {
    pub project: String,
    /// The harnesses that read its Evals, when it named any.
    pub readers: Vec<String>,
    /// What its Evals' readers must not do, when it said.
    pub deny: Option<Vec<String>>,
    /// Each of its Seals was noted in its Git.
    pub git_note: bool,
    /// Every other key it set, by its path.
    pub other: Vec<String>,
}

/// The file as read.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Config {
    /// `[harnesses.<id>]`, for this machine only.
    harnesses: BTreeMap<String, Choice>,
    routing: Map<String, Value>,
    eval: Map<String, Value>,
    ringframe: Map<String, Value>,
    turbo: bool,
    /// Projects' own tables still in the file. None is applied.
    pub retired: Vec<Retired>,
    /// There is a file, and it could not be read: nothing in it applies.
    pub unreadable: bool,
    /// Harness names Weft does not know. What names one is not routed.
    pub unknown: Vec<String>,
    /// Tables, acts, stages, roles and keys Weft does not know.
    pub ignored: Vec<String>,
    /// The files this one replaced, found beside it and not read.
    pub leftover: Vec<String>,
    /// `notify = false`: no terminal notification when an agent needs you.
    quiet: bool,
    /// `name = "…"`: what Weft and the person's devices call this machine.
    name: Option<String>,
    remote: Remote,
    /// `[service] start_at_login`: Weft starts when the person logs in. Off
    /// unless turned on; Remote never turns it on.
    start_at_login: bool,
    /// `[sessions] keep_days`, when set.
    keep_days: Option<u64>,
    /// `[files] keep_days`, when set.
    keep_files_days: Option<u64>,
    /// `[steps.<step>]`.
    steps: BTreeMap<Step, Changed>,
    /// `[voice]`.
    voice: crate::voice::Set,
}

/// How many days an ended session is kept listed, and a file that was sent
/// is kept, when nothing says.
pub const KEEP_DAYS: u64 = 7;

/// Parse the file. Nothing readable is nothing set, which is how Weft behaves
/// without one.
pub fn read(text: &str, known: &crate::harness::Harnesses) -> Config {
    let known: Vec<&str> = known.iter().map(|h| h.name.as_str()).collect();
    let mut c = Config::default();
    let parsed = text.parse::<toml::Table>().ok().and_then(|t| serde_json::to_value(t).ok());
    let Some(Value::Object(file)) = parsed else {
        c.unreadable = true;
        return c;
    };
    c.tables(&file, &known);
    for (path, t) in file.get("projects").and_then(Value::as_object).into_iter().flatten() {
        match t.as_object() {
            Some(t) => c.retired.push(retired(path, t)),
            None => c.ignored.push(format!("projects.\"{path}\"")),
        }
    }
    c.unknown.sort();
    c.ignored.sort();
    c
}

/// What a project's own tables said, sorted for the person to read.
fn retired(project: &str, tables: &Map<String, Value>) -> Retired {
    let mut out = Retired { project: project.to_string(), ..Default::default() };
    let mut routed = None;
    for (path, value) in leaves("", tables) {
        let role = path.strip_prefix("eval.debate.").and_then(|r| r.strip_suffix(".harness"));
        match (path.as_str(), value) {
            ("routing.eval", Value::String(h)) => routed = Some(h.clone()),
            ("eval.debate.harness", Value::String(h)) => out.readers.insert(0, h.clone()),
            (_, Value::String(h)) if role.is_some() => out.readers.push(h.clone()),
            ("ringframe.eval.deny", Value::Array(rules)) => {
                let rules = rules.iter().filter_map(|r| r.as_str().map(str::to_string));
                out.deny = Some(rules.collect());
            }
            ("export.git_note", Value::Bool(on)) => out.git_note = *on,
            _ => out.other.push(path),
        }
    }
    // The debate's own harness wins over the act's.
    let debate = tables.get("eval").and_then(|e| e["debate"]["harness"].as_str());
    out.readers.splice(0..0, routed.filter(|_| debate.is_none()));
    out.readers.dedup();
    out
}

/// What changes for each project whose own settings stop, as a person reads
/// it: a row's name and its sentence. `reads` and `never` are the machine's,
/// and `title` a harness's name in words.
pub fn what_stops(
    retired: &[Retired],
    reads: Option<&str>,
    never: &[String],
    title: &dyn Fn(&str) -> String,
) -> Vec<(String, String)> {
    use crate::words::{fill, word};
    let reads_now = reads.map_or(word("desktop.settings.where_eval_runs").to_string(), title);
    let mut rows = Vec::new();
    for r in retired {
        let project = r.project.rsplit('/').next().unwrap_or(&r.project);
        let mut row = |name: &str, said: &str, with: &[(&str, &str)]| {
            let with = [&[("project", project)], with].concat();
            rows.push((word(name).to_string(), fill(said, &with)));
        };
        if r.readers.iter().any(|h| Some(h.as_str()) != reads) {
            let from = r.readers.iter().map(|h| title(h)).collect::<Vec<_>>().join(", ");
            let with = [("from", from.as_str()), ("to", &reads_now)];
            row("settings.eval.read_by", "settings.review.reads", &with);
        }
        let own = r.deny.iter().flatten().filter(|rule| !never.contains(rule));
        let own: Vec<String> = own.map(|rule| format!("“{rule}”")).collect();
        if !own.is_empty() {
            row("settings.review.never", "settings.review.had", &[("rules", &own.join(", "))]);
        }
        if r.git_note {
            row("settings.review.notes", "settings.review.noted", &[]);
        }
        if !r.other.is_empty() {
            row("settings.review.other", "settings.review.set", &[("keys", &r.other.join(", "))]);
        }
    }
    rows
}

/// Every key that holds a value, by its path through the tables.
fn leaves<'a>(at: &str, tables: &'a Map<String, Value>) -> Vec<(String, &'a Value)> {
    let each = tables.iter().flat_map(|(key, value)| match value {
        Value::Object(inner) => leaves(&format!("{at}{key}."), inner),
        _ => vec![(format!("{at}{key}"), value)],
    });
    each.collect()
}

/// `config.toml` without any project's own tables, the rest as it was, with
/// the comments above and below them.
pub fn without_projects(text: &str) -> Result<String, String> {
    let doc = toml_edit::Document::parse(text)
        .map_err(|e| format!("config.toml could not be read: {e}"))?;
    let mut spans = Vec::new();
    if let Some(projects) = doc.get("projects") {
        headed(projects, &mut spans);
    }
    spans.sort_by_key(|s| std::cmp::Reverse(s.start));
    let mut out = text.to_string();
    for span in spans {
        let line_end = out[span.end..].find('\n').map_or(out.len(), |n| span.end + n + 1);
        out.replace_range(span.start..line_end, "");
    }
    // One written with no header of its own.
    let out = edit(&out, &["projects"], None)?;
    let rest = |text: &str| {
        let mut table: toml::Table = text.parse().ok()?;
        table.remove("projects");
        Some(table)
    };
    if rest(&out) != rest(text) {
        return Err("config.toml could not be edited safely: take out `projects` by hand".into());
    }
    Ok(out)
}

/// Where each table with a header of its own is in the text: from its header
/// to its last value.
fn headed(item: &toml_edit::Item, out: &mut Vec<std::ops::Range<usize>>) {
    let Some(table) = item.as_table() else { return };
    if let Some(header) = table.span().filter(|_| !table.is_implicit() && !table.is_dotted()) {
        out.push(header.start..header.end.max(last_value(table)));
    }
    table.iter().for_each(|(_, inner)| headed(inner, out));
}

/// Where the last value under this table's own header ends.
fn last_value(table: &toml_edit::Table) -> usize {
    let ends = table.iter().map(|(_, item)| match item.as_table() {
        Some(inner) if inner.is_dotted() => last_value(inner),
        Some(_) => 0,
        None => item.span().map_or(0, |s| s.end),
    });
    ends.max().unwrap_or(0)
}

impl Config {
    /// Where the person said this harness's program is, when they did.
    pub fn program(&self, harness: &str) -> Option<&str> {
        self.harnesses.get(harness).and_then(|c| c.program.as_deref())
    }

    /// What the person changed of a step, when they did.
    pub fn step(&self, step: Step) -> Option<&Changed> {
        self.steps.get(&step)
    }

    pub fn remote(&self) -> &Remote {
        &self.remote
    }

    /// Whether Weft's own service starts it at login.
    pub fn start_at_login(&self) -> bool {
        self.start_at_login
    }

    /// Who reads what the person says, and where the service is.
    pub fn voice(&self) -> &crate::voice::Set {
        &self.voice
    }

    /// How many days an ended, quiet session stays listed before it is
    /// archived; 0 keeps every one.
    pub fn keep_days(&self) -> u64 {
        self.keep_days.unwrap_or(KEEP_DAYS)
    }

    /// How many days Weft's copy of a file sent with a message is kept; 0
    /// keeps every one.
    pub fn keep_files_days(&self) -> u64 {
        self.keep_files_days.unwrap_or(KEEP_DAYS)
    }
}

/// `config.toml` with `[service] start_at_login` set, the rest as it was.
pub fn set_start_at_login(text: &str, on: bool) -> Result<String, String> {
    set(text, &["service"], "start_at_login", &Value::Bool(on))
}

/// `config.toml` with `[remote] enabled` set, the rest as it was.
pub fn set_remote(text: &str, enabled: bool) -> Result<String, String> {
    set(text, &["remote"], "enabled", &Value::Bool(enabled))
}

/// `config.toml` with `[remote] tunnel` set to the adapter chosen,
/// the rest as it was.
pub fn set_tunnel(text: &str, tunnel: &str) -> Result<String, String> {
    set(text, &["remote"], "tunnel", &Value::String(tunnel.into()))
}

/// `config.toml` with `[remote] program` set to where Weft installed the
/// tunnel's program, the rest as it was.
pub fn set_program(text: &str, path: &str) -> Result<String, String> {
    set(text, &["remote"], "program", &Value::String(path.into()))
}

/// `config.toml` with one key of `[harnesses.<harness>]` set, the rest of the
/// file as the person wrote it, comments included (see [`edit`]).
pub fn set_harness(text: &str, harness: &str, key: &str, value: &Value) -> Result<String, String> {
    set(text, &["harnesses", harness], key, value)
}

/// One key of the table at `section` set, as [`edit`] says.
fn set(text: &str, section: &[&str], key: &str, value: &Value) -> Result<String, String> {
    let path: Vec<&str> = section.iter().copied().chain([key]).collect();
    edit(text, &path, Some(value))
}

/// `config.toml` with the value at `path` (its tables, then the key) set, or
/// taken out when `value` is `None` along with any table that leaves empty and
/// that carries no comment of its own. Every other line stays as the person
/// wrote it, comments included; a table that is not there is added. The result
/// is read back before it is handed over: a value that did not land, or a file
/// this cannot edit safely, is an error, and the person edits it.
pub fn edit(text: &str, path: &[&str], value: Option<&Value>) -> Result<String, String> {
    let shown = path.join(".");
    let (key, tables) = path.split_last().ok_or("nothing to set")?;
    let mut doc: toml_edit::DocumentMut = text
        .parse()
        .map_err(|e| format!("config.toml could not be read ({e}); set `{shown}` by hand"))?;
    match value {
        Some(value) => {
            let mut table: &mut dyn toml_edit::TableLike = doc.as_table_mut();
            for part in tables {
                // A table that is not there goes at the end of the file.
                let mut implicit = toml_edit::Table::new();
                implicit.set_implicit(true);
                implicit.set_position(Some(isize::MAX));
                table = table
                    .entry(part)
                    .or_insert(toml_edit::Item::Table(implicit))
                    .as_table_like_mut()
                    .ok_or_else(|| {
                        format!(
                            "config.toml sets `{part}` some other way; set `{shown}` there by hand"
                        )
                    })?;
            }
            table.insert(key, toml_edit::Item::Value(toml_value(value)?));
        }
        None => take_out(doc.as_table_mut(), path),
    }
    let out = doc.to_string();
    let parsed: toml::Table = out.parse().map_err(|e| {
        format!("config.toml could not be edited safely ({e}); set `{shown}` by hand")
    })?;
    let parsed = serde_json::to_value(parsed).map_err(|e| e.to_string())?;
    let got = path.iter().try_fold(&parsed, |v, part| v.get(*part));
    if got != value {
        return Err(format!("config.toml sets `{shown}` some other way; set it there by hand"));
    }
    Ok(out)
}

/// A JSON value as TOML writes it: objects inline, so a key stays one line.
fn toml_value(value: &Value) -> Result<toml_edit::Value, String> {
    Ok(match value {
        Value::String(s) => s.as_str().into(),
        Value::Bool(b) => (*b).into(),
        Value::Number(n) => match n.as_i64() {
            Some(i) => i.into(),
            None => {
                n.as_f64().ok_or_else(|| format!("{n} is not a number config.toml keeps"))?.into()
            }
        },
        Value::Array(items) => {
            let mut array = toml_edit::Array::new();
            for item in items {
                array.push(toml_value(item)?);
            }
            toml_edit::Value::Array(array)
        }
        Value::Object(map) => {
            let mut table = toml_edit::InlineTable::new();
            for (k, v) in map {
                table.insert(k, toml_value(v)?);
            }
            toml_edit::Value::InlineTable(table)
        }
        Value::Null => return Err("config.toml has no null: leave the key out instead".into()),
    })
}

/// The key at `path` taken out, and each table on the way that it leaves empty,
/// unless the table's header carries a comment (the starting file's do).
fn take_out(table: &mut dyn toml_edit::TableLike, path: &[&str]) {
    let Some((first, rest)) = path.split_first() else { return };
    if rest.is_empty() {
        table.remove(first);
        return;
    }
    let Some(inner) = table.get_mut(first) else { return };
    let keep = match inner {
        toml_edit::Item::Table(t) => {
            take_out(t, rest);
            !t.is_empty() || commented(t)
        }
        toml_edit::Item::Value(toml_edit::Value::InlineTable(t)) => {
            take_out(t, rest);
            !t.is_empty()
        }
        _ => true,
    };
    if !keep {
        table.remove(first);
    }
}

fn commented(table: &toml_edit::Table) -> bool {
    let decor = table.decor();
    [decor.prefix(), decor.suffix()]
        .into_iter()
        .flatten()
        .any(|raw| raw.as_str().is_some_and(|s| s.contains('#')))
}

/// A harness Weft supports, or the name reported as unknown.
fn harness<'a>(name: &'a Value, at: &str, known: &[&str], c: &mut Config) -> Option<&'a str> {
    match name.as_str() {
        Some(h) if known.contains(&h) => Some(h),
        Some(h) => {
            c.unknown.push(format!("{at}: {h}"));
            None
        }
        None => {
            c.ignored.push(at.to_string());
            None
        }
    }
}

impl Config {
    /// Whether Weft tells the person, through the terminal, when an agent
    /// they are not looking at needs them. On unless one line turns it off.
    pub fn notify(&self) -> bool {
        !self.quiet
    }

    /// What the person named this machine in Settings, when they did: else
    /// it goes by its system's own name.
    pub fn name(&self) -> Option<&str> {
        self.name.as_deref()
    }

    /// Whether agents Weft starts run in turbo mode: off unless one line
    /// turns it on.
    pub fn turbo(&self) -> bool {
        self.turbo
    }

    /// The file's tables, keeping what Weft knows and reporting the rest.
    fn tables(&mut self, t: &Map<String, Value>, known: &[&str]) {
        for (key, value) in t {
            let here = key.clone();
            match (key.as_str(), value) {
                ("routing", Value::Object(acts)) => {
                    for (act, name) in acts {
                        let path = format!("{here}.{act}");
                        if !ACTS.contains(&act.as_str()) {
                            self.ignored.push(path);
                        } else if let Some(h) = harness(name, &path, known, self) {
                            self.routing.insert(act.clone(), Value::from(h));
                        }
                    }
                }
                ("eval", Value::Object(stages)) => {
                    for (stage, body) in stages {
                        let path = format!("{here}.{stage}");
                        // The gather is Weft's own now; only the debate is routed.
                        let roles: &[&str] = match stage.as_str() {
                            "debate" => &DEBATE_ROLES,
                            _ => {
                                self.ignored.push(path);
                                continue;
                            }
                        };
                        let kept = self.stage(body, roles, &path, known);
                        if !kept.is_empty() {
                            self.eval.insert(stage.clone(), Value::Object(kept));
                        }
                    }
                }
                ("ringframe", Value::Object(r)) => self.ringframe = r.clone(),
                ("notify", Value::Bool(on)) => self.quiet = !on,
                ("name", Value::String(n)) => {
                    self.name = Some(n.trim().to_string()).filter(|n| !n.is_empty())
                }
                ("turbo", Value::Bool(on)) => self.turbo = *on,
                ("projects", Value::Object(_)) => {}
                ("remote", Value::Object(r)) => {
                    for (k, v) in r {
                        match (k.as_str(), v) {
                            ("enabled", Value::Bool(on)) => self.remote.enabled = *on,
                            ("tunnel", Value::String(t)) if !t.is_empty() => {
                                self.remote.tunnel = Some(t.clone())
                            }
                            // Emptied when another tunnel is chosen: none.
                            ("program", Value::String(p)) => {
                                self.remote.program = Some(p.clone()).filter(|p| !p.is_empty())
                            }
                            _ => self.ignored.push(format!("{here}.{k}")),
                        }
                    }
                }
                ("steps", Value::Object(steps)) => {
                    for (id, body) in steps {
                        let path = format!("{here}.{id}");
                        match (Step::of(id), body) {
                            (Some(step), Value::Object(body)) => self.step_set(step, body, &path),
                            _ => self.ignored.push(path),
                        }
                    }
                }
                ("sessions", Value::Object(t)) => {
                    for (k, v) in t {
                        match (k.as_str(), v.as_u64()) {
                            ("keep_days", Some(days)) => self.keep_days = Some(days),
                            _ => self.ignored.push(format!("{here}.{k}")),
                        }
                    }
                }
                ("files", Value::Object(t)) => {
                    for (k, v) in t {
                        match (k.as_str(), v.as_u64()) {
                            ("keep_days", Some(days)) => self.keep_files_days = Some(days),
                            _ => self.ignored.push(format!("{here}.{k}")),
                        }
                    }
                }
                ("voice", Value::Object(t)) => {
                    for (k, v) in t {
                        let said = v.as_str().map(str::trim).filter(|v| !v.is_empty());
                        match (k.as_str(), said) {
                            ("by", Some("computer")) => self.voice.by = By::Computer,
                            ("by", Some("service")) => self.voice.by = By::Service,
                            ("model", Some(m)) => self.voice.model = m.into(),
                            ("address", Some(a)) if crate::voice::address(a).is_some() => {
                                self.voice.address = crate::voice::address(a).unwrap_or_default()
                            }
                            _ => self.ignored.push(format!("{here}.{k}")),
                        }
                    }
                }
                ("service", Value::Object(t)) => {
                    for (k, v) in t {
                        match (k.as_str(), v) {
                            ("start_at_login", Value::Bool(on)) => self.start_at_login = *on,
                            _ => self.ignored.push(format!("{here}.{k}")),
                        }
                    }
                }
                ("harnesses", Value::Object(hs)) => {
                    for (name, body) in hs {
                        let path = format!("{here}.{name}");
                        if !known.contains(&name.as_str()) {
                            self.unknown.push(path);
                            continue;
                        }
                        let mut choice = Choice::default();
                        for (k, v) in body.as_object().into_iter().flatten() {
                            match (k.as_str(), v) {
                                ("program", Value::String(p)) if !p.is_empty() => {
                                    choice.program = Some(p.clone())
                                }
                                _ => self.ignored.push(format!("{path}.{k}")),
                            }
                        }
                        self.harnesses.insert(name.clone(), choice);
                    }
                }
                _ => self.ignored.push(here),
            }
        }
    }

    /// A step's rules, and its command for each harness. One of a harness
    /// there is no file for is kept for when there is.
    fn step_set(&mut self, step: Step, body: &Map<String, Value>, at: &str) {
        let mut changed = Changed::default();
        for (key, value) in body {
            match (key.as_str(), value) {
                ("rules", rules) => match serde_json::from_value::<Vec<Rule>>(rules.clone()) {
                    Ok(rules) if one_line(&rules) => changed.rules = Some(rules),
                    _ => self.ignored.push(format!("{at}.rules")),
                },
                ("commands", Value::Object(all)) => {
                    for (harness, command) in all {
                        match command.as_str().filter(|c| !c.contains('\n')) {
                            Some(c) => {
                                _ = changed.commands.insert(harness.clone(), c.trim().into())
                            }
                            None => self.ignored.push(format!("{at}.commands.{harness}")),
                        }
                    }
                }
                _ => self.ignored.push(format!("{at}.{key}")),
            }
        }
        self.steps.insert(step, changed);
    }

    /// A stage's `harness` and each of its roles' `harness`, `model` and
    /// `effort`.
    fn stage(
        &mut self,
        body: &Value,
        roles: &[&str],
        at: &str,
        known: &[&str],
    ) -> Map<String, Value> {
        let mut kept = Map::new();
        let Some(body) = body.as_object() else {
            self.ignored.push(at.to_string());
            return kept;
        };
        for (key, value) in body {
            let path = format!("{at}.{key}");
            let key = &key.to_string();
            if key == "harness" {
                if let Some(h) = harness(value, &path, known, self) {
                    kept.insert(key.clone(), Value::from(h));
                }
            } else if key == "judges" {
                match value.as_u64().filter(|n| *n >= 1) {
                    Some(n) => {
                        kept.insert(key.clone(), Value::from(n));
                    }
                    None => self.ignored.push(path),
                }
            } else if !roles.contains(&key.as_str()) || !value.is_object() {
                self.ignored.push(path);
            } else {
                let mut settings = Map::new();
                for (k, v) in value.as_object().into_iter().flatten() {
                    if k == "harness" {
                        if let Some(h) = harness(v, &format!("{path}.{k}"), known, self) {
                            settings.insert(k.clone(), Value::from(h));
                        }
                    } else if ["model", "effort"].contains(&k.as_str())
                        && v.as_str().is_some_and(|v| !v.is_empty())
                    {
                        settings.insert(k.clone(), v.clone());
                    } else {
                        self.ignored.push(format!("{path}.{k}"));
                    }
                }
                kept.insert(key.clone(), Value::Object(settings));
            }
        }
        kept
    }

    /// Routing and Eval delegation.
    pub fn routing(&self) -> Routing {
        let by_act = self.routing.iter();
        Routing {
            by_act: by_act
                .filter_map(|(act, h)| Some((act.clone(), h.as_str()?.to_string())))
                .collect(),
            unknown: self.unknown.clone(),
            ignored: self.ignored.clone(),
            leftover: self.leftover.clone(),
            eval_stages: (!self.eval.is_empty()).then(|| Value::Object(self.eval.clone())),
        }
    }

    /// The configuration layer RingFrame reads, as `--override` takes it, or
    /// `None` when nothing is overridden. A `'` is written as JSON's
    /// `\u0027`, so the value is always one single-quoted shell word.
    pub fn ringframe_override(&self) -> Option<String> {
        let layer = serde_json::json!([{"layer": "weft", "ringframe": self.ringframe}]);
        (!self.ringframe.is_empty()).then(|| layer.to_string().replace('\'', "\\u0027"))
    }
}

/// A rule is one line, with something in it.
fn one_line(rules: &[Rule]) -> bool {
    rules.iter().all(|r| !r.text.trim().is_empty() && !r.text.contains('\n'))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read_(text: &str) -> Config {
        read(text, &crate::harness::fixture::harnesses())
    }
    use serde_json::json;

    fn at(text: &str) -> Routing {
        read_(text).routing()
    }

    /// A project's own tables, from an earlier Weft: said, and none applied.
    #[test]
    fn a_projects_own_tables_are_said_and_never_applied() {
        let machine = "[routing]\neval = \"claude-code\"\n\n[ringframe.eval]\ndeny = [\"Push.\"]\n";
        let text = format!(
            "{machine}\n[projects.\"/w/a\"]\nturbo = true\nrouting = {{ ask = \"codex\", eval = \"codex\" }}\n\
             export = {{ git_note = true }}\n\n[projects.\"/w/a\".ringframe.eval]\ndeny = []\n\n\
             [projects.\"/w/b\"]\nrouting = {{ eval = \"codex\" }}\n\n[projects.\"/w/b\".eval.debate]\n\
             harness = \"grok\"\nread = {{ harness = \"codex\", effort = \"high\" }}\n"
        );
        let c = read_(&text);
        assert_eq!(c.routing(), read_(machine).routing());
        assert_eq!(c.ringframe_override(), read_(machine).ringframe_override());
        assert!(!c.turbo());
        assert_eq!(
            c.retired,
            [
                Retired {
                    project: "/w/a".into(),
                    readers: vec!["codex".into()],
                    deny: Some(vec![]),
                    git_note: true,
                    other: vec!["routing.ask".into(), "turbo".into()],
                },
                Retired {
                    project: "/w/b".into(),
                    readers: vec!["grok".into(), "codex".into()],
                    other: vec!["eval.debate.read.effort".into()],
                    ..Default::default()
                },
            ]
        );
        assert_eq!(read_("projects = 3\n").ignored, ["projects"]);
    }

    #[test]
    fn a_person_is_told_what_stops_with_each_projects_own_settings() {
        let docs = Retired {
            project: "/w/docs".into(),
            readers: vec!["codex".into()],
            deny: Some(vec!["Changes a file".into(), "Opens .env files".into()]),
            other: vec!["eval.debate.read.effort".into()],
            ..Default::default()
        };
        let weft = Retired {
            project: "/w/weft".into(),
            readers: vec!["claude".into()],
            git_note: true,
            ..Default::default()
        };
        let title = |h: &str| if h == "codex" { "Codex" } else { "Claude Code" }.to_string();
        let never = ["Changes a file".to_string()];
        let rows = what_stops(&[docs.clone(), weft], Some("claude"), &never, &title);
        let rows: Vec<(&str, &str)> = rows.iter().map(|(n, s)| (n.as_str(), s.as_str())).collect();
        assert_eq!(
            rows,
            [
                ("Read by", "docs was read by Codex. Claude Code reads it now."),
                (
                    "Eval never",
                    "docs had “Opens .env files”. Add it above to keep it, for every project."
                ),
                ("Also stopped", "docs set eval.debate.read.effort."),
                ("Git notes", "weft added one to every Seal. Now you tick it on each Seal."),
            ]
        );
        let own = what_stops(&[docs], None, &never, &title);
        assert_eq!(own[0].1, "docs was read by Codex. The agent’s own app reads it now.");
    }

    #[test]
    fn taking_out_the_projects_tables_leaves_every_other_byte() {
        let before =
            "# mine\nturbo = true   # all\n\n[projects.\"/w/a\".routing]\neval = \"codex\"\n\n";
        let after = "[routing]   # who\neval = \"codex\"\nstrange = 1\n";
        let out = without_projects(&format!("{before}{after}")).unwrap();
        assert_eq!(out, format!("# mine\nturbo = true   # all\n\n\n{after}"));
        assert_eq!(without_projects(after).unwrap(), after);
        assert!(without_projects("not = toml = here").is_err());

        let commented =
            "# above\n[projects.\"/w/a\"]   # a\nturbo = true   # on\n\n# below\n[routing]\n";
        assert_eq!(without_projects(commented).unwrap(), "# above\n\n# below\n[routing]\n");
        let nested = "[projects.\"/w/a\".eval.debate]\nread = {\n  effort = \"low\" }\n[projects.\"/w/a\"]\n\
                      turbo = true\n[routing]\n[projects.\"/w/b\"]\n# last\n";
        assert_eq!(without_projects(nested).unwrap(), "[routing]\n# last\n");
        let dotted = "[projects.\"/w/a\"]\neval.debate.judges = 2\nturbo = true\n[routing]\n";
        assert_eq!(without_projects(dotted).unwrap(), "[routing]\n");
        let inline = "projects.\"/w/a\".turbo = true\nturbo = true\n";
        assert_eq!(without_projects(inline).unwrap(), "turbo = true\n");
    }

    #[test]
    fn a_file_that_cannot_be_read_says_so() {
        assert!(read_("not = toml = here").unreadable);
        assert!(!read_("").unreadable && !read_(STARTING).unreadable);
    }

    #[test]
    fn an_empty_program_is_none_and_not_a_mistake() {
        let c = read("[remote]\ntunnel = \"other\"\nprogram = \"\"\n", &Default::default());
        assert_eq!(c.remote().program, None);
        assert!(c.ignored.is_empty(), "{:?}", c.ignored);
    }

    #[test]
    fn a_harness_s_program_and_skip_are_this_machine_s_and_edited_in_place() {
        let text = "# mine\nturbo = true\n\n[harnesses.codex]\n# where it lives\n\n[routing]\neval = \"codex\"\n";
        assert_eq!(read_(text).program("codex"), None);
        // Added inside its section; every other line is as it was.
        let out = set_harness(text, "codex", "program", &json!("/opt/codex/bin/codex")).unwrap();
        assert_eq!(
            out,
            "# mine\nturbo = true\n\n[harnesses.codex]\nprogram = \"/opt/codex/bin/codex\"\n# where it lives\n\n[routing]\neval = \"codex\"\n"
        );
        assert_eq!(read_(&out).program("codex"), Some("/opt/codex/bin/codex"));
        // Replaced where it is; a section that is not there is added at the end.
        let again = set_harness(&out, "codex", "program", &json!("/usr/bin/codex")).unwrap();
        assert_eq!(read_(&again).program("codex"), Some("/usr/bin/codex"));
        assert_eq!(again.matches("program =").count(), 1);
        let added = set_harness(text, "claude-code", "program", &json!("/x/claude")).unwrap();
        assert!(added.ends_with("\n[harnesses.claude-code]\nprogram = \"/x/claude\"\n"), "{added}");
        assert_eq!(read_(&added).routing(), read_(text).routing());
        // A harness written inline is edited where it is; one that is not a
        // table at all is the person's to edit.
        let inline = "harnesses = { codex = { program = \"/x\" } }\n";
        let edited = set_harness(inline, "codex", "program", &json!("/y")).unwrap();
        assert_eq!(edited, "harnesses = { codex = { program = \"/y\" } }\n");
        assert!(set_harness("harnesses = \"codex\"\n", "codex", "program", &json!("/y")).is_err());
        assert_eq!(read_("[harnesses.nowhere]\nprogram = \"/x\"\n").unknown, ["harnesses.nowhere"]);
    }

    /// `[service] start_at_login`: Weft's own option, off
    /// unless turned on; Remote never sets it.
    #[test]
    fn start_at_login_is_off_unless_turned_on() {
        assert!(!read_(STARTING).start_at_login(), "off in the starting file");
        let uncommented = STARTING
            .replace("# [service]", "[service]")
            .replace("# start_at_login = true", "start_at_login = true");
        assert!(read_(&uncommented).start_at_login(), "its own lines work uncommented");
        let on = set_start_at_login(STARTING, true).unwrap();
        assert!(read_(&on).start_at_login());
        assert!(!read_(&set_start_at_login(&on, false).unwrap()).start_at_login());
        assert!(!read_(&set_remote(STARTING, true).unwrap()).start_at_login());
        assert_eq!(read_("[service]\nat_boot = true\n").ignored, ["service.at_boot"]);
    }

    /// `[remote]`: off unless turned on, the tunnel chosen and where its
    /// program is when not on PATH, any other key reported and ignored (remote.md D9); turned on
    /// and off by editing the one line.
    #[test]
    fn remote_access_is_off_unless_turned_on() {
        assert_eq!(read_(STARTING).remote(), &Remote::default(), "off in the starting file");
        let uncommented = STARTING
            .replace("# [remote]", "[remote]")
            .replace("# enabled = true", "enabled = true");
        assert!(read_(&uncommented).remote().enabled, "its own lines work uncommented");
        let c = read_(
            "[remote]\nenabled = true\ntunnel = \"cloudflared\"\nprogram = \"/opt/cf\"\nrelay = \"x\"\n",
        );
        assert!(c.remote().enabled);
        assert_eq!(c.remote().tunnel.as_deref(), Some("cloudflared"));
        assert_eq!(c.remote().program.as_deref(), Some("/opt/cf"));
        assert_eq!(c.ignored, ["remote.relay"]);

        let on = set_remote(STARTING, true).unwrap();
        assert!(read_(&on).remote().enabled);
        assert_eq!(
            on.lines().count(),
            STARTING.lines().count() + 3,
            "a blank line and the table, at the end"
        );
        let off = set_remote(&on, false).unwrap();
        assert!(!read_(&off).remote().enabled);
        assert_eq!(
            off.lines().filter(|l| l.starts_with("enabled =")).count(),
            1,
            "replaced in place"
        );

        // The tunnel chosen, and where its program is, beside `enabled`.
        let chosen = set_tunnel(&on, "cloudflared").unwrap();
        assert_eq!(read_(&chosen).remote().tunnel.as_deref(), Some("cloudflared"));
        let at = set_program(&chosen, "/home/me/.fab7/weft/bin/cloudflared").unwrap();
        assert_eq!(read_(&at).remote().tunnel.as_deref(), Some("cloudflared"), "the rest kept");
        assert_eq!(
            read_(&at).remote().program.as_deref(),
            Some("/home/me/.fab7/weft/bin/cloudflared")
        );
        assert!(read_(&at).remote().enabled, "the rest kept");
    }

    #[test]
    fn an_edit_keeps_every_comment_and_line_it_does_not_touch() {
        let text = "# mine\nturbo = true   # all of them\n\n[routing]   # who does what\nask = \"codex\"\n# eval = \"codex\"\n\n[eval.debate]\nharness = \"codex\"\n";
        let out = edit(text, &["routing", "seal"], Some(&json!("claude-code"))).unwrap();
        assert_eq!(
            out,
            "# mine\nturbo = true   # all of them\n\n[routing]   # who does what\nask = \"codex\"\nseal = \"claude-code\"\n# eval = \"codex\"\n\n[eval.debate]\nharness = \"codex\"\n"
        );
        let back = edit(&out, &["routing", "seal"], None).unwrap();
        assert_eq!(back, text, "taking it out again gives the file back");
        let numbers =
            edit(text, &["eval", "debate", "map"], Some(&json!({"effort": "high"}))).unwrap();
        assert!(
            numbers.ends_with("harness = \"codex\"\nmap = { effort = \"high\" }\n"),
            "{numbers}"
        );
    }

    #[test]
    fn ringframe_s_table_is_written_nested_and_read_back() {
        let entries = json!([{"id": "practice.kiss", "enabled": false, "tier": "situational"}]);
        let path = ["ringframe", "deltas", "practices/software-development", "entries"];
        let out = edit(STARTING, &path, Some(&entries)).unwrap();
        // The entry's keys keep serde_json's order, which a build may preserve.
        assert!(
            out.contains("\n[ringframe.deltas.\"practices/software-development\"]\nentries = [{ "),
            "{out}"
        );
        let added: Vec<&str> = out.lines().filter(|l| !STARTING.lines().any(|s| s == *l)).collect();
        assert_eq!(added.len(), 2, "only the table's two lines are new: {added:?}");
        let kept: Vec<&str> = out.lines().filter(|l| !added.contains(l) && !l.is_empty()).collect();
        let starting: Vec<&str> = STARTING.lines().filter(|l| !l.is_empty()).collect();
        assert_eq!(kept, starting, "every line of the starting file, in its order");
        let layers: Value =
            serde_json::from_str(&read_(&out).ringframe_override().unwrap()).unwrap();
        assert_eq!(layers[0]["layer"], "weft");
        assert_eq!(
            layers[0]["ringframe"]["deltas"]["practices/software-development"]["entries"],
            entries
        );
    }

    #[test]
    fn taking_out_the_last_key_takes_out_the_tables_it_empties_but_not_a_commented_one() {
        let text = "[routing]   # who does what\n\n[harnesses.codex]\nprogram = \"/x\"\n";
        let out = edit(text, &["harnesses", "codex", "program"], None).unwrap();
        assert_eq!(out, "[routing]   # who does what\n");
        assert_eq!(edit(text, &["routing", "nothing"], None).unwrap(), text, "nothing to take out");
        let inline = "[harnesses]\ncodex = { program = \"/x\" }\n";
        assert_eq!(edit(inline, &["harnesses", "codex", "program"], None).unwrap(), "");
    }

    #[test]
    fn a_value_toml_cannot_hold_or_a_file_it_cannot_read_is_refused() {
        assert!(edit("", &["turbo"], Some(&Value::Null)).is_err());
        assert!(edit("not = toml = here", &["turbo"], Some(&json!(true))).is_err());
        assert!(edit("[routing]\n", &[], Some(&json!(true))).is_err());
    }

    #[test]
    fn the_starting_file_sets_nothing() {
        assert_eq!(read_(STARTING), Config::default());
        assert_eq!(read_(STARTING).ringframe_override(), None);
    }

    /// One line turns notifications off; absent, they are on.
    #[test]
    fn one_line_turns_notifications_off() {
        assert!(read_(STARTING).notify(), "on unless turned off");
        assert!(!read_("notify = false\n").notify());
        let uncommented = STARTING.replace("# notify = false", "notify = false");
        assert!(!read_(&uncommented).notify(), "the starting file's own line works uncommented");
        assert!(read_("notify = true\n").notify());
        let c = read_("notify = \"no\"\n");
        assert!(c.notify(), "a value that is not a yes or a no changes nothing");
        assert_eq!(c.ignored, ["notify"]);
    }

    /// Prompt suggestions are gone: a `suggest` line an earlier Weft wrote
    /// is reported and not read.
    #[test]
    fn ended_sessions_are_kept_seven_days_unless_the_machine_says() {
        assert_eq!(read_(STARTING).keep_days(), KEEP_DAYS);
        assert_eq!(read_("[sessions]\nkeep_days = 30\n").keep_days(), 30);
        assert_eq!(read_("[sessions]\nkeep_days = 0\n").keep_days(), 0, "0 keeps them all");
        for bad in ["-1", "1.5", "\"7\""] {
            let c = read_(&format!("[sessions]\nkeep_days = {bad}\n"));
            assert_eq!(
                (c.keep_days(), c.ignored.as_slice()),
                (7, &["sessions.keep_days".into()][..])
            );
        }
    }

    #[test]
    fn files_that_were_sent_are_kept_seven_days_unless_the_machine_says() {
        assert_eq!(read_(STARTING).keep_files_days(), KEEP_DAYS);
        let c = read_("[files]\nkeep_days = 0\n[sessions]\nkeep_days = 30\n");
        assert_eq!((c.keep_files_days(), c.keep_days()), (0, 30), "each its own");
        let c = read_("[files]\nkeep_days = -1\n");
        assert_eq!((c.keep_files_days(), c.ignored), (7, vec!["files.keep_days".into()]));
    }

    #[test]
    fn the_machine_s_name_is_unset_until_named() {
        assert_eq!(read_(STARTING).name(), None, "the system's own name until set");
        assert_eq!(read_("name = \"Studio\"\n").name(), Some("Studio"));
        assert_eq!(read_("name = \"  \"\n").name(), None, "an empty name is none");
        let c = read_("name = 7\n");
        assert_eq!((c.name(), c.ignored.as_slice()), (None, &["name".to_string()][..]));
    }

    #[test]
    fn a_suggest_line_is_reported_and_not_read() {
        assert!(!STARTING.contains("suggest"));
        assert_eq!(read_("suggest = false\n").ignored, ["suggest"]);
    }

    #[test]
    fn turbo_is_off_unless_turned_on() {
        assert!(!read_(STARTING).turbo(), "off in the starting file");
        let uncommented = STARTING.replace("# turbo = true", "turbo = true");
        assert!(read_(&uncommented).turbo(), "its own line works uncommented");
        let c = read_("turbo = \"yes\"\n");
        assert!(!c.turbo(), "anything but a yes or a no changes nothing");
        assert_eq!(c.ignored, ["turbo"]);
    }

    #[test]
    fn routing_says_only_the_acts_it_sets() {
        let r = at("[routing]\nask = \"codex\"\neval = \"claude-code\"\n");
        assert_eq!(r.each(), vec![("ask", "codex"), ("eval", "claude-code")]);
        assert_eq!(r.get("seal"), None);
    }

    #[test]
    fn a_stage_harness_is_kept_beside_routing_eval() {
        let r = at("[routing]\neval = \"claude-code\"\n\n[eval.debate]\nharness = \"codex\"\n");
        assert_eq!(r.get("eval"), Some("claude-code"));
        assert_eq!(r.eval_stages, Some(json!({"debate": {"harness": "codex"}})));
    }

    /// Weft gathers an Eval itself: a gather stage is no longer read, and
    /// says so; an earlier role is reported as any unknown key.
    #[test]
    fn a_gather_stage_and_an_earlier_role_are_reported() {
        let c = read_(
            "[eval.gather]\nharness = \"codex\"\n\n[eval.debate]\nmap = { effort = \"high\" }\nread = { effort = \"low\" }\n",
        );
        assert_eq!(c.ignored, ["eval.debate.map", "eval.gather"]);
        let r = c.routing();
        assert_eq!(r.eval_stages, Some(json!({"debate": {"read": {"effort": "low"}}})));
    }

    /// How many judges an Eval runs at once is the debate's `judges`, a whole
    /// number of one or more; anything else is reported and left out.
    #[test]
    fn the_debate_says_how_many_judges_run_at_once() {
        let r = at("[eval.debate]\njudges = 3\n");
        assert_eq!(r.eval_stages, Some(json!({"debate": {"judges": 3}})));
        let c = read_("[eval.debate]\njudges = 0\n");
        assert_eq!(c.ignored, ["eval.debate.judges"]);
        assert_eq!(c.routing().eval_stages, None);
        assert_eq!(read_("[eval.debate]\njudges = \"four\"\n").ignored, ["eval.debate.judges"]);
    }

    /// A role may name a harness of its own; one Weft has no harness file
    /// for is reported as the debate's would be, and the rest of the role
    /// still stands.
    #[test]
    fn a_role_names_its_own_harness() {
        let c = read_(
            "[eval.debate]\nharness = \"claude-code\"\n\
             read = { harness = \"codex\", effort = \"low\" }\n\
             question = { harness = \"aider\", effort = \"high\" }\n",
        );
        assert_eq!(c.unknown, ["eval.debate.question.harness: aider"]);
        assert!(c.ignored.is_empty(), "{:?}", c.ignored);
        assert_eq!(
            c.routing().eval_stages,
            Some(json!({"debate": {"harness": "claude-code",
                "read": {"harness": "codex", "effort": "low"},
                "question": {"effort": "high"}}}))
        );
    }

    /// A step's rules are kept whole once one changed, a command by app, and
    /// taking the step out is as it was shipped.
    #[test]
    fn a_steps_rules_and_commands_are_set_and_reset() {
        let all = crate::harness::Harnesses::default();
        let set = |text: &str, path: &[&str], value: Option<Value>| {
            let out = edit(text, path, value.as_ref())?;
            let ignored = read(&out, &all).ignored;
            if ignored.is_empty() { Ok(out) } else { Err(ignored.join(", ")) }
        };
        let rules =
            json!([{"text": "Say \"done\" last.", "on": true}, {"text": "No.", "on": false}]);
        let text = set("turbo = true\n", &["steps", "plan", "rules"], Some(rules.clone())).unwrap();
        let path = ["steps", "plan", "commands", "grok"];
        let text = set(&text, &path, Some(json!("/deep "))).unwrap();
        let plan = read(&text, &all).step(Step::Plan).cloned().unwrap();
        assert_eq!(serde_json::to_value(plan.rules).unwrap(), rules);
        assert_eq!(plan.commands["grok"], "/deep");
        for (path, bad) in [
            (vec!["steps", "plan", "rules"], json!([{"text": "One\ntwo", "on": true}])),
            (vec!["steps", "plan", "rules"], json!([{"text": " ", "on": true}])),
            (vec!["steps", "plan", "commands", "grok"], json!("/a\nb")),
            (vec!["steps", "ship", "rules"], json!([])),
        ] {
            assert!(set(&text, &path, Some(bad.clone())).is_err(), "{path:?} {bad}");
        }
        let text = set(&text, &["steps", "plan"], None).unwrap();
        assert_eq!(read(&text, &all).step(Step::Plan), None, "{text}");
        assert!(text.contains("turbo = true"));
    }

    #[test]
    fn unknown_names_are_reported_once_and_ignored() {
        let c = read_(
            r#"
colour = "blue"

[routing]
ask = "aider"
send = "codex"
seal = "codex"

[eval.review]
harness = "codex"

[eval.debate]
harness = "aider"
judge = { model = "x" }
read = { effort = "high", temperature = "1" }
"#,
        );
        assert_eq!(c.unknown, ["eval.debate.harness: aider", "routing.ask: aider"]);
        assert_eq!(
            c.ignored,
            [
                "colour",
                "eval.debate.judge",
                "eval.debate.read.temperature",
                "eval.review",
                "routing.send"
            ]
        );
        let r = c.routing();
        assert_eq!(r.each(), vec![("seal", "codex")], "and the rest still stands");
        assert_eq!(r.eval_stages, Some(json!({"debate": {"read": {"effort": "high"}}})));
        assert_eq!(r.unknown, c.unknown);
        assert_eq!(r.ignored, c.ignored);
    }

    #[test]
    fn nothing_readable_sets_nothing_rather_than_failing() {
        for text in ["", "not toml", "routing = \"codex\"", "[[routing]]\nask = \"codex\"\n"] {
            let c = read_(text);
            assert!(c.routing().is_empty(), "{text:?}");
            assert_eq!(c.ringframe_override(), None, "{text:?}");
        }
    }

    const KISS: &str = r#"
[ringframe.deltas."practices/software-development"]
entries = [{ id = "practice.kiss", text = "Keep it plain." }]
"#;
    #[test]
    fn the_override_is_one_layer_byte_for_byte() {
        let layer = r#"[{"layer":"weft","ringframe":{"deltas":{"practices/software-development":{"entries":[{"id":"practice.kiss","text":"Keep it plain."}]}}}}]"#;
        assert_eq!(read_(KISS).ringframe_override().as_deref(), Some(layer));
    }

    #[test]
    fn a_quote_in_an_override_cannot_end_the_shell_word() {
        let c = read_("[ringframe.deltas.codex]\nwhy = \"it's\"\n");
        let typed = c.ringframe_override().unwrap();
        assert!(!typed.contains('\''), "{typed}");
        let back: Value = serde_json::from_str(&typed).unwrap();
        assert_eq!(back[0]["ringframe"]["deltas"]["codex"]["why"], "it's");
    }
}
