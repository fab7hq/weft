//! A harness's own transcript read as a conversation, as its harness file's
//! `[conversation]` says: the person's messages, the agent's replies, its tool
//! steps and their outcomes. Nothing else of a line is taken, and an entry no
//! rule matches is not drawn, so a newer release of the harness is read as far
//! as its lines still match. Pure: the caller reads the bytes and keeps nothing.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeMap;

use crate::spoken::Spoken;
use crate::wrapped::Form;

/// A harness file's `[conversation]`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Conversation {
    /// The harness release the mapping was tested and verified against.
    pub verified: String,
    /// The hook payload's path of the transcript file.
    pub path: String,
    /// A glob under the configuration home that finds the file by `{session}`.
    #[serde(default)]
    pub find: Option<String>,
    /// An entry's path of its time: RFC 3339, or seconds (milliseconds
    /// past 10^12) since the epoch.
    pub time: String,
    /// Entry paths: an entry where any is `true` is never drawn.
    #[serde(default)]
    pub skip: Vec<String>,
    pub person: Rules<TextRule>,
    pub agent: Rules<TextRule>,
    /// What the agent thinks, where its messages tell it apart and its own
    /// file does not: never drawn, and taken out of the replies there.
    #[serde(default)]
    pub thinking: Option<Rules<TextRule>>,
    pub steps: Rules<StepRule>,
    #[serde(default)]
    pub outcomes: Option<Rules<OutcomeRule>>,
    /// Per tool, the path in its input of its one-line argument.
    #[serde(default)]
    pub argument: BTreeMap<String, String>,
    /// The tools that run a command in a shell.
    #[serde(default)]
    pub commands: Vec<String>,
    /// Per tool, the name drawn in its place.
    #[serde(default)]
    pub names: BTreeMap<String, String>,
}

/// One rule, or a list of them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Rules<R> {
    One(R),
    Each(Vec<R>),
}

impl<R> Rules<R> {
    fn list(&self) -> &[R] {
        match self {
            Rules::One(r) => std::slice::from_ref(r),
            Rules::Each(all) => all,
        }
    }
}

/// The person's message or the agent's reply.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TextRule {
    pub when: Map<String, Value>,
    /// The path of its text: a string, or a list of blocks whose `type` is `text`.
    pub text: String,
    /// What it begins with, where only those of a kind are messages.
    #[serde(default)]
    pub starts: Option<String>,
    /// The marks the harness puts around it: a text without them is not drawn.
    #[serde(default)]
    pub between: Option<[String; 2]>,
    /// Tags the harness wraps parts of the text in.
    #[serde(default)]
    pub unwrap: crate::wrapped::Chain,
}

/// A tool step: an entry, or each block of a list in it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StepRule {
    pub when: Map<String, Value>,
    /// The path of a list of blocks, each a step when its `type` is `kind`.
    #[serde(default, rename = "in")]
    pub within: Option<String>,
    #[serde(default)]
    pub kind: Option<String>,
    /// The path of the tool's name, or a fixed `name`.
    #[serde(default)]
    pub tool: Option<String>,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub input: Option<String>,
    /// The path of the id a later outcome names. A step without one is
    /// settled by its own entry, where that has a `failed`.
    #[serde(default)]
    pub call: Option<String>,
    /// Fields that say the step failed, in the step itself.
    #[serde(default)]
    pub failed: Option<Map<String, Value>>,
}

/// A step's outcome, written in a later entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OutcomeRule {
    pub when: Map<String, Value>,
    #[serde(default, rename = "in")]
    pub within: Option<String>,
    #[serde(default)]
    pub kind: Option<String>,
    pub call: String,
    #[serde(default)]
    pub failed: Option<Map<String, Value>>,
    /// The one line that holds a command's exit code, for a harness with no
    /// field for it.
    #[serde(default)]
    pub exit: Option<ExitLine>,
}

/// The line of an outcome's text that says how a command exited: the first
/// that is neither blank nor starts as one of its `head`. What the command
/// printed comes after it and is not read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExitLine {
    pub text: String,
    #[serde(default)]
    pub head: Vec<String>,
    /// What comes before the code in that line, one per wording.
    pub code: Vec<String>,
}

impl ExitLine {
    /// Whether it says that the command failed.
    fn failed(&self, outcome: &Value) -> bool {
        let text = path(outcome, &self.text).map(text_of).unwrap_or_default();
        let is_head = |l: &str| self.head.iter().any(|h| l.starts_with(h.as_str()));
        let line = text.lines().find(|l| !l.trim().is_empty() && !is_head(l)).unwrap_or_default();
        let code = self.code.iter().find_map(|c| line.strip_prefix(c.as_str()));
        code.is_some_and(|c| c.starts_with(|c: char| c.is_ascii_digit() && c != '0'))
    }
}

