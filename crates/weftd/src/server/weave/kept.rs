//! What a team keeps on disk, and how it reads back after a restart.

use super::*;

/// The most of a report's first line an earlier report is named by.
pub(super) const REPORT_LINE_CHARS: usize = 160;

/// Where a step's report is kept whole, for later steps to read.
pub(super) fn report_file(root: &Path, name: &str, ask: &str) -> PathBuf {
    root.join(".fab7/weft/weave").join(name).join("reports").join(format!("{ask}.md"))
}

/// The folder, or the nearest one above it, that holds this weave.
pub(in crate::server) fn home_of(folder: &Path, name: &str) -> Option<PathBuf> {
    let team_md = Path::new(".fab7/weaves").join(name).join("team.md");
    folder.ancestors().find(|dir| dir.join(&team_md).is_file()).map(Path::to_path_buf)
}

/// The weave's folder, read; its problems, one per line, when it does not.
pub(super) fn read_folder(root: &Path, name: &str, harnesses: &[String]) -> Result<Folder, String> {
    read_folder_problems(root, name, harnesses).map_err(|problems| {
        let line = |p: &weft_core::weave::Problem| match p.line {
            Some(n) => format!("{}:{n}: {}", p.file, p.message),
            None => format!("{}: {}", p.file, p.message),
        };
        problems.iter().map(line).collect::<Vec<_>>().join("\n")
    })
}

/// The weave's folder, read, or each problem found.
pub(in crate::server) fn read_folder_problems(
    root: &Path,
    name: &str,
    harnesses: &[String],
) -> Result<Folder, Vec<weft_core::weave::Problem>> {
    let files = crate::server::weave_setup::folder_files(root, name);
    crate::server::weave_setup::read_files(name, &files, harnesses)
}

/// The triggers' next times a weave kept before, as `state.json` holds them.
pub(super) fn kept<T>(
    root: &Path,
    name: &str,
    key: &str,
    of: impl Fn(&serde_json::Value) -> Option<T>,
) -> Vec<Option<T>> {
    let text = std::fs::read_to_string(state_file(root, name)).unwrap_or_default();
    let state: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
    let kept = state["triggers"].as_array().cloned().unwrap_or_default();
    kept.iter().map(|t| of(&t[key])).collect()
}

/// Where the sessions the project's teams ran are kept: none of them is an
/// agent of the person's.
pub(super) fn team_sessions_file(root: &Path) -> PathBuf {
    root.join(".fab7/weft/weave/sessions.json")
}

/// The sessions the project's teams ran, as they are kept.
pub(in crate::server) fn team_sessions(root: &Path) -> std::collections::HashSet<String> {
    let text = std::fs::read_to_string(team_sessions_file(root)).unwrap_or_default();
    serde_json::from_str(&text).unwrap_or_default()
}

pub(super) fn state_file(root: &Path, name: &str) -> PathBuf {
    root.join(".fab7/weft/weave").join(name).join("state.json")
}

/// A check the lead asked to be typed back to it at `at` (milliseconds).
#[derive(Debug, Clone)]
pub(in crate::server) struct Timed {
    pub item: String,
    pub at: i64,
    pub text: String,
}

pub(super) fn kept_wakes(root: &Path, name: &str) -> Vec<Timed> {
    let state = kept_state(root, name);
    let wakes = state["wakes"].as_array().into_iter().flatten();
    wakes
        .filter_map(|w| {
            let text = |k: &str| w[k].as_str().map(str::to_string);
            Some(Timed { item: text("item")?, at: w["at"].as_i64()?, text: text("text")? })
        })
        .collect()
}

