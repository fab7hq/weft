//! Work handed to an agent: asked, staged for the person's yes, queued, woken
//! at a time, and taken back.

use super::*;

/// How much of each line of evidence the lead's propose turn holds.
pub(super) const EVIDENCE_CHARS: usize = 200;

/// Who sent a step: the lead within the limits, the person from a staged
/// step, the test round the person asked for, or a trigger or a watch of a
/// team of one agent, by its name.
pub(in crate::server) enum By {
    /// When it asked for the step.
    Lead(i64),
    /// With what they changed of the lead's step, in plain words, and when
    /// the lead asked for it.
    Person(Option<String>, i64),
    Trial,
    Trigger,
    /// What a watch of a team of one agent found: outside text.
    Watch,
}

/// The panes heard from last more than `after` ago and not yet told stalled.
pub(super) fn stalled(
    heard: &[(u32, std::time::Instant)],
    told: &[u32],
    after: std::time::Duration,
    now: std::time::Instant,
) -> Vec<u32> {
    let quiet = |since: &std::time::Instant| now.duration_since(*since) >= after;
    heard.iter().filter(|(p, since)| quiet(since) && !told.contains(p)).map(|(p, _)| *p).collect()
}

/// Who waits for the answer to a step sent from the queue: no one.
pub(in crate::server) const NOBODY: (u64, u64) = (u64::MAX, 0);

/// Weft itself, saying yes to what a team's settings start on their own.
pub(in crate::server) const ON_ITS_OWN: (u64, u64) = (u64::MAX - 1, 0);

/// The session of the item's newest step of `who`, when its pane closed
/// while the session may go on: a later step resumes it.
pub(super) fn closed_session<'a>(
    closed: &'a [(String, String, String)],
    item: Option<&Item>,
    who: &str,
) -> Option<&'a (String, String, String)> {
    let step = item?.steps.iter().rev().find(|s| s.who() == who)?;
    closed.iter().find(|(id, ..)| *id == step.id)
}

/// Whether a card shows a message that stands in an agent's inbox.
pub(super) fn is_held(card: &serde_json::Value) -> bool {
    matches!(card["kind"].as_str(), Some("not_sent" | "unconfirmed"))
}

/// The most of a native start's text a step keeps: enough for the id in it.
pub(super) const CHILD_CHARS: usize = 4096;

/// What a new agent is told of the item's earlier steps. A report of one
/// line, as it is. Any other, to an agent at home, by its first line and
/// the file it is kept whole in, so a step's words stay short however many
/// came before; to one in another repo, whole, as it can read nothing
/// outside its repo and Weft writes nothing into it.
pub(super) fn earlier_reports(
    root: &Path,
    running: &Running,
    item: &Item,
    at_home: bool,
) -> String {
    let reports: Vec<(&Step, &Mail)> = item
        .steps
        .iter()
        .filter_map(|s| Some((s, running.work.mail.iter().find(|m| m.step == s.id)?)))
        .collect();
    if reports.is_empty() {
        return String::new();
    }
    let mut text = String::from("Earlier in this work item:\n");
    for (step, m) in reports {
        let said = m.text.trim();
        let (agent, ask) = (step.who(), &step.id);
        if !said.contains('\n') {
            text.push_str(&format!("- {agent} reported on step {ask}: {said}\n"));
        } else if at_home {
            let file = report_file(root, &running.name, ask);
            if !file.exists() {
                crate::kept::write_or_say(&file, format!("{said}\n"));
            }
            let first = said.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or_default();
            let first = one_line(first, REPORT_LINE_CHARS);
            let file = file.display();
            text.push_str(&format!(
                "- {agent} reported on step {ask}, whole in its file: {first} ({file})\n"
            ));
        } else {
            text.push_str(&format!("- {agent} reported on step {ask}:\n{said}\n"));
        }
    }
    text.push('\n');
    text
}

/// Whether two paths are one folder, however each is written.
pub(super) fn same_folder(a: &Path, b: &Path) -> bool {
    let real = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
    real(a) == real(b)
}

/// What the person said to the lead, beside a step's own words: whole, or by
/// the file `kept` it is in.
pub(super) fn persons_words(said: &[&str], kept: Option<&Path>) -> String {
    if said.is_empty() {
        return String::new();
    }
    let whole: Vec<String> = said.iter().map(|s| format!("<person>\n{s}\n</person>")).collect();
    let whole = whole.join("\n");
    let whole = match kept {
        Some(file) => {
            crate::kept::write_or_say(file, format!("{whole}\n"));
            format!("Read it first, whole in its file: {}", file.display())
        }
        None => whole,
    };
    format!(
        "\n\nWhat the person said to the team's lead, word for word:\n{whole}\nIt may ask for more \
         than your step: do only your step. Where your step leaves something out or says \
         otherwise, the person's words hold: say so in your report."
    )
}

