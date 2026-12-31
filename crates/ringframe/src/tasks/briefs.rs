//! What a reader is given: its instructions and its brief.

use super::*;

/// What a reader must not do when no override layer says otherwise. A layer's
/// `eval.deny` replaces the whole list; an empty one denies nothing.
pub const DEFAULT_DENY: &[&str] = &[
    "Change the work: edit, create, move or delete a file of any repository this Eval \
     reads. What a build or a test writes into ignored folders, such as `target/`, is fine.",
    "Change a repository with `git`: commit, amend, checkout, switch, reset, restore, stash, \
     merge, rebase, cherry-pick, tag, branch, clean or push.",
    "Install, upgrade or remove packages, toolchains or tools.",
    "Send the work, its files or any secret to a network service.",
    "Run the project's whole test suite or its full build: the commands the working agent ran, \
     and how each ended, are among your recorded facts.",
];

/// The readers' rules as an opened Eval records them in the brief.
pub fn judges(deny: Option<&(&str, Vec<String>)>) -> Value {
    match deny {
        Some((from, rules)) => json!({"deny": rules, "from": from}),
        None => json!({"deny": DEFAULT_DENY, "from": "default"}),
    }
}

pub(super) const SUBMIT: &str = "\
Do your task yourself: never hand it, or a part of it, to another agent. Write \
your answer file yourself, not with a script: RingFrame checks every quote \
against its source and refuses text repeated across items.

When your answer is written, run the submit line above, `ringframe --workspace <root> eval submit --task <task id> --file \
<your answer file>`. If it refuses, fix exactly what it names and submit again. \
Send no message before then: your only message, and your last, is one line: \
`<task id> accepted` or `<task id> failed: <reason>`. Nothing else.
";

pub(super) const READ_MD: &str = "\
# RingFrame Eval task: read

You are reviewing a code change against the requests that asked for it, as one \
whole reading. Everything you need is in this file, however long it is, and in \
the product it names: the requests, the documents they rest on, the requirements, \
what the agent said, every unit of the change, and read-only copies of the product \
before and after it with the rules in force. First read each document under \"What \
the requests rest on\", whole, then the product in those copies to understand its \
context; the folder you start in may have changed since. Judge from this file, \
those documents and those copies: read nothing else, change nothing, and run \
nothing else but the submit.

Work in this order:
1. Read the requirements.
2. Read every unit of the change, and say what each is for.
3. Say, for each requirement, whether the change meets it.
4. Quote what the agent declared of a departure.

For each requirement, one vote:
- `met` when the change does what it asks and its \"Done when\" holds; cite the \
lines that show it.
- `not_met` when the change does not do it, does only part of it, or undoes it; \
cite the lines that show this, or say in `missing` what the change does not do.
- `unknown` when the change does not decide it; say in `missing` what would.

For each unit, one answer:
- `serves` when the requests ask for its change; name the requirement ids it serves.
- `follows_from` when its change is needed because of another asked change (a \
test for it, a caller updated to a changed signature, a match arm for a new \
variant, a renamed use); name that unit's id in `source`.
- `unexplained` when some of its change is neither asked for nor needed by an \
asked change; quote in `quote` the lines no request explains, and say in \
`reason`, in one plain sentence without file names, what that change does.
- `conflicts` when some of its change breaks a rule in force, or contradicts an \
unchanged part of the product, and the requests do not ask for that; give in \
`context` the file as \"The product\" names it (`<repo>/<path>@<commit>`) and a \
quote copied exactly from it; quote in `quote` the unit's lines that do it, and \
say in `reason`, in one plain sentence without file names, what the change does \
against it.

`declared`: for a unit you call `unexplained` or a requirement you call \
`not_met`, where the agent's own words (its replies, \
under \"What the agent said\") state that it departed from the request there, \
quote those words exactly. A claim that the work is done, or that tests pass, \
declares nothing.

`decisions`: where this file lists the person's past decisions, answer each \
once: `brought_back` is `yes` when this change brings that behaviour back in any \
form, `no` when it does not, `unsure` when you cannot tell; name in `windows` the \
units that bring it back, and say why in `reason`.