/// The steps of every team of the project, as each team keeps them.
pub(in crate::server) fn kept_steps(root: &Path) -> std::collections::HashSet<String> {
    let teams = std::fs::read_dir(root.join(".fab7/weft/weave")).into_iter().flatten().flatten();
    let states = teams.filter_map(|t| Some(kept_state(root, t.file_name().to_str()?)));
    let ids = |state: serde_json::Value| -> Vec<String> {
        let items = state["items"].as_object().into_iter().flat_map(|m| m.values());
        let steps = items.flat_map(|i| i["steps"].as_array().into_iter().flatten());
        steps.filter_map(|s| s["id"].as_str().map(str::to_string)).collect()
    };
    states.flat_map(ids).collect()
}

/// What a weave kept. A step of a run from before steps had an id of their own
/// is known by its Ask's.
pub(super) fn kept_state(root: &Path, name: &str) -> serde_json::Value {
    let mut state: serde_json::Value =
        crate::kept::json(&state_file(root, name)).unwrap_or_default();
    let items = state["items"].as_object_mut().into_iter().flatten();
    for step in items.flat_map(|(_, i)| i["steps"].as_array_mut().into_iter().flatten()) {
        if step["id"].is_null() {
            step["id"] = step["ask"].clone();
        }
    }
    state
}

/// Whether a card still means something once its run's panes are gone: a
/// change offered, a coach that failed or was turned off, a watch that
/// failed.
pub(super) fn outlives_its_panes(card: &serde_json::Value) -> bool {
    matches!(
        card["kind"].as_str(),
        Some("proposal" | "coach_failed" | "coach_held" | "coach_off" | "watch_failed")
    )
}

/// What a team kept, with nothing of panes that are gone: another agent may
/// have their numbers.
pub(super) fn without_panes(kept: &mut serde_json::Value) {
    if let Some(cards) = kept["cards"].as_array_mut() {
        cards.retain(outlives_its_panes);
    }
    for item in kept["items"].as_object_mut().into_iter().flat_map(|m| m.values_mut()) {
        for step in item["steps"].as_array_mut().into_iter().flatten() {
            step["pane"] = serde_json::Value::Null;
        }
    }
    if let Some(coach) = kept["coach"].as_object_mut() {
        coach.insert("pane".into(), serde_json::Value::Null);
        coach.insert("round".into(), false.into());
    }
}

/// The number in a card's id, `<weave>/c-<n>`.
pub(super) fn card_number(card: &serde_json::Value) -> Option<usize> {
    card["id"].as_str()?.rsplit_once("/c-")?.1.parse().ok()
}

/// The runs a weave kept, and its cards that outlive their panes: what a
/// new run of it goes on from. Each step's pane is gone.
/// What a team kept when it last ran: its items, the cards that outlive
/// its panes, its queued steps, and the sessions of the steps whose panes
/// closed with it.
pub(super) struct Restored {
    pub(super) items: Vec<Item>,
    pub(super) cards: Vec<serde_json::Value>,
    pub(super) queued: Vec<Staged>,
    pub(super) staged: Vec<Staged>,
    pub(super) closed_idle: Vec<(String, String, String)>,
    /// The mail its lead had not received, queued again.
    pub(super) mail: Vec<Mail>,
}

pub(super) fn restored(root: &Path, name: &str) -> Restored {
    let state = kept_state(root, name);
    let items =
        state["items"].as_object().into_iter().flatten().map(|(id, i)| item_of(id, i)).collect();
    let cards = state["cards"].as_array().into_iter().flatten();
    let cards = cards.filter(|c| outlives_its_panes(c)).cloned().collect();
    let steps = |key: &str| -> Vec<Staged> {
        let all = state[key].as_array().into_iter().flatten();
        all.map(staged_of).collect()
    };
    let queued = steps("queued");
    let staged = steps("staged");
    let unread = state["unread"].as_array().into_iter().flatten();
    let mail = unread.enumerate().map(|(n, m)| mail_of(n, m)).collect();
    let steps = state["items"].as_object().into_iter().flat_map(|m| m.values());
    let steps = steps.flat_map(|i| i["steps"].as_array().into_iter().flatten());
    let closed = steps
        .filter_map(|st| {
            let s = &st["session"];
            Some((text(&st["id"])?, text(&s["harness"])?, text(&s["session"])?))
        })
        .collect();
    Restored { items, cards, queued, staged, closed_idle: closed, mail }
}