/// One thing drawn, as a device receives it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Item {
    /// The line's byte offset and the item's place among its line's items:
    /// stable while the file only grows.
    pub id: String,
    pub kind: Kind,
    /// Milliseconds since the epoch.
    pub at: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// The person's: what Weft sent with it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sent: Option<crate::steps::Stepped>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub arg: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub call: Option<String>,
    /// A step: the whole command it ran in a shell, for an Eval: never sent.
    #[serde(skip)]
    pub command: Option<String>,
    /// A step: whether it failed, when its own entry settles it. An outcome:
    /// whether the step it settles failed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failed: Option<bool>,
    /// The person's: the files that went with it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<crate::files::SentFile>,
    /// The files it points at, as weftd found them on the disk.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub refs: Vec<crate::files::Ref>,
    /// The paths an agent's message names, for weftd to look for: never sent.
    #[serde(skip)]
    pub mentions: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Person,
    Agent,
    Step,
    Outcome,
}

/// Where a read stands in one transcript: which file (it may be replaced)
/// and the byte offset of a line's start. Opaque to a device.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cursor {
    pub file: u64,
    pub at: u64,
}

impl Cursor {
    pub fn text(self) -> String {
        format!("{}-{}", self.file, self.at)
    }

    pub fn of(text: &str) -> Option<Self> {
        let (file, at) = text.split_once('-')?;
        Some(Cursor { file: file.parse().ok()?, at: at.parse().ok()? })
    }

    /// The offset of the line an item came from, by its id.
    pub fn line(id: &str) -> Option<u64> {
        id.split('.').next()?.parse().ok()
    }

    /// In the same file, at the line an item came from.
    pub fn at_item(self, id: &str) -> Option<Self> {
        Some(Cursor { file: self.file, at: Self::line(id)? })
    }
}

/// The items of some whole lines, and how many bytes they took.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Read {
    pub items: Vec<Item>,
    /// The bytes read, up to the end of the last whole line: an unfinished
    /// last line (the harness still writing) is left for the next read.
    pub end: usize,
}

/// A line that is not JSON: the file cannot be read as a conversation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unreadable;

impl Conversation {
    /// A harness file's `[conversation]`, when it has one that reads.
    pub fn of(table: &Value) -> Option<Self> {
        serde_json::from_value(table.clone()).ok()
    }

    /// The items of `bytes`, which start at `offset` in the file.
    pub fn read(&self, bytes: &[u8], offset: u64) -> Result<Read, Unreadable> {
        let mut items = Vec::new();
        let mut start = 0;
        while let Some(n) = bytes[start..].iter().position(|&b| b == b'\n') {
            let line = &bytes[start..start + n];
            let at = offset + start as u64;
            start += n + 1;
            if line.iter().all(u8::is_ascii_whitespace) {
                continue;
            }
            let entry: Value = serde_json::from_slice(line).map_err(|_| Unreadable)?;
            let before = items.len();
            self.entry(&entry, &mut items);
            for (n, item) in items[before..].iter_mut().enumerate() {
                item.id = format!("{at}.{n}");
            }
        }
        Ok(Read { items, end: start })
    }

    /// The items of entries that are in no file, oldest first.
    pub fn read_entries(&self, entries: &[Value]) -> Vec<Item> {
        let mut items = Vec::new();
        entries.iter().for_each(|e| self.entry(e, &mut items));
        items
    }

    /// Which words of these entries are replies, and which thinking.
    pub fn spoken(&self, entries: &[Value], heard: &mut Spoken) {
        heard.whole();
        for e in entries {
            let says = |rules: &Rules<TextRule>| {
                let rule = rules.list().iter().find(|r| fields(e, &r.when))?;
                path(e, &rule.text).map(text_of)
            };
            match (says(&self.agent), self.thinking.as_ref().and_then(says)) {
                (Some(text), _) => heard.said(&text),
                (_, Some(text)) => heard.thought(&text),
                _ => heard.whole(),
            }
        }
        heard.whole();
    }