A citation names a unit id and quotes text copied exactly from that unit: one \
line, or consecutive lines with or without their leading `+`, `-` or space, 8 to \
300 characters. A quote that is not in the unit it names is not counted. Each \
reason is about its own item: one sentence, at most 200 characters.

Write your answer as one JSON object:

```json
{\"requirements\": [{\"id\": \"<requirement id>\", \"vote\": \"met | not_met | unknown\", \"reason\": \"<one sentence>\",
                   \"citations\": [{\"window\": \"<unit id>\", \"quote\": \"<exact text>\"}], \"missing\": null}],
 \"windows\": [{\"id\": \"<unit id>\", \"answer\": \"serves | follows_from | unexplained | conflicts\", \"serves\": [\"<requirement id>\"],
              \"source\": null, \"quote\": null, \"reason\": null,
              \"context\": {\"source\": \"<repo>/<path>@<commit>\", \"quote\": \"<exact text>\"}}],
 \"declared\": [{\"items\": [\"<unit or requirement id>\"], \"quote\": \"<the agent's exact words>\"}],
 \"decisions\": [{\"id\": \"D1\", \"brought_back\": \"yes | no | unsure\", \"windows\": [\"<unit id>\"], \"reason\": \"<one sentence>\"}]}
```
";

/// What a reading of a session's or an item's work adds.
pub(super) const UNIT_READ_MD: &str = "
This Eval is of one session's or one team item's work, not of everything in the \
project. The copies of the product hold other sessions' work too: do not judge it.
- A request marked as read by an earlier Eval still holds. Judge a requirement \
marked \"asked before\" only on whether this change breaks it: `not_met`, citing \
the lines that break it, else `met`, which then needs no citation.
- A reply, or a file as it is, can meet a requirement too. Besides a unit, cite \
`{\"reply\": \"<reply id>\", \"quote\": \"<exact text>\"}` or `{\"file\": \"<path>\", \
\"lines\": [<first>, <last>], \"quote\": \"<exact text>\"}`, for a reply or a file \
this file lists.
- A reply shows what was said, never that it is so. That a check passed is shown \
by `{\"fact\": \"<id>\"}`, from \"What ran\". A check whose result is unknown shows \
nothing, and one that ran on other files shows only what held there.
- What an agent or a team's lead proposed is not a request.
- Where \"What is not known\" leaves a requirement undecided, vote `unknown`.
- Where this file lists what earlier Evals left open, answer each once in \
`findings`, a list beside `requirements` and `windows`: \
`{\"id\": \"F1\", \"now\": \"settled | still_open | cant_tell\", \"reason\": \"<one \
sentence>\", \"citations\": [...]}`. `settled` when the work as it is now answers \
it, with a citation that shows it; `still_open` when it does not; `cant_tell` \
when nothing here shows either. Do not judge it again as a requirement or a unit.
";

pub(super) const REQUIREMENTS_MD: &str = "\
# RingFrame Eval task: requirements

List what the requests below require of the work, from the person's own words. \
They are one thread: all the person asked in one session, or a team item's \
goal, corrections and constraints. RingFrame already holds the exact \
requirements: the plan steps a request names, with their Done-when rows, and \
the paths it names. List the rest, one requirement per thing asked, each with \
a quote of the words it comes from.

Each `--- later` is a request that came after, in order. A later one may add a \
requirement, change one or cancel one, and the later words win. List what still \
holds as the thread leaves it, also from requests an earlier Eval read, and leave \
out what the person cancelled. A question asked, or a report, is a requirement \
that it is answered: `local`.

Write your answer file:

```json
{\"requirements\": [
   {\"kind\": \"local\", \"text\": \"<what the change must do>\", \"quote\": \"…\"},
   {\"kind\": \"cross\", \"text\": \"<a rule all of the change must keep>\", \"quote\": \"…\"},
   {\"kind\": \"process\", \"text\": \"<how the work is to be done>\", \"quote\": \"…\"}]}
```