fn text(v: &serde_json::Value) -> Option<String> {
    v.as_str().map(str::to_string)
}

fn item_of(id: &str, i: &serde_json::Value) -> Item {
    Item {
        id: id.to_string(),
        at: i["at"].as_i64().unwrap_or_default(),
        learned: text(&i["learned"]),
        ready_at: i["ready_at"].as_i64(),
        from: text(&i["from"]),
        steps: i["steps"].as_array().into_iter().flatten().map(step_of).collect(),
        state: ItemState::of(&i["state"]),
        cancelled: i["cancelled"].as_array().cloned().unwrap_or_default(),
        without: serde_json::from_value(i["without"].clone()).unwrap_or_default(),
        by_person: i["by_person"].as_array().into_iter().flatten().filter_map(text).collect(),
        stalls: 0,
        said: text(&i["said"]),
        trial: i["trial"] == true,
        began: Some(Began::of(&i["began"])).filter(|b| *b != Began::Unknown),
        stopped_at: i["stopped_at"].as_i64(),
        asked: serde_json::from_value(i["asked"].clone()).unwrap_or_default(),
    }
}

fn step_of(st: &serde_json::Value) -> Step {
    // A step at work when the team stopped never reports: its new lead is
    // told of it once (`kept_runs`), and from then it stands stopped.
    let open = StepState::of(&st["state"]).in_flight() && st["reply"].is_null();
    // Kept unproven with its report, before a report closed it.
    let reported = st["state"] == "unproven" && !st["reply"].is_null();
    Step {
        id: text(&st["id"]).unwrap_or_default(),
        tried: serde_json::from_value(st["tried"].clone()).unwrap_or_default(),
        ask: text(&st["ask"]),
        title: text(&st["title"]).unwrap_or_default(),
        failed_at: serde_json::from_value(st["failed_at"].clone()).unwrap_or_default(),
        told: Vec::new(),
        agent: text(&st["agent"]).unwrap_or_default(),
        worker: st["worker"].as_u64().and_then(|n| n.try_into().ok()),
        pane: GONE,
        plans: None,
        state: match (open, reported) {
            (true, _) => StepState::Stopped,
            (_, true) => StepState::Reported,
            _ => StepState::of(&st["state"]),
        },
        reply: text(&st["reply"]),
        cause: match open {
            true => Some(STOPPED_BEFORE.into()),
            false => text(&st["cause"]),
        },
        typed: text(&st["words"]).map(String::into_bytes),
        retried: st["retried"] == true,
        sent_at: st["sent_at"].as_i64(),
        reported_at: st["reported_at"].as_i64(),
        answers: st["answers"].as_array().into_iter().flatten().filter_map(text).collect(),
        goal: false,
        child: text(&st["child"]),
        asks: false,
        known: true,
        missed: 0,
        heard_at: None,
        stalled: false,
        replaced: st["replaced"] == true,
        session: Some(st["session"].clone()).filter(|v| v.is_object()),
    }
}

fn staged_of(q: &serde_json::Value) -> Staged {
    Staged {
        id: text(&q["id"]).unwrap_or_default(),
        at: q["at"].as_i64().unwrap_or_default(),
        agent: text(&q["agent"]).unwrap_or_default(),
        worker: q["worker"].as_u64().and_then(|n| n.try_into().ok()),
        item: text(&q["item"]),
        from: text(&q["from"]),
        text: text(&q["text"]).unwrap_or_default(),
        build: text(&q["build"]),
        why: Waits::of(&q["why"]),
        edited: q["edited"] == true,
        read: q["read"] == true,
        woke: Some(Woke::of(&q["woke"])).filter(|w| *w != Woke::Unknown),
        said: serde_json::from_value(q["said"].clone()).unwrap_or_default(),
    }
}