    /// One entry's items, in order: a message or reply, its steps, then the
    /// outcomes it holds.
    fn entry(&self, entry: &Value, items: &mut Vec<Item>) {
        if self.skip.iter().any(|p| path(entry, p) == Some(&Value::Bool(true))) {
            return;
        }
        let at = path(entry, &self.time).and_then(time);
        let item = |kind| Item {
            id: String::new(),
            kind,
            at,
            text: None,
            sent: None,
            tool: None,
            arg: None,
            call: None,
            command: None,
            failed: None,
            files: Vec::new(),
            refs: Vec::new(),
            mentions: Vec::new(),
        };
        for (kind, rules) in [(Kind::Person, &self.person), (Kind::Agent, &self.agent)] {
            let mut matching = rules.list().iter().filter(|r| fields(entry, &r.when));
            let said = matching.find_map(|r| {
                let raw = path(entry, &r.text).map(text_of)?;
                let starts = r.starts.as_deref().unwrap_or_default();
                let raw = Some(raw).filter(|t| t.trim_start().starts_with(starts))?;
                let said = match &r.between {
                    Some([open, close]) => between_markers(&raw, open, close)?,
                    None => raw,
                };
                Some(r.unwrap.plain(said))
            });
            if let Some(said) = said.filter(|s| !s.is_empty()) {
                let mentions =
                    if kind == Kind::Agent { crate::files::named_in(&said) } else { Vec::new() };
                items.push(Item { text: Some(said), mentions, ..item(kind) });
                break;
            }
        }
        for rule in self.steps.list().iter().filter(|r| fields(entry, &r.when)) {
            for (idx, block) in
                blocks(entry, rule.within.as_deref(), rule.kind.as_deref()).into_iter().enumerate()
            {
                let tool = rule.name.clone().or_else(|| string(block, rule.tool.as_deref()?));
                let Some(tool) = tool else { continue };
                let input = rule.input.as_deref().and_then(|p| input(block, p));
                let failed = rule.failed.as_ref().is_some_and(|f| fields(block, f));
                let call = rule.call.as_deref().and_then(|p| {
                    string(block, p).or_else(|| {
                        path(entry, p)
                            .and_then(Value::as_i64)
                            .map(|step_idx| (step_idx + 1 + idx as i64).to_string())
                    })
                });
                let runs = self.commands.contains(&tool);
                items.push(Item {
                    command: runs.then(|| self.command_of(&tool, input.as_ref())).flatten(),
                    arg: Some(self.argument_of(&tool, input.as_ref())),
                    tool: Some(self.names.get(&tool).cloned().unwrap_or(tool)),
                    // A step joined to a later outcome is running until it comes; one
                    // that nothing says the end of is neither well nor failed.
                    failed: match rule.call.is_some() {
                        true => failed.then_some(true),
                        false => rule.failed.is_some().then_some(failed),
                    },
                    call,
                    ..item(Kind::Step)
                });
            }
        }
        for rule in self.outcomes.iter().flat_map(Rules::list).filter(|r| fields(entry, &r.when)) {
            for block in blocks(entry, rule.within.as_deref(), rule.kind.as_deref()) {
                let Some(call) = string(block, &rule.call) else { continue };
                let failed = rule.failed.as_ref().is_some_and(|f| fields(block, f))
                    || rule.exit.as_ref().is_some_and(|exit| exit.failed(block));
                items.push(Item { call: Some(call), failed: Some(failed), ..item(Kind::Outcome) });
            }
        }
    }

    /// What its tool's own path picks of a step's input, else all of it.
    fn picked<'a>(&self, tool: &str, input: Option<&'a Value>) -> Option<&'a Value> {
        let input = input?;
        Some(self.argument.get(tool).and_then(|p| path(input, p)).unwrap_or(input))
    }

    fn command_of(&self, tool: &str, input: Option<&Value>) -> Option<String> {
        match self.picked(tool, input)? {
            Value::String(s) => Some(s.clone()),
            Value::Array(all) => {
                Some(all.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(" "))
            }
            _ => None,
        }
    }

    /// A step's one line: its tool's own path, else a string's first line, a
    /// list's last string, or a table's first string value.
    fn argument_of(&self, tool: &str, input: Option<&Value>) -> String {
        let Some(picked) = self.picked(tool, input) else { return String::new() };
        let text = match picked {
            Value::String(s) => Some(s.as_str()),
            Value::Array(all) => all.iter().rev().find_map(Value::as_str),
            Value::Object(table) => table.values().find_map(Value::as_str),
            _ => None,
        };
        let line = text.and_then(|t| t.lines().next()).unwrap_or_default();
        line.strip_prefix('"').and_then(|s| s.strip_suffix('"')).unwrap_or(line).to_string()
    }
}

fn between_markers(text: &str, open: &str, close: &str) -> Option<String> {
    let rest = text.split_once(open)?.1;
    Some(rest.rsplit_once(close)?.0.to_string())
}