/// Where what the person said is kept, for a step to name.
pub(super) fn persons_file(root: &Path, name: &str) -> Option<PathBuf> {
    let file = format!("{}.md", new_id()?);
    Some(root.join(".fab7/weft/weave").join(name).join("said").join(file))
}

/// Where the agent's pane starts: its first repo, or the home repo when it
/// names none.
pub(super) fn work_folder(root: &Path, a: &weft_core::weave::Agent) -> PathBuf {
    a.execution.repos.first().map_or_else(|| root.to_path_buf(), |r| root.join(r))
}

/// What a team of one is for, its `team.md` body, which its agent is told
/// first in a new pane; a team with a lead tells its lead instead.
pub(super) fn need_of(folder: &Folder) -> Option<&str> {
    Some(folder.team.body.trim()).filter(|b| folder.lead().is_none() && !b.is_empty())
}

/// What an agent is told in a new pane, a paragraph each: what a team of one
/// is for (`need`), the words it is asked, its own prompt, then the item's
/// earlier reports.
pub(super) fn new_pane_words(
    need: Option<&str>,
    text: &str,
    a: &weft_core::weave::Agent,
    earlier: &str,
) -> String {
    let parts = [need.unwrap_or_default(), text.trim(), a.body.trim(), earlier.trim()];
    parts.into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join("\n\n")
}

/// What every step tells its agent: the team runs on its own.
pub(super) const DECIDE: &str =
    "Decide by yourself and never ask: say in your report what you decided and why.";

/// What a step to this agent says, its first line the step's title: in a new
/// pane, [`new_pane_words`]; in its own pane the words alone. Then a line each
/// for what its file sets: its repos, its skills in its harness's `invoke`
/// form, its tools, its MCP servers, that it changes nothing, and what it
/// hands back.
pub(super) fn step_words(
    a: &weft_core::weave::Agent,
    (need, new_pane): (Option<&str>, Option<&str>),
    text: &str,
    invoke: Option<String>,
) -> String {
    let words = match new_pane {
        Some(earlier) => new_pane_words(need, text, a, earlier),
        None => text.to_string(),
    };
    let mut lines = Vec::new();
    let repos = &a.execution.repos;
    if repos.iter().any(|r| r != ".") {
        lines.push(format!("Repos: {}", repos.join(" ")));
    }
    let invoke = invoke.unwrap_or_else(|| "{name}".into());
    lines.extend(
        a.input.skills.iter().map(|s| format!("Use the skill {}.", invoke.replace("{name}", s))),
    );
    if !a.input.tools.is_empty() {
        lines.push(format!("Tools: {}", a.input.tools.join(", ")));
    }
    if !a.input.mcp.is_empty() {
        lines.push(format!("MCP servers: {}", a.input.mcp.join(", ")));
    }
    if a.execution.read_only {
        lines.push("Change nothing: only read.".into());
    }
    lines.push(DECIDE.into());
    lines.push(format!("Hand back: {}", a.output.expect.trim()));
    format!("{words}\n\n{}", lines.join("\n"))
}

/// A step's words with the command its agent app takes a plan or a goal by.
pub(super) fn sent_as(route: Route, words: String) -> String {
    match route {
        Route::Goal => format!("/goal {words}"),
        Route::Plan => format!("/plan {words}"),
        Route::Direct => words,
    }
}

/// The lead's playbook as a send to type, proven by the lead's prompt hook
/// rather than RingFrame's: it is no Ask.
pub(in crate::server) fn typed_into(pane: u32, name: &str, prompt: &str) -> Waiting {
    Waiting {
        id: new_id().unwrap_or_else(|| format!("weave-{name}")),
        pane,
        what: format!("weave {name}: the lead's playbook"),
        why: String::new(),
        payload: prompt.as_bytes().to_vec(),
        stop: None,
        go: None,
        hidden: false,
    }
}

impl Session {
    /// Start a team's agent in `folder`, on the session it worked in before
    /// when there is one.
    pub(super) fn start_member(
        &mut self,
        at: usize,
        agent: &weft_core::weave::Agent,
        session: Option<String>,
        folder: &Path,
    ) -> Option<u32> {
        use crate::agent::Pick;
        use crate::server::headless::On;
        let e = &agent.execution;
        let picks = [e.model.clone().map(Pick::Model), e.effort.clone().map(Pick::Effort)];
        let on = On { picks: picks.into_iter().flatten().collect(), ..On::default() };
        // One of an account that is gone from Weft is not gone on with.
        let all = &self.accounts.all;
        let session = session.filter(|s| !all.removed(&e.harness, all.session(s)));
        let pane = self.agent_start(at, &e.harness, session, folder, on).ok()?;
        if !self.projects[at].seat(pane)?.running {
            self.close_agent(at, pane);
            return None;
        }
        Some(pane)
    }