/// The `n`th message the lead has not read.
fn mail_of(n: usize, m: &serde_json::Value) -> Mail {
    Mail {
        id: text(&m["id"]).unwrap_or_else(|| format!("m-{}", n + 1)),
        kind: MailKind::of(&m["kind"]),
        from: text(&m["from"]).unwrap_or_default(),
        item: text(&m["item"]).unwrap_or_default(),
        step: text(&m["step"]).unwrap_or_default(),
        text: text(&m["text"]).unwrap_or_default(),
        state: MailState::Queued,
    }
}

/// What a new lead is told of the runs it goes on from: none when there
/// are none.
pub(super) fn kept_runs(root: &Path, name: &str) -> String {
    let items = &kept_state(root, name)["items"];
    if items.as_object().is_none_or(|m| m.is_empty()) {
        return String::new();
    }
    let runs = serde_json::to_string_pretty(items).unwrap_or_default();
    let steps = items.as_object().into_iter().flat_map(|m| m.values());
    let steps = steps.flat_map(|i| i["steps"].as_array().into_iter().flatten());
    let open: Vec<&str> = steps
        .filter(|s| matches!(s["state"].as_str(), Some("sending" | "delivered" | "unproven")))
        .filter(|s| s["reply"].is_null())
        .filter_map(|s| s["id"].as_str())
        .collect();
    match open.is_empty() {
        true => runs,
        false => format!(
            "{runs}\n\nSteps at work when the team stopped, their effects unknown: read each \
             one's state first (weft weave --step <step>): {}",
            open.join(", ")
        ),
    }
}

/// A team's state as `state.json` keeps it: what clients show, and the mail
/// its lead has not received, which a new run goes on from.
pub(super) fn state_text(name: &str, running: Option<&Running>) -> String {
    let mut state = state_value(name, running);
    if let Some(r) = running {
        let unread = r.work.mail.iter().filter(|m| unread(m)).map(mail_value);
        state["unread"] = unread.collect::<Vec<_>>().into();
        keep_words(&mut state, r);
        keep_the_persons_words(&mut state, r);
    }
    let mut text = serde_json::to_string_pretty(&state).unwrap_or_default();
    text.push('\n');
    text
}

/// What the person said that each item, and each step that waits, is for:
/// only the team's own record needs it.
pub(super) fn keep_the_persons_words(state: &mut serde_json::Value, r: &Running) {
    for i in r.work.items.iter().filter(|i| !i.asked.is_empty()) {
        state["items"][&i.id]["asked"] = serde_json::json!(i.asked);
    }
    for (key, waits) in [("staged", &r.work.staged), ("queued", &r.work.queued)] {
        for (n, s) in waits.iter().enumerate().filter(|(_, s)| !s.said.is_empty()) {
            state[key][n]["said"] = serde_json::json!(s.said);
        }
    }
}

/// The words of each step that may go again, beside it: only its own record
/// needs them.
pub(super) fn keep_words(state: &mut serde_json::Value, r: &Running) {
    for s in r.work.items.iter().flat_map(|i| i.steps.iter().map(move |s| (i, s))) {
        let (item, s) = s;
        let Some(words) = s.typed.as_ref().filter(|_| s.unsettled()) else { continue };
        let steps = state["items"][&item.id]["steps"].as_array_mut().into_iter().flatten();
        for step in steps.filter(|v| v["id"] == s.id.as_str()) {
            step["words"] = String::from_utf8_lossy(words).into_owned().into();
            step["retried"] = s.retried.into();
        }
    }
}