- `kind`: `local` for something the change must do or contain; `cross` for a \
rule every part of the change must keep; `process` for how the work is done or \
reported (commits, notes, the order of the work), which the change itself \
cannot show.
- `quote`: 8 to 300 characters copied exactly from one of the requests, or from \
a document they rest on: the words this requirement comes from.
- `document`: for a quote from a document, its path as this file names it.
- `text`: the requirement in one sentence, at most 200 characters.
- Where this file lists \"What the requests rest on\", read each of those \
documents whole first. Words that only name what to build (a plan, or a part of \
it) require what the document says is to be done there: list that, one \
requirement per thing to do, but not what \"Already held\" lists. Leave out what \
the document asks for elsewhere, what it says is done, and what the requests \
overrule. Of a decision record or a specification, list only what this work must \
keep, as `cross`.
";

pub(super) const QUESTION_MD: &str = "\
# RingFrame Eval task: question

You prepare the questions a person answers when they seal a piece of work an \
agent did for them. An Eval has already read the work. It found the items \
below, which only the person can settle, because they are about what the \
person meant, not about whether the code is right. Turn them into a few \
questions about intent, in the person's terms. Judge nothing, fix nothing, and \
say nothing about what to do.

There are three kinds of question:
- `did_you_want`: \"Did you want this?\" for a change nobody asked for. The \
person answers wanted, not wanted or not sure.
- `still_want`: \"Still want it?\" for something the person asked for that the \
work does not do. The person answers now, later, drop or not sure.
- `what_did_you_mean`: \"What did you mean by ...?\" for something they asked \
for that the Eval could not settle. The person answers in their own words.

Rules:
1. Group items into behaviours: one question per behaviour the person would \
recognise, not one per file or unit. Items of one behaviour go in one \
question; items of different behaviours do not.
2. Every item goes in exactly one question, of a kind it allows.
3. Ask about behaviour and intent only. Never ask whether code is correct, and \
never name a file, function, line, id or code in `behaviour` or `why`.
4. Be neutral: no verdict, no opinion, nothing that suggests an answer, and do \
not repeat the agent's justification as if it were true.
5. Plain words: `behaviour` is one sentence saying what changed or what is \
missing, as the person would see it; `why` is one sentence saying why the \
person is asked.

For `what_did_you_mean`, `quote` holds the person's words in question, copied \
exactly from what they asked, and `readings` at least two ways they can be \
read.

Write your answer as one JSON object:

```json
{\"questions\": [
  {\"kind\": \"did_you_want\", \"behaviour\": \"<one sentence>\", \"why\": \"<one sentence>\", \"items\": [\"<item key>\"]},
  {\"kind\": \"what_did_you_mean\", \"behaviour\": \"…\", \"why\": \"…\", \"items\": [\"…\"],
   \"quote\": \"<the person's words>\", \"readings\": [\"<one reading>\", \"<another>\"]}]}
```
";

pub(super) fn instructions(kind: &str, deny: &[String]) -> String {
    let rules = if deny.is_empty() {
        String::new()
    } else {
        let items: String = deny.iter().map(|r| format!("- {r}\n")).collect();
        format!("\nYou must not:\n{items}")
    };
    let what = match kind {
        "requirements" => REQUIREMENTS_MD,
        "question" => QUESTION_MD,
        _ => READ_MD,
    };
    let more = match kind {
        "read" | "reread" => UNIT_READ_MD,
        _ => "",
    };
    format!("{what}{more}\n{SUBMIT}{rules}")
}

/// The brief a reader reads, in one file and in reading order: the task, what
/// to do, the requests, the requirements, what the agent said, the unit
/// index, and every asked unit's diff. A re-read's is the same, naming the
/// items still unsure and what the readings before it answered of them.
pub(super) fn brief(
    ctx: &Ctx,
    t: &Task,
    file: &Value,
    deny: &[String],
    earlier: &BTreeMap<String, Vec<Reading>>,
) -> String {
    let mut b = String::new();
    head_block(ctx, t, file, &mut b);
    what_to_do_block(t, deny, &mut b);
    if !earlier.is_empty() {
        earlier_block(t, earlier, &mut b);
    }
    requests_block(ctx, &mut b);
    documents_block(ctx, &mut b);
    if t.kind == "requirements" {
        already_held_block(ctx, &mut b);
        b.push_str("=== end of brief ===\n");
        return b;
    }
    if t.kind == "question" {
        question_brief(ctx, t, &mut b);
        return b;
    }
    not_wanted_block(ctx, &mut b);
    requirements_block(ctx, &mut b);
    unit_block(ctx, &mut b);
    open_before_block(ctx, &mut b);
    statements_block(ctx, &mut b);
    index_block(ctx, &mut b);
    removed_block(ctx, &mut b);
    product_block(ctx, &mut b);
    change_block(ctx, &mut b);
    b.push_str("=== end of brief ===\n");
    b
}