/// The value at a dotted path: a number steps into a list, and `-1` is its
/// last entry. One that starts with `/` is a JSON pointer, for keys that hold
/// a dot.
fn path<'a>(v: &'a Value, dotted: &str) -> Option<&'a Value> {
    if dotted.starts_with('/') {
        return v.pointer(dotted);
    }
    dotted.split('.').try_fold(v, |v, key| match (v, key) {
        (Value::Array(all), "-1") => all.last(),
        (Value::Array(all), k) => all.get(k.parse::<usize>().ok()?),
        (Value::Object(t), k) => t.get(k),
        _ => None,
    })
}

/// A step's input: a path, which may end in `@key`, a table's first key.
fn input(v: &Value, dotted: &str) -> Option<Value> {
    match dotted.strip_suffix("@key") {
        Some(table) => {
            let table = table.strip_suffix('.').map_or(Some(v), |p| path(v, p))?;
            Some(Value::String(table.as_object()?.keys().next()?.clone()))
        }
        None => path(v, dotted).cloned(),
    }
}

fn string(v: &Value, dotted: &str) -> Option<String> {
    match path(v, dotted)? {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => n.as_i64().map(|i| i.to_string()),
        _ => None,
    }
}

/// Whether every path holds its value, or one of a list of values; for an
/// empty list, that it holds none.
fn fields(v: &Value, want: &Map<String, Value>) -> bool {
    want.iter().all(|(p, want)| {
        let got = path(v, p);
        match want {
            Value::Array(any) if any.is_empty() => got.is_none_or(Value::is_null),
            Value::Array(any) => any.iter().any(|w| got == Some(w)),
            one => got == Some(one),
        }
    })
}

/// The blocks a rule reads: the entry itself, or each block in its list
/// whose `type` is `kind`.
fn blocks<'a>(entry: &'a Value, within: Option<&str>, kind: Option<&str>) -> Vec<&'a Value> {
    let Some(within) = within else { return vec![entry] };
    let Some(Value::Array(all)) = path(entry, within) else { return Vec::new() };
    all.iter()
        .filter(|b| kind.is_none_or(|k| b.get("type").and_then(Value::as_str) == Some(k)))
        .collect()
}

/// A string, or the texts of a list of blocks whose `type` is `text` in any
/// case, joined by a blank line.
fn text_of(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        Value::Array(all) => all
            .iter()
            .filter(|b| {
                b.get("type")
                    .and_then(Value::as_str)
                    .is_some_and(|t| t.eq_ignore_ascii_case("text"))
            })
            .filter_map(|b| b.get("text").and_then(Value::as_str))
            .collect::<Vec<_>>()
            .join("\n\n"),
        _ => String::new(),
    }
}