    /// Put a step in front of the person: nothing is recorded or typed until
    /// they send it.
    pub(in crate::server) fn stage_step(
        &mut self,
        at: usize,
        weave: usize,
        mut staged: Staged,
    ) -> Answer {
        let p = &mut self.projects[at];
        let running = &mut p.teams.on[weave];
        running.next_staged += 1;
        staged.id = format!("{}/st-{}", running.name, running.next_staged);
        let of = running.work.items.iter().find(|i| Some(&i.id) == staged.item.as_ref());
        let lost = of.map(|i| running.work.lost_before(i, &staged.agent)).unwrap_or_default();
        let answer = serde_json::json!({"item": staged.item, "step": null, "state": "staged",
                                        "agent": staged.who(), "staged": staged.id,
                                        "why": staged.why, "lost": lost});
        running.work.staged.push(staged);
        keep(&p.root, running);
        Answer::Ok(answer)
    }

    /// Send a step nobody waits for the answer of. One whose agent cannot be
    /// started goes in front of the person, who can send it once it can; its
    /// lead is told.
    pub(super) fn send_or_stage(&mut self, (at, weave): (usize, usize), step: Staged, by: By) {
        let (who, item) = (step.who(), step.item.clone());
        let words = (step.text.clone(), step.build.clone(), step.said.clone());
        let after = (step.from.clone(), item.clone());
        let Answer::No(code, why) = self.send_step(NOBODY, (at, weave), &who, after, words, by)
        else {
            return;
        };
        let running = &self.projects[at].teams.on[weave];
        // The same words due again while the first still wait are one step.
        let same = |s: &Staged| {
            s.why == Waits::NotStarted && s.who() == who && s.item == item && s.text == step.text
        };
        if running.work.staged.iter().any(same) {
            return;
        }
        let why_waits = match code {
            "not_started" => Waits::NotStarted,
            _ => Waits::Unknown,
        };
        self.stage_step(at, weave, Staged { why: why_waits, edited: false, read: false, ..step });
        let p = &mut self.projects[at];
        let running = &mut p.teams.on[weave];
        if let Some(item) = item
            && running.lead.is_some()
        {
            let said = format!("your step for {who} was not sent and waits for the person: {why}");
            tell(&p.root, running, serde_json::Value::Null, item, said);
            keep(&p.root, running);
        }
        self.tell_weaves(at);
    }

    /// The item's pane of this agent, or this copy of it, while it runs.
    pub(super) fn live_pane(&self, at: usize, item: &Item, who: &str) -> Option<u32> {
        let last = item.steps.iter().rev().find(|s| s.who() == who)?;
        self.projects[at].seat(last.pane)?.running.then_some(last.pane)
    }

    /// The lead takes back a queued or staged step, by its id.
    pub(super) fn unask(&mut self, (at, weave): (usize, usize), id: &str) -> Answer {
        let p = &mut self.projects[at];
        let running = &mut p.teams.on[weave];
        let queued = running.work.queued.iter().position(|q| q.id == id);
        let staged = running.work.staged.iter().position(|s| s.id == id);
        let taken = match (queued, staged) {
            (Some(i), _) => Some(running.work.queued.remove(i)),
            (_, Some(i)) => Some(running.work.staged.remove(i)),
            _ => None,
        };
        let Some(taken) = taken else {
            // A native step no subagent has started: taken back too.
            if self.withdraw_native(at, weave, id, Step::not_started) {
                return Answer::Ok(serde_json::json!({"step": id, "state": "taken_back"}));
            }
            return Answer::No(
                "gone",
                format!("no queued or staged step {id}, nor a native step no subagent started"),
            );
        };
        running.work.cancel(taken.item.as_deref(), &taken.who(), NotAsked::Cancelled);
        keep(&p.root, running);
        Answer::Ok(serde_json::json!({"step": id, "state": "taken_back"}))
    }

    /// A native step that no subagent has started, `ask`, taken out of its
    /// item as if never asked, and its item with it when it had no other:
    /// it never ran, so it holds its agent no longer and counts toward no
    /// limit. What waited for that agent goes.
    pub(super) fn withdraw_native(
        &mut self,
        at: usize,
        weave: usize,
        ask: &str,
        may: fn(&Step) -> bool,
    ) -> bool {
        let p = &mut self.projects[at];
        let running = &mut p.teams.on[weave];
        // Kept, and its file with it: a spawn on its way may still start it.
        if !running.work.withdraw(ask, may) {
            return false;
        }
        keep(&p.root, running);
        self.start_queued(at, weave);
        self.tell_weaves(at);
        true
    }