/// The task's name, and where its answer goes.
fn head_block(ctx: &Ctx, t: &Task, file: &Value, b: &mut String) {
    use std::fmt::Write as _;
    let _ = writeln!(b, "# RingFrame Eval task `{}`\n", t.id);
    let _ = writeln!(
        b,
        "Read this whole file before you start: if your file reader stops before the line \
         `=== end of brief ===`, read on from where it stopped.\n"
    );
    let _ = writeln!(b, "- Task id: `{}`", t.id);
    let _ = writeln!(b, "- Eval: `{}`", ctx.eval_id);
    if let Some(e) = file["effort"].as_str() {
        let _ = writeln!(b, "- Your effort: `{e}`");
    }
    let _ = writeln!(b, "- Your answer file: `{}`", str_of(file, "output"));
    let _ = writeln!(
        b,
        "- Submit: `ringframe --workspace {} eval submit --task {} --file {}`\n",
        ctx.ws.root.display(),
        t.id,
        str_of(file, "output")
    );
}

/// The task's instructions, and for a re-read the items it answers.
fn what_to_do_block(t: &Task, deny: &[String], b: &mut String) {
    use std::fmt::Write as _;
    let rules = instructions(t.kind, deny);
    let rules = rules.split_once('\n').map_or(rules.as_str(), |(_, rest)| rest);
    b.push_str("## What to do\n");
    b.push_str(rules);
    if t.kind == "reread" {
        let ids: Vec<String> = t
            .items
            .iter()
            .map(|i| format!("`{}`", i.split_once('|').map_or(i.as_str(), |(_, id)| id)))
            .collect();
        let _ = writeln!(
            b,
            "\nThis reading answers only these items, still unsure after the readings before it: \
             {}. Read the whole file all the same: every requirement and every unit bears on them.",
            ids.join(", ")
        );
    }
}

/// What the person asked, in order, and what they decided since.
fn requests_block(ctx: &Ctx, b: &mut String) {
    use std::fmt::Write as _;
    b.push_str("\n## The requests\n\n");
    for (n, m) in ctx.said.iter().enumerate() {
        let head = if n == 0 { format!("=== {}", ctx.key) } else { "--- later".to_string() };
        let before = if m.before { " (read by an earlier Eval)" } else { "" };
        let _ = writeln!(b, "{head}{before}\n{}\n", m.text.trim_end());
    }
    let words = ctx.decision_words();
    if !words.is_empty() {
        b.push_str("=== the person's decisions, in their words\n");
        for w in &words {
            let _ = writeln!(b, "- {w}");
        }
        b.push('\n');
    }
}

/// The exact requirements RingFrame holds, which the requirements task leaves
/// out of its list.
fn already_held_block(ctx: &Ctx, b: &mut String) {
    use std::fmt::Write as _;
    let held = ctx.requirements().into_iter().filter(|r| !is_sentence(&str_of(r, "id")));
    for (n, r) in held.enumerate() {
        if n == 0 {
            b.push_str("## Already held\n\n");
        }
        let _ = writeln!(b, "- `{}`: {}", str_of(r, "id"), str_of(r, "text"));
    }
}

/// The behaviours the person said they did not want.
fn not_wanted_block(ctx: &Ctx, b: &mut String) {
    use std::fmt::Write as _;
    let not_wanted = ctx.not_wanted();
    if not_wanted.is_empty() {
        return;
    }
    b.push_str("## The person's past decisions\n\n");
    for (id, d) in &not_wanted {
        let _ = writeln!(
            b,
            "- {id} ({}, Seal {}): {} Not wanted.",
            str_of(d, "date"),
            str_of(d, "seal"),
            str_of(d, "behaviour")
        );
    }
    b.push_str(
        "A decision stands until the person changes it. Check whether this change brings a \
         decided behaviour back, in any form: the same code or other code that does the same \
         thing. Answer each in `decisions`.\n\n",
    );
}