/// Milliseconds since the epoch.
fn time(v: &Value) -> Option<i64> {
    match v {
        Value::String(s) => crate::turns::millis(s),
        Value::Number(n) => {
            let n = n.as_f64()?;
            Some(if n > 1e12 { n as i64 } else { (n * 1000.0) as i64 })
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness::fixture::file;

    fn mapping(harness: &str) -> Conversation {
        Conversation::of(&file(harness)["conversation"]).expect("its [conversation]")
    }

    /// The items as a person reads them: each step settled by its outcome.
    fn drawn(items: &[Item]) -> Vec<String> {
        let settled = |call: &Option<String>| {
            items
                .iter()
                .find(|o| o.kind == Kind::Outcome && call.is_some() && o.call == *call)
                .and_then(|o| o.failed)
        };
        items
            .iter()
            .filter_map(|i| match i.kind {
                Kind::Person => Some(format!("person: {}", i.text.as_deref()?.lines().next()?)),
                Kind::Agent => Some(format!("agent: {}", i.text.as_deref()?)),
                Kind::Step => {
                    let outcome = match i.failed.or_else(|| settled(&i.call)) {
                        Some(true) => "✗",
                        Some(false) => "✓",
                        None if i.call.is_none() => "·",
                        None => "running",
                    };
                    Some(format!("step: {} {} {outcome}", i.tool.as_deref()?, i.arg.as_deref()?))
                }
                Kind::Outcome => None,
            })
            .collect()
    }

    /// Grok Build 2.0.31's file of a session, recorded in HostLab with a
    /// scripted model. It has no time, and nothing tells how a step ended. The
    /// words that start an approved plan are its own, kept as the person's.
    #[test]
    fn grok_reads_as_its_messages_replies_and_steps() {
        let text = include_str!("../tests/fixtures/conversation/grok.jsonl");
        let read = mapping("grok").read(text.as_bytes(), 0).expect("readable");
        assert_eq!(read.end, text.len());
        assert_eq!(
            drawn(&read.items),
            [
                "person: Say hello.",
                "agent: Hello from the script.",
                "person: Make it. CASE:quick FILE=/tmp/file/q.txt",
                "step: Run printf made > /tmp/file/q.txt ·",
                "agent: QUICK DONE",
                "person: Try it. CASE:fails",
                "step: Run echo no; exit 3 ·",
                "agent: IT FAILED",
                "person: Write it. CASE:files IN=/tmp/file NAME=one",
                "step: Write /tmp/file/one-tool.txt ·",
                "step: Run sleep 1; printf made > /tmp/file/one-made.txt; printf more >> /tmp/file/one-kept.txt; rm /tmp/file/one-gone.txt; sleep 1 ·",
                "agent: FILES one FILES one FILES one FILES one FILES one FILES one FILES one FILES one FILES one FILES one FILES one FILES one",
                "person: Please ask me. CASE:question",
                "step: Ask Which colour should the page use? ·",
                "agent: ANSWER WAS User questions responses:\nQuestion colour: Selected option(s) amber",
                "person: /goal Print the greeting once. CASE:hello",
                "agent: Hello from the script.",
                "person: Plan it. CASE:planexit",
                "step: Plan The plan ·",
                "person: The plan",
                "agent: PLAN ANSWERED Plan file created at: /home/hostlab/.cursor/plans/the-plan.plan.md",
                "person: Start one and leave. CASE:lead-leaves",
                "step: Task One step ·",
                "agent: LEAD LEAVES",
                "step: Run sleep 5 ·",
            ]
        );
        assert_eq!(read.items[0].text.as_deref(), Some("Say hello.\nIn two lines. CASE:hello"));
        let steps = read.items.iter().filter(|i| i.kind == Kind::Step);
        assert!(steps.clone().all(|i| i.call.is_none() && i.failed.is_none()));
        assert!(steps.filter_map(|i| i.command.as_deref()).any(|c| c == "echo no; exit 3"));
        assert!(read.items.iter().all(|i| i.at.is_none()));
        let ids: std::collections::BTreeSet<_> = read.items.iter().map(|i| &i.id).collect();
        assert_eq!(ids.len(), read.items.len(), "every id is its own");
    }

    /// Claude Code 2.1.296's session file, recorded in HostLab on the local
    /// model: thinking, attachments, tool results' output, an interruption
    /// and bookkeeping are not drawn.
    #[test]
    fn claude_code_reads_as_its_messages_replies_and_steps() {
        let text = include_str!("../tests/fixtures/conversation/claude-code.jsonl");
        let read = mapping("claude-code").read(text.as_bytes(), 0).expect("readable");
        assert_eq!(
            drawn(&read.items),
            [
                "person: Reply with the single word ok.",
                "agent: ok",
                "person: Run the shell command `cat notes.txt` and tell me how many lines it printed.",
                "step: Bash cat notes.txt ✓",
                "agent: The `cat notes.txt` command printed 2 lines.",
                "person: Run the shell command `cat no-such-file.txt` and tell me what happened.",
                "step: Bash cat no-such-file.txt ✗",
                "agent: The command `cat no-such-file.txt` failed because the file does not exist. The output was:\n\n```\nExit code 1\ncat: no-such-file.txt: No such file or directory\n```",
                "person: Reply with the single word ok; that reply completes this task. Do not read or change any file. The lines below are context only and ask for nothing.",
                "agent: ok",
                "person: Run the shell command `sleep 30` and then reply with done.",
                "step: Bash sleep 30 ✗",
                // Typed while it worked: the harness queued it.
                "person: Also tell me how long it slept.",
                // Sent by Weft, which is no terminal; another session's
                // message names where it is from, and is not the person's.
                "person: Sent with no terminal.",
                "person: Sent during its turn.",
            ]
        );
        assert!(!format!("{:?}", read.items).contains("one\\ntwo"), "a tool's output");
    }

    /// What a step sent, as each app's own file has it (recorded in HostLab
    /// with a scripted model): a goal and then a review, or Antigravity's
    /// `/grill-me`. The person's words come back from each.
    #[test]
    fn a_step_reads_as_the_persons_words_from_each_apps_own_file() {
        use crate::steps::{Said, Step, Stepped};
        let rules = ["Report only, say HERON-ONE.", "Leave out style, say HERON-TWO."];
        for (app, text, second, name) in [
            (
                "claude-code",
                include_str!("../tests/fixtures/steps/claude-code.jsonl"),
                "/code-review",
                "review",
            ),
            ("codex", include_str!("../tests/fixtures/steps/codex.jsonl"), "/review", "review"),
            ("grok", include_str!("../tests/fixtures/steps/grok.jsonl"), "/code-review", "review"),
            (
                "antigravity",
                include_str!("../tests/fixtures/steps/antigravity.jsonl"),
                "/grill-me",
                "brainstorm",
            ),
        ] {
            let said = |command: &str, name: &str| Said {
                words: format!("Look at the heron file of {name}x. CASE:hello"),
                sent: Some(Stepped {
                    step: Step::Review,
                    command: command.into(),
                    rules: rules.map(String::from).into(),
                }),
                files: Vec::new(),
                at: 0,
            };
            let said = [said("/goal", "goal"), said(second, name)];
            let read = mapping(app).read(text.as_bytes(), 0).expect("readable");
            let persons = read.items.iter().filter(|i| i.kind == Kind::Person);
            let words: Vec<_> = persons
                .map(|i| said.iter().find_map(|s| s.is(i.text.as_deref().unwrap())))
                .collect();
            let want = said.each_ref().map(|s| Some(s.words.clone()));
            assert_eq!(words, want, "{app}");
        }
    }

    /// A long paste is drawn as what was pasted, beside what was typed.
    #[test]
    fn a_pasted_text_is_drawn_without_its_tags() {
        let line = |text: &str| {
            serde_json::json!({
                "type": "user", "origin": { "kind": "human" },
                "timestamp": "2026-11-27T10:00:00Z",
                "message": { "role": "user", "content": text },
            })
            .to_string()
                + "\n"
        };
        let text = [
            line("\n\n<pasted_content id=\"d7df\">\none\ntwo\n</pasted_content id=\"d7df\">\n"),
            line("Is it fixed?\n\n<pasted_content id=\"3082\">\nlog\n</pasted_content id=\"3082\">\n\nthanks"),
            line("a <pasted_contents> tag is not one"),
        ]
        .concat();
        let read = mapping("claude-code").read(text.as_bytes(), 0).expect("readable");
        let said: Vec<_> = read.items.iter().filter_map(|i| i.text.as_deref()).collect();
        assert_eq!(
            said,
            ["one\ntwo", "Is it fixed?\n\nlog\n\nthanks", "a <pasted_contents> tag is not one"]
        );
    }

    /// Codex 0.162.1's rollout, recorded in HostLab on the local model: what
    /// its screen drew, never the model's input, reasoning or token counts.
    #[test]
    fn codex_reads_as_its_messages_replies_and_steps() {
        let text = include_str!("../tests/fixtures/conversation/codex.jsonl");
        let read = mapping("codex").read(text.as_bytes(), 0).expect("readable");
        assert_eq!(
            drawn(&read.items),
            [
                "person: Reply with the single word ok.",
                "agent: ok",
                "person: Run the shell command `cat notes.txt` and tell me how many lines it printed.",
                "step: Ran cat notes.txt ✓",
                "agent: The output contains 2 lines.",
                "person: Run the shell command `cat no-such-file.txt` and tell me what happened.",
                "step: Ran cat no-such-file.txt ✗",
                "step: Ran wc -l no-such-file.txt ✗",
                "agent: The command `cat no-such-file.txt` failed because the file does not exist (exit code 1, \"No such file or directory\"). The `wc -l` command also returned an error about the file not existing.",
                "person: Reply with the single word ok; that reply completes this task. Do not read or change any file. The lines below are context only and ask for nothing.",
                "agent: ok",
                "person: Run the shell command `sleep 30` and then reply with done.",
                "agent: sleep 30\ndone",
            ]
        );
        assert!(!format!("{:?}", read.items).contains("one\\ntwo"), "a tool's output");
    }

    /// Antigravity 1.3.5's `transcript.jsonl`, recorded in HostLab on the local
    /// model: the person's words out of their envelope, no entry of the
    /// system's, and a command settled by the line that holds its exit code.
    #[test]
    fn antigravity_reads_as_its_messages_replies_and_steps() {
        let text = include_str!("../tests/fixtures/conversation/antigravity.jsonl");
        let read = mapping("antigravity").read(text.as_bytes(), 0).expect("readable");
        assert_eq!(
            drawn(&read.items),
            [
                "person: Reply with the single word ok.",
                "agent: ok",
                "person: Run the shell command `cat notes.txt` and tell me how many lines it printed.",
                "step: Run cat notes.txt ✓",
                "agent: The command printed 2 lines:\n\n```\none\ntwo\n```",
                "person: Run the shell command `cat no-such-file.txt` and tell me what happened.",
                "step: Run cat no-such-file.txt ✗",
                "agent: The command exited with return code `1` and printed the following error message:\n\n```\ncat: no-such-file.txt: No such file or directory\n```",
                "person: Reply with the single word ok; that reply completes this task. Do not read or change any file. The lines below are context only and ask for nothing.",
                "agent: ok",
                "person: Run the shell command `sleep 30` and then reply with done.",
                "step: Run sleep 30 running",
            ]
        );
        assert!(
            !format!("{:?}", read.items).contains("SYSTEM_MESSAGE"),
            "<SYSTEM_MESSAGE> is never drawn"
        );
        assert!(
            !format!("{:?}", read.items).contains("ADDITIONAL_METADATA"),
            "<ADDITIONAL_METADATA> is never drawn"
        );
    }

    /// Antigravity says `DONE` for a command that failed: one line above its
    /// output holds the exit code, and nothing in the output counts.
    #[test]
    fn a_step_fails_by_its_exit_line_and_never_by_its_output() {
        let failed = |status: &str, content: &str| {
            let line = serde_json::json!({
                "step_index": 4, "type": "GENERIC", "status": status,
                "created_at": "2026-10-14T09:27:23Z", "content": content,
            });
            let read = mapping("antigravity").read(format!("{line}\n").as_bytes(), 0).unwrap();
            read.items[0].failed
        };
        let head = "Created At: 2026-10-14T09:27:23Z\nCompleted At: 2026-10-14T09:27:23Z\n";
        for (content, fails) in [
            ("\nThe command exited with code 0.\nOutput:\nok\n", false),
            ("\nThe command exited with code 127.\nOutput:\n", true),
            // As 1.3 wrote it, its head once or twice.
            ("Command exited with code 1.\n\nNo output from the command.", true),
            (&format!("{head}Command exited with code 0.\n\nCommand output:\nok"), false),
            (
                "\nThe command exited with code 0.\nOutput:\nThe command exited with code 1.\n",
                false,
            ),
            ("\nThe command exited with code 0.\nOutput:\ncat: x: Permission denied\n", false),
            ("File Path: `file:///w/a.txt`\nThe command exited with code 1.\nexit code 1", false),
            ("Permission denied, exit code 1, Command failed, status 1", false),
        ] {
            assert_eq!(failed("DONE", &format!("{head}{content}")), Some(fails), "{content:?}");
        }
        assert_eq!(failed("ERROR", "Encountered error in step execution"), Some(true));
    }

    #[test]
    fn a_read_from_an_offset_gives_the_same_items_and_ids() {
        let text = include_str!("../tests/fixtures/conversation/stand-in.jsonl");
        let c = Conversation::of(&crate::harness::fixture::record()).unwrap();
        let whole = c.read(text.as_bytes(), 0).unwrap().items;
        let cut = text.match_indices('\n').nth(4).unwrap().0 + 1;
        let tail = c.read(&text.as_bytes()[cut..], cut as u64).unwrap().items;
        assert_eq!(whole[whole.len() - tail.len()..], tail[..]);
    }

    #[test]
    fn an_unknown_entry_is_not_drawn() {
        let text = concat!(
            r#"{"role":"something_new","message":{"content":[{"type":"text","text":"never"}]}}"#,
            "\n",
            r#"{"role":"assistant","message":{"content":[{"type":"text","text":"hi"}]}}"#,
            "\n"
        );
        let items = mapping("grok").read(text.as_bytes(), 0).unwrap().items;
        assert_eq!(drawn(&items), ["agent: hi"]);
    }

    /// A made-up harness, its transcript of a shape no real one has, read
    /// with no code change; a harness file with no `[conversation]` still
    /// reads, and one whose table has no `verified` does not.
    #[test]
    fn a_made_up_harness_reads_from_its_table_alone() {
        let toml = r#"
            verified = "made-up 1.0"
            path = "log"
            time = "when"
            skip = ["hidden"]
            person = { when = { kind = "said", who = "me" }, text = "body" }
            agent = [{ when = { kind = "said", who = "bot" }, text = "body" }]
            steps = { when = { kind = "did" }, in = "calls", kind = "tool", tool = "name", input = "args", call = "id" }
            outcomes = { when = { kind = "done" }, in = "results", kind = "result", call = "for", failed = { error = true } }
            argument = { Bash = "command" }
            names = { Bash = "Shell" }
        "#;
        let table = serde_json::to_value(toml.parse::<toml::Table>().unwrap()).unwrap();
        let c = Conversation::of(&table).expect("reads");
        let text = [
            r#"{"kind":"said","who":"me","body":"hi","when":"2026-10-14T00:00:00Z"}"#,
            r#"{"kind":"said","who":"me","body":"secret","hidden":true}"#,
            r#"{"kind":"said","who":"bot","body":[{"type":"Text","text":"one"},{"type":"image"},{"type":"text","text":"two"}]}"#,
            r#"{"kind":"did","calls":[{"type":"tool","id":"1","name":"Bash","args":{"command":"ls -la\nmore"}},{"type":"note"}]}"#,
            r#"{"kind":"did","calls":[{"type":"tool","id":"2","name":"Read","args":{"path":"a.txt"}}]}"#,
            r#"{"kind":"done","results":[{"type":"result","for":"1","error":true,"output":"never"}]}"#,
        ]
        .join("\n");
        let items = c.read(format!("{text}\n").as_bytes(), 0).unwrap().items;
        assert_eq!(
            drawn(&items),
            ["person: hi", "agent: one\n\ntwo", "step: Shell ls -la ✗", "step: Read a.txt running"]
        );
        assert!(
            !format!("{items:?}").contains("never") && !format!("{items:?}").contains("secret")
        );

        let mut file = file("grok");
        file.as_object_mut().unwrap().remove("conversation");
        assert!(
            crate::harness::Harness::of("grok", &file).is_some(),
            "no [conversation] still reads"
        );
        file["conversation"] = table.clone();
        file["conversation"].as_object_mut().unwrap().remove("verified");
        assert!(crate::harness::Harness::of("grok", &file).is_none(), "no verified");
    }

    #[test]
    fn a_line_that_is_not_json_is_unreadable_but_an_unfinished_last_line_waits() {
        let good = r#"{"role":"assistant","message":{"content":[{"type":"text","text":"hi"}]}}"#;
        let grok = mapping("grok");
        assert_eq!(grok.read(format!("{good}\nnot json\n{good}\n").as_bytes(), 0), Err(Unreadable));
        let read = grok.read(format!("{good}\n{good}").as_bytes(), 0).unwrap();
        assert_eq!((read.items.len(), read.end), (1, good.len() + 1));
    }

    /// What each file a step wrote and each path a message names, on every
    /// harness whose file says where a step's file is.
    #[test]
    fn only_an_agents_message_names_files() {
        let mentions = |harness: &str, lines: &str| -> Vec<Vec<String>> {
            let read = mapping(harness).read(lines.as_bytes(), 0).unwrap();
            read.items.into_iter().map(|i| i.mentions).filter(|m| !m.is_empty()).collect()
        };
        let codex = concat!(
            r#"{"timestamp":"2026-11-22T01:00:00Z","type":"event_msg","payload":{"type":"item_completed","item":{"type":"FileChange","status":"completed","changes":{"/w/out/report.md":{}}}}}"#,
            "\n",
            r#"{"timestamp":"2026-11-22T01:00:01Z","type":"event_msg","payload":{"type":"item_completed","item":{"type":"AgentMessage","content":"Wrote `out/report.md`, see [the sheet](out/q3.xlsx)."}}}"#,
            "\n",
        );
        assert_eq!(mentions("codex", codex), [vec!["out/report.md", "out/q3.xlsx"]]);
        let claude = concat!(
            r#"{"type":"user","timestamp":"2026-11-22T01:00:00Z","message":{"content":"Read `notes.md`."}}"#,
            "\n",
            r#"{"type":"assistant","timestamp":"2026-11-22T01:00:01Z","message":{"content":[{"type":"tool_use","id":"t1","name":"Write","input":{"file_path":"/w/plan.md","content":"x"}}]}}"#,
            "\n",
        );
        assert!(
            mentions("claude-code", claude).is_empty(),
            "a person's words and a step name no file"
        );
    }

    /// The paths are for weftd alone: a device never receives them.
    #[test]
    fn mentions_are_never_sent() {
        let item = Item {
            id: "0.0".into(),
            kind: Kind::Agent,
            at: None,
            text: Some("`a.md`".into()),
            sent: None,
            tool: None,
            arg: None,
            call: None,
            command: None,
            failed: None,
            files: Vec::new(),
            refs: Vec::new(),
            mentions: vec!["a.md".into()],
        };
        let sent = serde_json::to_value(&item).unwrap();
        assert!(sent.get("mentions").is_none() && sent.get("refs").is_none(), "{sent}");
    }
}