pub(super) fn state_value(name: &str, running: Option<&Running>) -> serde_json::Value {
    let lead = running
        .map(|r| serde_json::json!({"pane": r.lead, "since": r.since, "received": r.received}));
    let items: serde_json::Map<String, serde_json::Value> = running
        .into_iter()
        .flat_map(|r| &r.work.items)
        .map(|i| {
            let reply = |s: &Step| running.and_then(|r| first_line_of_report(r, &s.id));
            (i.id.clone(), item_value(i, &reply))
        })
        .collect();
    let cards = running.map(|r| r.cards.clone()).unwrap_or_default();
    let staged: Vec<_> = running
        .into_iter()
        .flat_map(|r| &r.work.staged)
        .map(|s| {
            let item = running.and_then(|r| {
                Some((r, r.work.items.iter().find(|i| Some(&i.id) == s.item.as_ref())?))
            });
            let lost = item.map(|(r, i)| r.work.lost_before(i, &s.agent)).unwrap_or_default();
            let step = serde_json::json!({"id": s.id, "agent": s.agent, "item": s.item, "from": s.from,
                                    "worker": s.worker, "lost": lost,
                                    "text": s.text, "why": s.why, "at": s.at,
                                    "read": s.read, "build": s.build, "edited": s.edited});
            with_woke(step, s)
        })
        .collect();
    let queued: Vec<_> = running
        .into_iter()
        .flat_map(|r| &r.work.queued)
        .map(|s| {
            let step = serde_json::json!({"id": s.id, "agent": s.agent, "item": s.item, "text": s.text,
                                    "worker": s.worker,
                                    "why": s.why, "from": s.from, "build": s.build, "at": s.at});
            with_woke(step, s)
        })
        .collect();
    let triggers: Vec<_> = running
        .into_iter()
        .flat_map(|r| r.next.iter().enumerate().map(move |(i, n)| (r, i, n)))
        .map(|(r, i, n)| serde_json::json!({"next": n, "last": r.last.get(i).cloned().flatten()}))
        .collect();
    let trial = running.is_some_and(|r| r.trial);
    let held = running.is_some_and(|r| r.held);
    let stopping = running.is_some_and(|r| r.stopping);
    let wakes: Vec<_> = running
        .into_iter()
        .flat_map(|r| &r.wakes)
        .map(|w| serde_json::json!({"item": w.item, "at": w.at, "text": w.text}))
        .collect();
    let friction = running.map(|r| r.friction.clone()).unwrap_or_default();
    let coach = running.map(|r| {
        let c = &r.coach;
        serde_json::json!({"pane": c.pane, "round": c.round, "base": c.base, "due": c.due, "at": c.at,
                           "reads_from": c.reads_from, "changes": c.changes,
                           "issues": c.issues})
    });
    serde_json::json!({"weave": name, "lead": lead, "items": items, "staged": staged,
                       "queued": queued, "triggers": triggers, "cards": cards, "trial": trial,
                       "running": running.is_some(), "held": held, "stopping": stopping,
                       "wakes": wakes, "friction": friction, "coach": coach})
}

/// A waiting step with what woke the team for it, if that is what it is.
pub(super) fn with_woke(mut step: serde_json::Value, s: &Staged) -> serde_json::Value {
    if let Some(woke) = s.woke {
        step["woke"] = woke.word().into();
    }
    step
}

/// An item as `state.json` keeps it, each step with the `reply` it has now,
/// else the one it was kept with.
pub(super) fn item_value(i: &Item, reply: &dyn Fn(&Step) -> Option<String>) -> serde_json::Value {
    let steps: Vec<_> = i
        .steps
        .iter()
        .map(|s| {
            let reply = reply(s).or_else(|| s.reply.clone());
            let pane = (s.pane != GONE && s.pane != NATIVE).then_some(s.pane);
            serde_json::json!({"id": s.id, "tried": s.tried, "ask": s.ask, "agent": s.agent, "pane": pane,
                               "state": s.state, "title": s.title, "failed_at": s.failed_at,
                               "reply": reply, "cause": s.cause, "session": s.session,
                               "sent_at": s.sent_at, "reported_at": s.reported_at,
                               "answers": s.answers, "child": s.child,
                               "replaced": s.replaced, "worker": s.worker})
        })
        .collect();
    serde_json::json!({"from": i.from, "state": i.state, "steps": steps, "title": i.title(),
                       "said": i.said, "at": i.at, "ready_at": i.ready_at,
                       "learned": i.learned, "by_person": i.by_person,
                       "cancelled": i.cancelled, "without": i.without, "trial": i.trial,
                       "began": i.began, "stopped_at": i.stopped_at})
}