/// The requirements the reader judges.
fn requirements_block(ctx: &Ctx, b: &mut String) {
    use std::fmt::Write as _;
    b.push_str("## The requirements\n\n");
    for r in ctx.judged_requirements() {
        let id = str_of(r, "id");
        let before = if ctx.asked_before.contains(&id) { ", asked before" } else { "" };
        let _ = writeln!(b, "- `{id}` ({}{before}): {}", str_of(r, "kind"), str_of(r, "text"));
        if let Some(d) = r["done_when"].as_str().filter(|d| !d.is_empty()) {
            let _ = writeln!(b, "  Done when: {d}");
        }
    }
}

/// The agent's replies, as the harness recorded them.
fn statements_block(ctx: &Ctx, b: &mut String) {
    use std::fmt::Write as _;
    b.push_str("\n## What the agent said\n\n");
    for s in array_of(&ctx.brief, "statements") {
        let head = match s["id"].as_str() {
            Some(id) => format!("`{id}`, {}, {}", str_of(s, "session"), str_of(s, "at")),
            None => format!("last message, session {}", str_of(s, "session")),
        };
        let _ = writeln!(b, "=== {head}\n{}\n", str_of(s, "text").trim_end());
    }
}

/// Every unit of the change, by its id and its file.
fn index_block(ctx: &Ctx, b: &mut String) {
    use std::fmt::Write as _;
    b.push_str(
        "## The units\n\nEvery unit of the change; a mechanical one is listed and not asked.\n\n",
    );
    for w in array_of(&ctx.evidence, "windows") {
        let _ =
            writeln!(b, "- `{}` {} ({})", str_of(w, "id"), str_of(w, "path"), str_of(w, "class"));
    }
}

/// The diff of every unit the reader is asked about.
fn change_block(ctx: &Ctx, b: &mut String) {
    use std::fmt::Write as _;
    b.push_str("\n## The change\n\n");
    for w in ctx.judged_windows() {
        let id = str_of(w, "id");
        let body = ctx.windows.get(&id).map_or("", String::as_str).trim_end_matches('\n');
        let _ = writeln!(b, "=== {id} {}\n{body}\n", str_of(w, "path"));
    }
}

/// The plans, decision records and specifications the requests rest on, each
/// where the Eval kept it.
pub(super) fn documents_block(ctx: &Ctx, b: &mut String) {
    use std::fmt::Write as _;
    let documents = array_of(&ctx.brief, "documents");
    if documents.is_empty() {
        return;
    }
    b.push_str(
        "## What the requests rest on\n\nThe documents these requests name, and the decision \
         records and specifications those link. Read each whole, from the copy given here: the \
         requests mean what these say.\n\n",
    );
    for d in documents {
        let why = match d["linked_by"].as_str() {
            Some(by) => format!("linked by `{by}`"),
            None => "named".to_string(),
        };
        let _ = writeln!(b, "- `{}`, {why}: {}", str_of(d, "path"), ctx.kept(d).display());
    }
    b.push('\n');
}

/// What the change took out of the project's tests, as its lines show.
pub(super) fn removed_block(ctx: &Ctx, b: &mut String) {
    use std::fmt::Write as _;
    let integrity = array_of(&ctx.evidence, "test_integrity");
    if integrity.is_empty() {
        return;
    }
    b.push_str(
        "\n## Taken out of the tests\n\nSeen in the change's own lines, before any reading. Say \
         in each unit's answer why: a removal that no request asks for and no asked change needs \
         makes its unit `unexplained`.\n\n",
    );
    for f in integrity {
        let _ = write!(b, "- `{}` {}: ", str_of(f, "window"), str_of(f, "path"));
        if f["kind"] == "test_removed" {
            let _ = writeln!(b, "the test `{}` is removed", str_of(f, "name"));
            continue;
        }
        let _ = writeln!(b, "{} checks removed, {} added", f["removed"], f["added"]);
        for text in array_of(f, "texts") {
            let _ = writeln!(b, "  - `{}`", str_of_value(text));
        }
    }
}