    /// A taken-back native step whose spawn, start or report came late is
    /// back on its item as it stood, and the lead is told: its place and
    /// its item's.
    pub(super) fn bring_back(
        &mut self,
        at: usize,
        weave: usize,
        k: usize,
    ) -> Option<(usize, usize)> {
        let p = &mut self.projects[at];
        let running = &mut p.teams.on[weave];
        let (found, tells) = running.work.bring_back(k)?;
        tell_all(&p.root, running, tells);
        keep(&p.root, running);
        self.deliver(at, weave);
        Some(found)
    }

    /// The open native step a subagent's hook is about, else, when its agent
    /// has none open, the step of that agent taken back last, brought back.
    pub(super) fn native_step_or_back(
        &mut self,
        at: usize,
        weave: usize,
        sent: &weft_core::signal::Sent,
    ) -> Option<(usize, usize)> {
        if let Some(found) = self.projects[at].teams.on[weave].work.native_step(sent) {
            return Some(found);
        }
        let agent = sent.agent.as_deref()?;
        let running = &self.projects[at].teams.on[weave];
        if running.work.native_at_work(agent) {
            return None;
        }
        let k = running.work.taken_back.iter().rposition(|t| t.step.agent == agent)?;
        self.bring_back(at, weave, k)?;
        self.projects[at].teams.on[weave].work.native_step(sent)
    }

    /// Keep `text` for the lead at `when`, about `item`.
    pub(super) fn wake(
        &mut self,
        (at, weave): (usize, usize),
        item: &str,
        when: &str,
        text: String,
    ) -> Answer {
        let p = &mut self.projects[at];
        let running = &mut p.teams.on[weave];
        if !running.work.items.iter().any(|i| i.id == item) {
            return unknown_item(item);
        }
        if running.work.rests(item) {
            return stopped_item(item);
        }
        let now = crate::turns::now_millis();
        let here = jiff::tz::TimeZone::system();
        let Some(due) = weft_core::weave::wake_time(when, now, &here) else {
            let why = format!(
                "'{when}' is no time: write HH:MM here, HH:MMZ in UTC, or a while such as 30m, 2h, 1d"
            );
            return Answer::No("bad_time", why);
        };
        // The item's other wakes, so a second one for the same check shows.
        let others: Vec<serde_json::Value> = running
            .wakes
            .iter()
            .filter(|w| w.item == item)
            .map(|w| {
                let due = weft_core::weave::wake_said(w.at, &here);
                serde_json::json!({"due": due, "text": w.text})
            })
            .collect();
        running.wakes.push(Timed { item: item.into(), at: due, text });
        keep(&p.root, running);
        let said = weft_core::weave::wake_said(due, &here);
        Answer::Ok(serde_json::json!({"item": item, "at": due, "due": said, "others": others}))
    }

    /// Take back `item`'s wakes at the clock time `when`, set by mistake.
    pub(super) fn unwake(&mut self, (at, weave): (usize, usize), item: &str, when: &str) -> Answer {
        let p = &mut self.projects[at];
        let running = &mut p.teams.on[weave];
        let here = jiff::tz::TimeZone::system();
        let gone: Vec<i64> = running
            .wakes
            .iter()
            .filter(|w| w.item == item && weft_core::weave::wake_at(w.at, when, &here))
            .map(|w| w.at)
            .collect();
        if gone.is_empty() {
            return Answer::No("gone", format!("no wake on {item} at {when}"));
        }
        running.wakes.retain(|w| !(w.item == item && gone.contains(&w.at)));
        keep(&p.root, running);
        let said: Vec<String> =
            gone.iter().map(|&t| weft_core::weave::wake_said(t, &here)).collect();
        Answer::Ok(serde_json::json!({"item": item, "taken_back": said}))
    }

    /// Send what is queued while fewer than `limits.agents_at_once` panes work.
    pub(super) fn start_queued(&mut self, at: usize, weave: usize) {
        self.projects[at].teams.on[weave].work.hold_staged();
        loop {
            let p = &mut self.projects[at];
            let running = &mut p.teams.on[weave];
            if running.held || running.stopping {
                return;
            }
            let Some((next, tells)) = running.work.next(running.trial) else { return };
            tell_all(&p.root, running, tells);
            match next {
                Next::Refused => keep(&p.root, running),
                Next::Stage(step) => _ = self.stage_step(at, weave, step),
                Next::Send(step) => {
                    let by = step.woke.map_or(By::Lead(step.at), By::woken);
                    self.send_or_stage((at, weave), step, by);
                }
            }
        }
    }
}