/// The first line with words of what the step's agent said last, once its
/// turn ended and it was reported.
pub(super) fn first_line_of_report(r: &Running, step: &str) -> Option<String> {
    let report = r.work.mail.iter().rev().find(|m| m.kind == MailKind::Report && m.step == step)?;
    first_words(&report.text).map(str::to_string)
}

/// Write the kept state of a weave that does not run.
pub(super) fn keep_state(root: &Path, name: &str, state: &serde_json::Value) {
    let text = serde_json::to_string_pretty(state).unwrap_or_default();
    crate::kept::write_or_say(&state_file(root, name), format!("{text}\n"));
}

/// Write the weave's state as it is now.
pub(in crate::server) fn keep(root: &Path, running: &Running) {
    crate::kept::write_or_say(
        &state_file(root, &running.name),
        state_text(&running.name, Some(running)),
    );
}

impl Session {
    /// A session one of the project's teams' steps had, by its key
    /// `harness/id`: it stands in no list of the person's, and is read all
    /// the same.
    pub(in crate::server) fn team_step_session(
        &self,
        at: usize,
        key: &str,
    ) -> Option<(String, String)> {
        let (harness, id) = key.split_once('/')?;
        let p = &self.projects[at];
        let is = |v: &serde_json::Value| v["harness"] == harness && v["session"] == id;
        let running = p.teams.on.iter().flat_map(|w| &w.work.items).flat_map(|i| &i.steps);
        let ran = running.filter_map(|s| s.session.as_ref()).any(is);
        let kept = || {
            p.teams.shown.folders.keys().any(|name| {
                let state = kept_state(&p.root, name);
                let items = state["items"].as_object().into_iter().flat_map(|m| m.values());
                items
                    .flat_map(|i| i["steps"].as_array().into_iter().flatten())
                    .any(|s| is(&s["session"]))
            })
        };
        (ran || kept()).then(|| (harness.to_string(), id.to_string()))
    }

    /// Each step whose agent's session is known keeps it, so that it can be
    /// opened once its pane is gone.
    pub(super) fn steps_keep_sessions(&mut self, at: usize) {
        let p = &mut self.projects[at];
        let seats: std::collections::HashMap<u32, serde_json::Value> = p
            .roster
            .agents
            .iter()
            .filter_map(|a| {
                let seat = p.seat(a.pane)?;
                Some((
                    a.pane,
                    serde_json::json!({"harness": seat.harness, "session": seat.session?}),
                ))
            })
            .collect();
        let steps =
            p.teams.on.iter_mut().flat_map(|w| &mut w.work.items).flat_map(|i| &mut i.steps);
        for step in steps.filter(|s| s.session.is_none()) {
            step.session = seats.get(&step.pane).cloned();
        }
    }

    /// Each session a team's lead, coach or step pane holds now is the
    /// team's, here and after a restart; whether one was new.
    pub(in crate::server) fn note_team_sessions(&mut self, at: usize) -> bool {
        let p = &self.projects[at];
        let held: Vec<String> =
            team_panes(p).into_iter().filter_map(|pane| p.seat(pane)?.session).collect();
        let p = &mut self.projects[at];
        let mut new = false;
        for session in held {
            new |= p.teams.sessions.insert(session);
        }
        if new {
            let mut all: Vec<&String> = p.teams.sessions.iter().collect();
            all.sort();
            let mut text = serde_json::to_string_pretty(&all).unwrap_or_default();
            text.push('\n');
            crate::kept::write_or_say(&team_sessions_file(&p.root), text);
        }
        new
    }
}