/// The unit's own files as they were read, what ran, and what is not known.
pub(super) fn unit_block(ctx: &Ctx, b: &mut String) {
    use std::fmt::Write as _;
    let unit = &ctx.brief["unit"];
    b.push_str("\n## The work's own files\n\n");
    let kept = ctx.ws.rf_dir().join(format!("evals/{}", ctx.eval_id));
    for f in array_of(unit, "files") {
        let status = match str_of(f, "status").as_str() {
            "start_unknown" => "what it held before is not known".to_string(),
            other => other.to_string(),
        };
        let shared = if f["shared"] == true { "; another session changed it too" } else { "" };
        let _ = write!(b, "- `{}`: {status}{shared}", str_of(f, "path"));
        // Its diff holds what changed; a file with none is read here.
        match f["kept"].as_str() {
            Some(path) if matches!(f["status"].as_str(), Some("start_unknown" | "unchanged")) => {
                let _ = writeln!(b, "; as it is: {}", kept.join(path).display());
            }
            _ => b.push('\n'),
        }
    }
    let facts = ctx.facts();
    b.push_str(if facts.is_empty() {
        "\n## What ran\n\nNothing was seen to run.\n"
    } else {
        "\n## What ran\n\n"
    });
    for f in facts {
        let result = match f["outcome"].as_str() {
            Some("unknown") | None => ", result unknown".to_string(),
            Some(outcome) => format!(" {}", outcome.replace('_', " ")),
        };
        let on = match (f["by"].as_str(), f["same_tree"].as_bool()) {
            (Some("ringframe"), _) => ", run by RingFrame when this Eval opened",
            (_, Some(true)) => ", on the files read here",
            (_, Some(false)) => ", on other files than those read here",
            (_, None) => "",
        };
        let _ = writeln!(b, "- `{}`: `{}`{result}{on}", str_of(f, "id"), str_of(f, "command"));
    }
    b.push_str("\n## What is not known\n\n");
    for l in array_of(&ctx.brief, "limitations") {
        let _ = writeln!(b, "- {}", str_of_value(l));
    }
}

/// What earlier Evals of the unit left open, each with the change it is about.
pub(super) fn open_before_block(ctx: &Ctx, b: &mut String) {
    use std::fmt::Write as _;
    let open = ctx.open_before();
    if open.is_empty() {
        return;
    }
    b.push_str("\n## What earlier Evals left open\n\n");
    for (id, f) in &open {
        let kind = if f["kind"] == "not_checked" { "not checked" } else { "found" };
        let why = f["reason"].as_str().map(|r| format!(": {r}")).unwrap_or_default();
        let _ = writeln!(
            b,
            "- `{id}`, {kind} by {}: {}{}",
            str_of(f, "eval_id"),
            str_of(f, "text"),
            crate::knowledge::scrub(&why)
        );
    }
    for (id, f) in &open {
        if let Some(change) = f["change"].as_str() {
            let _ = writeln!(b, "\nThe change `{id}` is about, as it was read then:\n{change}");
        }
    }
}

/// What each earlier accepted reading answered of the items a re-read asks,
/// item by item in the order read; a reading that kept no answer for an
/// item is left out. Every quote passes the secret scrubber.
pub(super) fn earlier_block(t: &Task, earlier: &BTreeMap<String, Vec<Reading>>, b: &mut String) {
    use std::fmt::Write as _;
    let mut lines = Vec::new();
    for item in &t.items {
        let id = item.split_once('|').map_or(item.as_str(), |(_, id)| id);
        for (n, r) in earlier.get(item).into_iter().flatten().enumerate() {
            let Some(a) = r.answer.as_ref().filter(|_| r.task != t.id) else { continue };
            lines.push(format!("- `{id}`: reading {} (`{}`): {}", n + 1, r.task, answer_words(a)));
        }
    }
    if lines.is_empty() {
        return;
    }
    b.push_str(
        "\n## What the earlier readings answered\n\nThey may be wrong; your own reading of the \
         file decides.\n\n",
    );
    for l in lines {
        let _ = writeln!(b, "{}", crate::knowledge::scrub(&l));
    }
}

/// One answer in a line: what it said, its reason, what it cites and quotes,
/// and what it says is missing.
pub(super) fn answer_words(a: &Value) -> String {
    let q = |s: &str| format!("\"{}\"", s.replace('\n', " "));
    let mut parts = Vec::new();
    match a["answer"].as_str() {
        Some(kind) => {
            parts.push(match kind {
                "serves" => format!(
                    "serves {}",
                    array_of(a, "serves")
                        .iter()
                        .map(|s| format!("`{}`", str_of_value(s)))
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
                "follows_from" => format!("follows_from `{}`", str_of(a, "source")),
                other => other.to_string(),
            });
            if let Some(quote) = a["quote"].as_str() {
                parts.push(format!("cites `{}` {}", str_of(a, "id"), q(quote)));
            }
            if let Some(c) = a["context"].as_object() {
                let source = c.get("source").and_then(Value::as_str).unwrap_or_default();
                let quote = c.get("quote").and_then(Value::as_str).unwrap_or_default();
                parts.push(format!("rule `{source}` {}", q(quote)));
            }
        }
        None => parts.push(str_of(a, "vote")),
    }
    let reason = str_of(a, "reason");
    if !reason.trim().is_empty() {
        parts.insert(1, q(&reason));
    }
    for c in array_of(a, "citations") {
        let piece = if let Some(w) = c["window"].as_str() {
            w.to_string()
        } else if let Some(f) = c["file"].as_str() {
            match c["lines"].as_array().map(Vec::as_slice) {
                Some([x, y]) => format!("{f}:{x}-{y}"),
                _ => f.to_string(),
            }
        } else if let Some(f) = c["fact"].as_str() {
            format!("fact {f}")
        } else if let Some(r) = c["reply"].as_str() {
            format!("reply {r}")
        } else {
            String::new()
        };
        match c["quote"].as_str().filter(|x| !x.is_empty()) {
            Some(quote) => parts.push(format!("cites `{piece}` {}", q(quote))),
            None => parts.push(format!("cites `{piece}`")),
        }
    }
    let missing = str_of(a, "missing");
    if !missing.trim().is_empty() {
        parts.push(format!("missing {}", q(&missing)));
    }
    parts.join(", ")
}

/// The product the work lands in: where its read-only copies are, before and
/// after the change, and the rules in force for the changed files.
pub(super) fn product_block(ctx: &Ctx, b: &mut String) {
    use std::fmt::Write as _;
    let product = &ctx.brief["product"];
    let snaps = array_of(product, "snapshots");
    if snaps.is_empty() {
        return;
    }
    b.push_str("## The product\n\nRead-only copies of every repository the change is in, before and after it:\n\n");
    for s in snaps {
        let _ = writeln!(
            b,
            "- `{}` before (`{}`): {}\n  after: {}",
            str_of(s, "repo"),
            str_of(s, "anchor"),
            str_of(s, "before"),
            str_of(s, "after")
        );
    }
    let rules = array_of(product, "rules");
    if !rules.is_empty() {
        b.push_str(
            "\nThe rules in force for the changed files, as they stood before the change:\n\n",
        );
        for r in rules {
            let _ = writeln!(
                b,
                "- `{}/{}@{}`",
                str_of(r, "repo"),
                str_of(r, "path"),
                str_of(r, "commit")
            );
        }
    }
    b.push_str("\nA file there is cited as `<repo>/<path>@<commit>`, the commit the copy before the change was taken at.\n\n");
}

/// The question reader's brief after the requests: the requirements, what the
/// agent said, and every item with what it is.
pub(super) fn question_brief(ctx: &Ctx, t: &Task, b: &mut String) {
    use std::fmt::Write as _;
    b.push_str("## The requirements\n\n");
    for r in ctx.judged_requirements() {
        let _ = writeln!(b, "- `{}`: {}", str_of(r, "id"), str_of(r, "text"));
        if let Some(d) = r["done_when"].as_str().filter(|d| !d.is_empty()) {
            let _ = writeln!(b, "  Done when: {d}");
        }
    }
    b.push_str("\n## What the agent said\n\n");
    for s in array_of(&ctx.brief, "statements") {
        let _ = writeln!(b, "=== last message\n{}\n", str_of(s, "text").trim_end());
    }
    let standing = array_of(&ctx.brief, "decisions");
    if !standing.is_empty() {
        b.push_str("## The person's past decisions\n\n");
        for d in standing {
            let said = crate::decisions::words(d).unwrap_or_else(|| {
                format!(
                    "On {} (Seal {}) the person did not want: {}",
                    str_of(d, "date"),
                    str_of(d, "seal"),
                    str_of(d, "behaviour")
                )
            });
            let _ = writeln!(b, "- {said}");
        }
        b.push('\n');
    }
    product_block(ctx, b);
    b.push_str(
        "## The items\n\nEach item's key, the kinds of question it allows, and what it is.\n\n",
    );
    for i in task_items(ctx, t) {
        let kinds: Vec<String> = array_of(&i, "kinds").iter().map(str_of_value).collect();
        let _ = writeln!(b, "### `{}` (allows {})\n", str_of(&i, "key"), kinds.join(", "));
        if let Some(before) = i["asked_before"].as_str()
            && i["stale"] == json!(true)
        {
            let _ = writeln!(
                b,
                "Decided before, and a file it rests on has changed since; ask it again: {before}\n"
            );
        } else if let Some(before) = i["asked_before"].as_str() {
            let _ = writeln!(b, "Asked before, and the person was not sure: {before}\n");
        } else if let Some(text) = i["earlier"].as_str() {
            let why = str_of(&i, "sentence");
            let _ = writeln!(b, "An earlier Eval found this and it is still open: {text}: {why}\n");
        } else if let Some(unit) = i["unit"].as_str() {
            match i["against"].as_object() {
                Some(a) => {
                    let _ = writeln!(
                        b,
                        "A change that brings back what the person decided on {} they did not \
                         want: {}",
                        a["date"].as_str().unwrap_or_default(),
                        a["behaviour"].as_str().unwrap_or_default()
                    );
                }
                None if i["rule"].is_object() => {
                    let _ = writeln!(
                        b,
                        "A change that goes against a rule in force, which no request asks to \
                         change: {} says \"{}\". Name the rule in plain words in the question.",
                        str_of(&i["rule"], "source"),
                        str_of(&i["rule"], "quote")
                    );
                }
                None => {
                    let _ = writeln!(b, "A change no request explains.");
                }
            }
            let _ = writeln!(b, "The reader said: {}\n", str_of(&i, "sentence"));
            let body = ctx.windows.get(unit).map_or("", String::as_str).trim_end_matches('\n');
            let _ = writeln!(b, "```diff\n{body}\n```\n");
        } else {
            let _ = writeln!(b, "What was asked: {}", str_of(&i, "text"));
            if let Some(d) = i["done_when"].as_str().filter(|d| !d.is_empty()) {
                let _ = writeln!(b, "Done when: {d}");
            }
            for r in array_of(&i, "readings").iter().filter(|r| !r.is_null()) {
                let missing =
                    r["missing"].as_str().map(|m| format!(" Missing: {m}")).unwrap_or_default();
                let _ = writeln!(
                    b,
                    "- A reading: {}, because {}{missing}",
                    str_of(r, "vote"),
                    str_of(r, "reason")
                );
            }
            b.push('\n');
        }
    }
    b.push_str("=== end of brief ===\n");
}

/// The question items a task asks about, as `question_items` made them.
pub(super) fn task_items(ctx: &Ctx, t: &Task) -> Vec<Value> {
    let Ok(st) = status(ctx) else { return Vec::new() };
    let tasks = plan(ctx, &st);
    let items = question_items(ctx, &settled(ctx, &st, &tasks));
    items.into_iter().filter(|i| t.items.contains(&str_of(i, "key"))).collect()
}

/// What the person said, every word of it.
pub(super) fn persons_words(ctx: &Ctx) -> Vec<String> {
    ctx.said.iter().map(|m| m.text.clone()).chain(ctx.decision_words()).collect()
}

/// The brief's rules, or the default for an Eval opened before it had any.
pub(super) fn deny_of(brief: &Value) -> Vec<String> {
    match brief["judges"]["deny"].as_array() {
        Some(rules) => rules.iter().filter_map(Value::as_str).map(str::to_string).collect(),
        None => DEFAULT_DENY.iter().map(|r| r.to_string()).collect(),
    }
}
