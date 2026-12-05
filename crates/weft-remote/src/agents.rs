//! The agents on this machine, as a device sees them (remote.md §5, §6): one
//! list across every open project, each agent named by an id that stays the
//! same for as long as its pane lives, and its turn as the daemon reported
//! it. Nothing here works out NEEDS YOU: `waiting` is the daemon's word.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use serde_json::{Value, json};
use weft_core::board::{Act, Board, PaneInfo};
use weft_core::harness::Harnesses;
use weft_core::ledger::Unit;
use weft_core::readiness::Readiness;
use weft_core::routing::Routing;
use weft_core::turns::Turn;
use weft_core::workspace::Needs;
use weft_proto::{Call, Event};

/// Why a device's message was refused: a code, and a sentence.
pub type Refusal = (&'static str, String);

/// The first 12 hex digits of the SHA-256 of a project's path, as Weft's
/// own receipts key a project.
pub use weft_core::sessions::project_key;

/// An agent's id on the remote wire: `3f9a1c07b2de-4`.
pub fn agent_id(key: &str, pane: u32) -> String {
    format!("{key}-{pane}")
}

/// One project's agents, kept from its `project.open` answer and events.
pub struct Project {
    pub key: String,
    /// The folder's name, which is what the person calls it.
    pub name: String,
    panes: Vec<PaneInfo>,
    turns: Vec<Option<Turn>>,
    /// Whether the person read each pane's wait, in the panes' order.
    read: Vec<bool>,
    /// Each harness's title, by id.
    titles: HashMap<String, String>,
    /// Each pane's turn as last listed, and since when (milliseconds).
    since: HashMap<u32, (&'static str, i64)>,
    /// The board: the tree, and the works a device acts on.
    units: Vec<Unit>,
    /// The record as units of work, as the daemon built it.
    work: weft_core::work::Work,
    /// The Eval record behind each check, as the daemon read it.
    records: Value,
    /// The project's sessions weftd carries as they are (the running, those
    /// panes hold, and the newest ended), how many earlier ones it lists a page at a time, the
    /// earlier ones a device has read so far, by id, and the Mac's distance
    /// from UTC, in milliseconds.
    sessions: Vec<weft_core::sessions::Row>,
    earlier: usize,
    paged: HashMap<String, weft_core::sessions::Row>,
    zone: i64,
    /// What each harness is short of, by the daemon's word.
    readiness: Value,
    routing: Routing,
    /// The harnesses the person can start here, fresh, and each one's
    /// command line, as `agents.available` last answered.
    starts: Vec<(String, String)>,
    /// The harness files, as the daemon read them: how to resume a session.
    files: Harnesses,
    /// What the project still needs before RingFrame is set up in it, if it
    /// is not.
    setup: Option<Needs>,
    /// How each harness stands, as the machine's setup view last said it.
    standing: Value,
    /// Whether agents started here from now on run in turbo mode.
    turbo: bool,
    /// Reopened after weftd ended uncleanly, at this time,
    /// until someone acts in it.
    reopened: Option<i64>,
    /// The closed Evals already told of, or closed before it opened; and
    /// the weaves' staged steps and ready items, by their push's tag.
    told: HashSet<String>,
    /// Each weave's state, by name, as weftd last told it.
    weaves: HashMap<String, Value>,
    /// The templates a new weave can be written from, as the open answered.
    templates: Vec<String>,
    /// Each pane Weft is opening, by pane: its steps, whether its agent
    /// never took what Weft typed, and since when (milliseconds).
    opening: HashMap<u32, Value>,
}

/// What weftd said of the panes it is opening, each timed from `at`.
fn openings(panes: &[weft_proto::Opening], at: i64) -> HashMap<u32, Value> {
    panes
        .iter()
        .map(|o| {
            let since = at - i64::try_from(o.age_ms).unwrap_or(0);
            (o.pane, json!({"steps": o.steps, "stuck": o.stuck, "since": since}))
        })
        .collect()
}

/// Every push a weave's state holds: its staged steps and its ready items.
fn weave_news(weave: &str, state: &Value, project: &str, count: usize) -> Vec<(String, Value)> {
    let list = |k: &str| state[k].as_array().cloned().unwrap_or_default();
    let staged =
        list("staged").into_iter().map(|s| crate::push::staged_payload(weave, &s, project, count));
    let ready = list("cards")
        .into_iter()
        .filter(|c| c["kind"] == "ready")
        .map(|c| crate::push::ready_payload(weave, &c, project, count));
    staged.chain(ready).map(|p| (p["tag"].as_str().unwrap_or_default().to_string(), p)).collect()
}

/// Stop a running Eval: weftd shows its one dialog.
fn stop(m: &Value) -> Result<Call, Refusal> {
    let Some(eval) = m["eval"].as_str().filter(|e| !e.is_empty()) else {
        return Err(("bad_request", "Stop names the Eval it stops".into()));
    };
    Ok(Call::Act {
        act: "stop".into(),
        unit: None,
        pane: None,
        text: None,
        eval: Some(eval.to_string()),
        start: None,
        draft: None,
    })
}

impl Project {
    /// From what `project.open` answered for `path`.
    pub fn opened(path: &Path, answer: &Value) -> Self {
        let titles = answer["harnesses"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|h| {
                Some((h["name"].as_str()?.to_string(), h["title"].as_str()?.to_string()))
            })
            .collect();
        let mut p = Project {
            key: project_key(path),
            name: path.file_name().map_or_else(
                || path.to_string_lossy().into_owned(),
                |n| n.to_string_lossy().into_owned(),
            ),
            panes: weft_proto::panes_of(&answer["panes"]).unwrap_or_default(),
            turns: serde_json::from_value(answer["agents"]["panes"].clone()).unwrap_or_default(),
            read: serde_json::from_value(answer["agents"]["read"].clone()).unwrap_or_default(),
            titles,
            since: HashMap::new(),
            units: serde_json::from_value(answer["units"].clone()).unwrap_or_default(),
            work: serde_json::from_value(answer["work"].clone()).unwrap_or_default(),
            records: answer["records"].clone(),
            sessions: serde_json::from_value(answer["agents"]["sessions"].clone())
                .unwrap_or_default(),
            earlier: answer["agents"]["earlier"].as_u64().unwrap_or(0) as usize,
            paged: HashMap::new(),
            zone: answer["agents"]["zone"].as_i64().unwrap_or(0),
            readiness: answer["readiness"].clone(),
            routing: Routing::opened(&answer["routing"]),
            starts: Vec::new(),
            files: serde_json::from_value(answer["harnesses"].clone()).unwrap_or_default(),
            setup: serde_json::from_value(answer["setup"].clone()).unwrap_or_default(),
            standing: Value::Null,
            turbo: answer["turbo"].as_bool().unwrap_or(false),
            reopened: answer["reopened"].as_i64(),
            told: answer["records"]
                .as_object()
                .map(|r| r.keys().cloned().collect())
                .unwrap_or_default(),
            weaves: HashMap::new(),
            templates: serde_json::from_value(answer["weave_templates"].clone())
                .unwrap_or_default(),
            opening: openings(
                &serde_json::from_value::<Vec<_>>(answer["opening"].clone()).unwrap_or_default(),
                now(),
            ),
        };
        for state in answer["weaves"].as_array().into_iter().flatten() {
            p.weave_told(state);
        }
        p.stamp(now());
        p
    }

    /// A weave's view, as weftd told it. What it held when this first heard
    /// of it is not news.
    fn weave_told(&mut self, state: &Value) {
        let name = state["weave"].as_str().unwrap_or_default().to_string();
        if state["gone"] == true {
            self.weaves.remove(&name);
            return;
        }
        if !self.weaves.contains_key(&name) {
            let tags = weave_news(&name, state, &self.name, 0).into_iter().map(|(t, _)| t);
            self.told.extend(tags);
        }
        self.weaves.insert(name, state.clone());
    }

    /// The templates a new weave can be written from, by name.
    pub fn templates(&self) -> &[String] {
        &self.templates
    }

    /// Each weave here, running or not, by name, as weftd last told it.
    pub fn weaves(&self) -> Vec<Value> {
        let mut names: Vec<&String> = self.weaves.keys().collect();
        names.sort();
        names.into_iter().map(|n| self.weaves[n].clone()).collect()
    }

    /// Take an event; whether the list a device sees changed.
    pub fn heard(&mut self, event: &Event) -> bool {
        match event {
            Event::Panes { panes } => self.panes = panes.clone(),
            Event::Added { pane, harness, spec, turbo } => {
                if self.panes.iter().any(|p| p.pane == *pane) {
                    return false;
                }
                self.panes.push(PaneInfo {
                    pane: *pane,
                    harness: harness.clone(),
                    spec: spec.clone(),
                    running: true,
                    turbo: *turbo,
                    judge: None,
                });
            }
            Event::Exited { pane } => match self.panes.iter_mut().find(|p| p.pane == *pane) {
                Some(p) => p.running = false,
                None => return false,
            },
            Event::Agents { panes, read, changed, gone, earlier, zone } => {
                self.zone = *zone;
                self.turns = panes.clone();
                self.read = read.clone();
                weft_core::sessions::apply(&mut self.sessions, changed, gone);
                self.earlier = *earlier;
                // A row read earlier that is carried now is the daemon's word.
                for r in changed {
                    self.paged.remove(&r.id);
                }
            }
            Event::Units { units, records, work } => {
                self.units = units.clone();
                self.records = records.clone();
                self.work = work.clone();
            }
            Event::Readiness { states } => self.readiness = states.clone(),
            Event::Workspace { setup, .. } => self.setup = *setup,
            Event::Setup { view } => {
                self.standing = view["rows"].clone();
                return false;
            }
            Event::Turbo { on } => self.turbo = *on,
            Event::Opening { panes } => self.opening = openings(panes, now()),
            Event::Reopened { since } => self.reopened = *since,
            Event::Weave { state } => {
                self.weave_told(state);
                return false;
            }
            _ => return false,
        }
        self.stamp(now());
        true
    }

    /// The weaves' steps staged and items made ready since last asked, each
    /// once, as `(tag, payload)`.
    pub fn weave_pushes(&mut self, count: usize) -> Vec<(String, Value)> {
        let all: Vec<(String, Value)> = self
            .weaves
            .iter()
            .flat_map(|(name, state)| weave_news(name, state, &self.name, count))
            .collect();
        all.into_iter().filter(|(tag, _)| self.told.insert(tag.clone())).collect()
    }

    /// The Evals closed since last asked, each once, with what each asks of
    /// the person.
    pub fn finished(&mut self) -> Vec<crate::push::Finished> {
        let Some(records) = self.records.as_object() else { return Vec::new() };
        let mut out = Vec::new();
        for (eval, record) in records {
            let Ok(notice) = serde_json::from_value(record["notice"].clone()) else { continue };
            let Some(unit) = self.work.of_eval(eval) else { continue };
            if !self.told.insert(eval.clone()) {
                continue;
            }
            let root = self.root_of(unit);
            let harness = self.titles.get(&root.harness).cloned().unwrap_or(root.harness);
            out.push(crate::push::Finished {
                notice,
                unit: unit.root.clone(),
                eval: eval.clone(),
                title: root.title,
                harness,
            });
        }
        out
    }

    /// Whether this project has a pane with this number.
    pub fn has(&self, pane: u32) -> bool {
        self.panes.iter().any(|p| p.pane == pane)
    }

    /// The key the pane's harness keeps its own history behind (M3.6), from
    /// its harness file; none for one that prints into the terminal's.
    pub fn transcript(&self, pane: u32) -> Option<String> {
        let (harness, _) = self.harness(pane)?;
        self.files.find(harness)?.transcript.clone()
    }

    /// The pane's harness id and title.
    pub fn harness(&self, pane: u32) -> Option<(&str, &str)> {
        let p = self.panes.iter().find(|p| p.pane == pane)?;
        let title = self.titles.get(&p.harness).map_or(p.harness.as_str(), String::as_str);
        Some((p.harness.as_str(), title))
    }

    /// The turn a device is shown for the pane at `i`.
    fn turn(&self, i: usize) -> &'static str {
        if !self.panes[i].running {
            return "ended";
        }
        let turn = self.turns.get(i).copied().flatten();
        let asked = weft_core::turns::asked_panes(&self.panes[i..=i], &self.sessions)[0];
        match turn {
            // A turn that ended with a reply asking its person needs them too.
            Some(Turn::Waiting) => "waiting",
            _ if weft_core::turns::needs_you(turn, asked) => "waiting",
            Some(Turn::Working) => "working",
            Some(Turn::TurnEnded | Turn::Ended) => "ended",
            // Started and heard nothing yet, or said it is at its input.
            Some(Turn::Ready) | None => "ready",
        }
    }

    /// The act put forward for the pane at `i` once its turn has ended, for
    /// its session's latest work: `eval`, `seal`, or none.
    fn next_act(&self, i: usize) -> Option<&'static str> {
        use weft_core::board::Act;
        let p = &self.panes[i];
        let session = self.sessions.iter().find(|r| r.pane == Some(p.pane))?;
        // A turn that ended asking its person waits on them, not on an Eval.
        let turn = self.turns.get(i).copied().flatten().filter(|_| !session.asked);
        match weft_core::board::suggested_for(&self.units, &session.id, turn)? {
            Act::Eval => Some("eval"),
            Act::Seal => Some("seal"),
            _ => None,
        }
    }

    /// Note when each pane's turn changed.
    fn stamp(&mut self, at: i64) {
        let turns: Vec<_> =
            (0..self.panes.len()).map(|i| (self.panes[i].pane, self.turn(i))).collect();
        self.since.retain(|pane, _| turns.iter().any(|(p, _)| p == pane));
        for (pane, turn) in turns {
            match self.since.get(&pane) {
                Some((was, _)) if *was == turn => {}
                _ => {
                    self.since.insert(pane, (turn, at));
                }
            }
        }
    }

    /// This project's rows of the `agents` message; a judge's names its Eval.
    pub fn rows(&self) -> Vec<Value> {
        (0..self.panes.len())
            .map(|i| {
                let p = &self.panes[i];
                let (harness, title) = self.harness(p.pane).unwrap_or_default();
                json!({
                    "agent": agent_id(&self.key, p.pane),
                    "project": self.name,
                    "harness": harness,
                    "title": title,
                    "turn": self.turn(i),
                    "read": self.read.get(i).copied().unwrap_or(false),
                    "running": p.running,
                    "since": self.since.get(&p.pane).map_or(0, |(_, at)| *at),
                    "next": self.next_act(i),
                    "judge": p.judge,
                    "opening": self.opening.get(&p.pane),
                })
            })
            .collect()
    }

    /// This project's row of the `tree` message (remote.md §6):
    /// weft-core's AGENTS and WORK, the earlier sessions and the earlier
    /// sealed units as counts, each session a Weft pane holds naming its agent.
    pub fn tree(&self) -> Value {
        let project = self.rows_of(Some(weft_core::tree::Fold::Sealed));
        let mut row = serde_json::to_value(&project).unwrap_or_default();
        for (a, at) in project
            .agents
            .rows
            .iter()
            .zip(row["agents"]["rows"].as_array_mut().into_iter().flatten())
        {
            at["agent"] = a.pane.map(|p| agent_id(&self.key, p)).into();
        }
        row["turbo"] = self.turbo.into();
        row["reopened"] = self.reopened.into();
        row
    }

    /// This project's tree, with `fold` folded, if any.
    fn rows_of(&self, fold: Option<weft_core::tree::Fold>) -> weft_core::tree::Project {
        let ready = |h: &str| Readiness::of_word(self.readiness[h].as_str());
        let facts = weft_core::tree::Facts {
            name: &self.name,
            units: &self.units,
            panes: &self.panes,
            agents: &self.turns,
            sessions: &self.sessions,
            earlier: self.earlier,
            work: &self.work,
            readiness: &ready,
            routing: &self.routing,
            setup: self.setup,
        };
        weft_core::tree::rows(&[facts], &|_, f| Some(f) == fold).remove(0)
    }

    /// Take what `agents.available` answered; whether it changed.
    pub fn available(&mut self, answer: &Value) -> bool {
        let starts: Vec<(String, String)> = answer["starts"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|s| s["session"].is_null())
            .filter_map(|s| {
                Some((s["harness"].as_str()?.to_string(), s["spec"].as_str()?.to_string()))
            })
            .collect();
        let changed = starts != self.starts;
        self.starts = starts;
        changed
    }

    /// This project's rows of the `harnesses` message: what can be started.
    /// Every harness this Weft supports, for Settings: its title, its own
    /// version and the one it was verified with, how it stands, as a mark
    /// and a word or two, and what an Eval judge there takes.
    pub fn supported(&self) -> Value {
        supported(&self.files, &self.standing)
    }
}

/// Each harness Weft has a file for, and how it stands as the machine's
/// setup view said: what Settings lists, with or without a project open.
pub fn supported(files: &Harnesses, standing: &Value) -> Value {
    use weft_core::onboarding::State;
    let rows = standing.as_array().map(Vec::as_slice).unwrap_or_default();
    files
        .0
        .iter()
        .map(|h| {
            let row = rows.iter().find(|r| r["name"] == h.name.as_str());
            let state: Option<State> =
                row.and_then(|r| serde_json::from_value(r["state"].clone()).ok());
            json!({
                "harness": h.name, "title": h.title,
                "version": row.and_then(|r| r["version"].as_str()),
                "verified": h.conversation.as_ref().map(|c| c.verified.clone()),
                "mark": state.as_ref().map_or("?", State::mark),
                "state": state.as_ref().map_or("", State::label),
                "eval": h.eval,
            })
        })
        .collect()
}

impl Project {
    pub fn harnesses(&self) -> Vec<Value> {
        self.starts
            .iter()
            .map(|(h, _)| {
                let title = self.titles.get(h).map_or(h.as_str(), String::as_str);
                json!({"project": self.name, "harness": h, "title": title})
            })
            .collect()
    }

    /// The harness an act has to happen in when no agent of it runs, and
    /// the session that route names, as AGENTS reads it:
    /// the one its work was asked in, never a harness's latest.
    pub fn missing(&self, m: &Value) -> Option<(String, Value)> {
        let (act, unit) = match m["act"].as_str()? {
            "eval" => (Act::Eval, self.routed_by(m)),
            "seal" => (Act::Seal, self.routed_by(m)),
            "proceed" => (Act::Proceed, m["unit"].as_str().map(str::to_string)),
            _ => return None,
        };
        let at = self.units.iter().position(|u| Some(&u.ask_id) == unit.as_ref())?;
        let harness = self.board(Some(at), None, |b| b.missing_agent(act))?;
        let session = self.units[at].session_ref.as_deref().and_then(|id| self.session_row(id));
        Some((harness, session.map(|r| self.agent_json(r)).unwrap_or(Value::Null)))
    }

    /// The unit of work an Eval or a Seal acts on: named by any of its Asks
    /// (`unit`), or a Seal by its Eval (`eval`).
    fn unit_of(&self, m: &Value) -> Option<&weft_core::work::UnitOfWork> {
        match (m["unit"].as_str(), m["eval"].as_str()) {
            (Some(id), _) => self.work.of_ask(id),
            (None, Some(id)) => self.work.of_eval(id),
            _ => None,
        }
    }

    /// The Ask an act on a unit is routed by: its newest open composed one.
    fn routed_by(&self, m: &Value) -> Option<String> {
        self.unit_of(m).and_then(|u| u.route.clone())
    }

    /// A unit's root Ask, whose title and harness are the unit's.
    fn root_of(&self, u: &weft_core::work::UnitOfWork) -> Unit {
        self.units.iter().find(|a| a.ask_id == u.root).cloned().unwrap_or_default()
    }

    /// The board's why-not for `act` with that Ask selected.
    fn ready(&self, act: Act, ask: Option<&str>) -> Option<weft_core::tree::Why> {
        let at = ask.and_then(|id| self.units.iter().position(|x| x.ask_id == id));
        self.board(at, None, |b| b.not_ready(act))
    }

    fn eval_why(&self, u: &weft_core::work::UnitOfWork) -> Option<weft_core::tree::Why> {
        weft_core::work::eval_why(u, &self.root_of(u), &|a| self.ready(Act::Eval, a))
    }

    fn unit_seal_why(&self, u: &weft_core::work::UnitOfWork) -> Option<weft_core::tree::Why> {
        weft_core::work::seal_why(&self.work, u, &self.root_of(u), &|a| self.ready(Act::Seal, a))
    }

    /// A unit of work's Details: its workflow and its acts.
    pub fn work(&self, id: &str) -> Result<Value, Refusal> {
        let u = self.work.of_ask(id).ok_or(("no_unit", format!("{id} is not on the board")))?;
        let judges =
            |e: &str| self.records.get(e).and_then(|v| serde_json::from_value(v.clone()).ok());
        let d = weft_core::offers::unit_detail(
            u,
            &self.units,
            &self.work.record,
            &judges,
            (self.eval_why(u), self.unit_seal_why(u)),
            self.zone,
        );
        Ok(serde_json::to_value(d).unwrap_or_default())
    }

    /// One session of this project: one carried as it is, or an earlier
    /// one a device has read.
    pub fn session_row(&self, id: &str) -> Option<&weft_core::sessions::Row> {
        self.sessions.iter().find(|r| r.id == id).or_else(|| self.paged.get(id))
    }

    /// A session as AGENTS sends it (remote.md §6 `Agent`).
    fn agent_json(&self, r: &weft_core::sessions::Row) -> Value {
        json!({"session": r.id, "harness": r.harness, "state": r.state, "turn": r.turn,
               "title": r.title, "at": r.last, "asks": r.asks,
               "agent": r.pane.map(|p| agent_id(&self.key, p))})
    }

    /// An agent's turn, as its hooks reported it.
    /// Whether an agent runs in this pane; an Eval, Seal or Undo dialog
    /// is held by none.
    pub fn holds(&self, pane: u32) -> bool {
        self.panes.iter().any(|p| p.pane == pane)
    }

    pub fn turn_of(&self, pane: u32) -> Option<Turn> {
        let i = self.panes.iter().position(|p| p.pane == pane)?;
        self.turns.get(i).copied().flatten()
    }

    /// The call that resumes a session by its id: one the
    /// index holds for that harness, that held a conversation and that
    /// nothing runs. The daemon runs the harness file's own resume line.
    /// Refused `running` with the agent a Weft pane holds it in, if one does.
    pub fn resume(&self, harness: &str, id: &str) -> Result<Call, (Refusal, Option<String>)> {
        let row = self
            .session_row(id)
            .filter(|r| r.harness == harness && r.resumable && weft_core::sessions::is_id(id));
        let row =
            row.ok_or((("no_session", format!("there is no {harness} session {id} here")), None))?;
        if row.state == weft_core::sessions::State::Running {
            let agent = row.pane.map(|p| agent_id(&self.key, p));
            return Err((("running", format!("{id} is running")), agent));
        }
        Ok(Call::StartAgent {
            harness: harness.into(),
            spec: String::new(),
            session: Some(id.into()),
        })
    }

    /// The call that starts a fresh agent of `harness` here, with the command
    /// line the daemon offered for it and never one a device sent.
    pub fn start(&self, harness: &str) -> Result<Call, Refusal> {
        let (_, spec) = self
            .starts
            .iter()
            .find(|(h, _)| h == harness)
            .ok_or(("no_harness", format!("{harness} cannot be started in {}", self.name)))?;
        Ok(Call::StartAgent { harness: harness.into(), spec: spec.clone(), session: None })
    }

    /// The Ask with this id, if it is on this project's board.
    pub fn unit(&self, id: &str) -> Option<&Unit> {
        self.units.iter().find(|u| u.ask_id == id)
    }

    /// A rule's answer about this board, with `unit` selected and `pane` in front.
    fn board<T>(&self, unit: Option<usize>, pane: Option<u32>, f: impl FnOnce(Board) -> T) -> T {
        let ready = |h: &str| Readiness::of_word(self.readiness[h].as_str());
        let asked = weft_core::turns::asked_panes(&self.panes, &self.sessions);
        f(Board {
            units: &self.units,
            selected: unit.unwrap_or(usize::MAX),
            panes: &self.panes,
            focused: pane.and_then(|p| self.panes.iter().position(|x| x.pane == p)).unwrap_or(0),
            readiness: &ready,
            routing: &self.routing,
            workspace_gap: None,
            agents: &self.turns,
            asked: &asked,
        })
    }

    /// A work's Details (T11.2): its Ask only, from the parts the daemon read.
    pub fn detail(&self, unit: &Unit, source: Option<&str>, prompt: Option<&str>) -> Value {
        let session = unit.session_ref.as_deref().and_then(|id| self.session_row(id));
        let agent = session.map(|r| weft_core::tree::Agent {
            session: r.id.clone(),
            harness: r.harness.clone(),
            state: r.state,
            turn: r.turn,
            asked: r.asked && r.turn == Some(Turn::TurnEnded),
            title: r.title.clone(),
            at: r.last,
            asks: r.asks,
            pane: r.pane,
            ask: None,
        });
        let d = weft_core::offers::work_detail(
            unit,
            &self.work.record,
            agent,
            source,
            prompt,
            self.zone,
        );
        let mut v = serde_json::to_value(d).unwrap_or_default();
        if let Some(r) = session {
            v["session"] = self.agent_json(r);
        }
        v
    }

    /// An Eval's Details (T11.3), once.
    pub fn eval(&self, id: &str) -> Result<Value, Refusal> {
        let record = &self.work.record;
        let e = record
            .evals
            .iter()
            .find(|e| e.id == id)
            .ok_or(("no_eval", format!("{id} is no Eval here")))?;
        let judges: Option<weft_core::record::Record> =
            self.records.get(id).and_then(|v| serde_json::from_value(v.clone()).ok());
        let d = weft_core::offers::eval_detail(
            e,
            judges.as_ref(),
            &self.units,
            record,
            self.seal_why(id),
        );
        Ok(serde_json::to_value(d).unwrap_or_default())
    }

    /// Why Seal cannot run from this Eval, if it cannot: sealed already, or
    /// as Seal on its unit of work cannot.
    fn seal_why(&self, eval: &str) -> Option<weft_core::tree::Why> {
        weft_core::work::sealed_already(&self.work.record, eval)
            .or_else(|| self.work.of_eval(eval).and_then(|u| self.unit_seal_why(u)))
    }

    /// A Seal's Details (T11.4), its Asks a page at a time.
    pub fn seal(
        &self,
        id: &str,
        checked: Option<&Value>,
        after: Option<&str>,
    ) -> Result<Value, Refusal> {
        let s = self
            .work
            .record
            .seals
            .iter()
            .find(|s| s.id == id)
            .ok_or(("no_seal", format!("{id} is no Seal here")))?;
        let d = weft_core::offers::seal_detail(s, &self.units, &self.work.record, checked);
        let mut v = serde_json::to_value(&d).unwrap_or_default();
        let (asks, next) = page(&d.asks, after, |a| a.unit.as_str());
        v["asks"] = serde_json::to_value(asks).unwrap_or_default();
        v["next"] = next.into();
        v["total"] = d.asks.len().into();
        Ok(v)
    }

    /// Whether a Seal's receipt still holds, from RingFrame's check of it:
    /// the receipt checked, `holds`, and what no longer holds, in words.
    pub fn receipt(&self, id: &str, checked: &Value) -> Result<Value, Refusal> {
        let s = self
            .work
            .record
            .seals
            .iter()
            .find(|s| s.id == id)
            .ok_or(("no_seal", format!("{id} is no Seal here")))?;
        let d = weft_core::offers::seal_detail(s, &[], &self.work.record, Some(checked));
        Ok(json!({"receipt": d.receipt, "holds": d.holds, "broken": d.broken}))
    }

    /// A session's Details (T11.5).
    pub fn session(&self, id: &str) -> Result<Value, Refusal> {
        let row = self.session_row(id).ok_or(("no_session", format!("{id} is no session here")))?;
        let joins = self.files.find(&row.harness).is_some_and(|h| h.resume_joins);
        let d = weft_core::offers::session_detail(row, &self.units, &self.work.record, joins);
        let mut v = serde_json::to_value(d).unwrap_or_default();
        v["agent"] = row.pane.map(|p| agent_id(&self.key, p)).into();
        Ok(v)
    }

    /// Undo, on the unit a device names, back to the commit its dialog
    /// picked: the daemon says whether this work offers it.
    fn undo(&self, m: &Value) -> Result<Call, Refusal> {
        let id =
            m["unit"].as_str().ok_or(("bad_request", "an offer names its unit".to_string()))?;
        let unit = self.unit(id).ok_or(("no_unit", format!("{id} is not on the board")))?;
        Ok(Call::Act {
            act: "undo".into(),
            unit: Some(unit.ask_id.clone()),
            pane: None,
            text: m["commit"].as_str().map(str::to_string),
            eval: None,
            start: None,
            draft: None,
        })
    }

    /// Done: every sealed unit, parked first, narrowed by `q`, a page at a
    /// time.
    pub fn done(&self, q: Option<&str>, after: Option<&str>) -> Value {
        let found: Vec<Value> = weft_core::done::done(&self.work, &self.units)
            .iter()
            .filter(|d| q.is_none_or(|q| weft_core::done::matches(d, q)))
            .map(|d| serde_json::to_value(d).unwrap_or_default())
            .collect();
        let total = found.len();
        let (rows, next) = page(&found, after, |r| r["unit"].as_str().unwrap_or_default());
        json!({"total": total, "rows": rows, "next": next})
    }

    /// The sealed units WORK folds, a page at a time, newest first.
    pub fn sealed(&self, after: Option<&str>) -> Value {
        let all = self.rows_of(None);
        let shown = self.rows_of(Some(weft_core::tree::Fold::Sealed)).work.units.len();
        let rows: Vec<Value> = all.work.units[shown.min(all.work.units.len())..]
            .iter()
            .map(|r| serde_json::to_value(r).unwrap_or_default())
            .collect();
        let (rows, next) = page(&rows, after, |r| r["unit"].as_str().unwrap_or_default());
        json!({"units": rows, "next": next})
    }

    /// A page of the earlier sessions, as weftd answered `read` `sessions`
    /// (narrowed by its `q`, after its cursor), grouped by the Mac's date;
    /// each row kept, so a device can open or resume it.
    pub fn sessions(&mut self, answer: &Value, now: i64) -> Value {
        use weft_core::sessions::{Group, Row};
        let read: Vec<Row> = serde_json::from_value(answer["rows"].clone()).unwrap_or_default();
        let rows: Vec<Value> = read
            .iter()
            .map(|r| {
                let group = match Group::of(r.last, now, self.zone) {
                    Group::Today => "today",
                    Group::Yesterday => "yesterday",
                    Group::Week => "week",
                    Group::Earlier => "earlier",
                };
                json!({"session": r.id, "harness": r.harness, "title": r.title,
                       "asks": r.asks, "at": r.last, "group": group})
            })
            .collect();
        for r in read.into_iter().filter(|r| weft_core::sessions::is_id(&r.id)) {
            self.paged.insert(r.id.clone(), r);
        }
        json!({"total": answer["total"], "rows": rows, "next": answer["next"]})
    }

    /// What a device's act asks the daemon (remote.md §6): an Ask to the
    /// agent it names (`pane`), Proceed or Follow up on a work (`unit`), Eval
    /// and Seal on a unit of work (`unit`, or Seal's `eval`). When the act
    /// cannot run, the refusal's code is the why-not's `words` key.
    pub fn act(&self, m: &Value, pane: Option<u32>) -> Result<Call, Refusal> {
        if m["act"] == "stop" {
            return stop(m);
        }
        if m["act"] == "undo" {
            return self.undo(m);
        }
        let (act, daemon) = match m["act"].as_str() {
            Some("ask") => (Act::Ask, "ask"),
            Some("follow_up") => (Act::FollowUp, "follow_up"),
            Some("proceed") => (Act::Proceed, "send"),
            Some("eval") => (Act::Eval, "check"),
            Some("seal") => (Act::Seal, "decide"),
            _ => {
                return Err((
                    "not_allowed",
                    "the acts are ask, eval, seal, proceed, follow_up and stop".into(),
                ));
            }
        };
        let said = |why: weft_core::tree::Why| (why.key, why.say());
        let mut eval = None;
        let unit = match act {
            Act::Ask => None,
            Act::Eval | Act::Seal => {
                let u = self
                    .unit_of(m)
                    .ok_or(("no_unit", "Eval and Seal name the work they act on".to_string()))?;
                let why = match (act, m["eval"].as_str()) {
                    (Act::Eval, _) => self.eval_why(u),
                    (_, Some(e)) => self.seal_why(e),
                    _ => self.unit_seal_why(u),
                };
                // What Weft reads of the harness's setup only warns.
                if let Some(why) = why.filter(|w| !w.is_setup()) {
                    return Err(said(why));
                }
                if act == Act::Seal {
                    eval = self.work.to_seal(u).map(|e| e.id.clone());
                }
                u.route.as_ref().and_then(|id| self.units.iter().position(|x| &x.ask_id == id))
            }
            _ => match m["unit"].as_str() {
                Some(id) => Some(
                    self.units
                        .iter()
                        .position(|u| u.ask_id == id)
                        .ok_or(("no_unit", format!("{id} is not on the board")))?,
                ),
                None => return Err(("bad_request", "an act on a work names its unit".into())),
            },
        };
        let asking = matches!(act, Act::Ask | Act::FollowUp);
        let text = m["text"].as_str().filter(|t| !t.trim().is_empty()).map(str::to_string);
        if asking && text.is_none() {
            return Err(("bad_request", "an Ask needs its words".into()));
        }
        if matches!(act, Act::Ask | Act::FollowUp | Act::Proceed)
            && let Some(why) = self.board(unit, pane, |b| b.why_not(act)).filter(|w| !w.is_setup())
        {
            return Err(said(why));
        }
        // An Ask can go into a new agent, of a harness this project starts;
        // an Eval is read by one.
        let start = match m["start"].as_str().filter(|_| asking || act == Act::Eval) {
            Some(harness) => {
                self.start(harness)?;
                Some(harness.to_string())
            }
            None => None,
        };
        // A Seal's text is its disposition, and its draft the reason picked.
        let draft = serde_json::from_value(m["draft"].clone()).ok();
        Ok(Call::Act {
            act: daemon.into(),
            unit: unit.map(|i| self.units[i].ask_id.clone()),
            pane: pane.filter(|_| asking && start.is_none()),
            text: text.filter(|_| asking || act == Act::Seal),
            eval,
            start,
            draft,
        })
    }

    /// Each pane's id on the wire and its turn, for push.
    pub fn turns(&self) -> Vec<(String, &'static str)> {
        (0..self.panes.len())
            .map(|i| (agent_id(&self.key, self.panes[i].pane), self.turn(i)))
            .collect()
    }
}

/// How many rows a page of a folded group holds (remote.md §6).
pub const PAGE: usize = 50;

/// The page of `rows` after the one `after` names (the first page with
/// none), and the `after` that reads the next page, or none at the end.
pub fn page<'a, T: Clone>(
    rows: &'a [T],
    after: Option<&str>,
    id: impl Fn(&'a T) -> &'a str,
) -> (Vec<T>, Option<String>) {
    let start = match after {
        Some(a) => rows.iter().position(|r| id(r) == a).map_or(rows.len(), |i| i + 1),
        None => 0,
    };
    let end = (start + PAGE).min(rows.len());
    let next = (end < rows.len()).then(|| id(&rows[end - 1]).to_string());
    (rows[start..end].to_vec(), next)
}

/// The `agents` message: every project's rows, in one list.
pub fn message(projects: &[Project]) -> Value {
    let rows: Vec<Value> = projects.iter().flat_map(Project::rows).collect();
    json!({"type": "agents", "agents": rows})
}

/// Which project and pane an agent id names.
pub fn find(projects: &[Project], agent: &str) -> Option<(usize, u32)> {
    let (key, pane) = agent.rsplit_once('-')?;
    let pane: u32 = pane.parse().ok()?;
    let at = projects.iter().position(|p| p.key == key)?;
    projects[at].has(pane).then_some((at, pane))
}

pub fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_agents_id_is_its_projects_key_and_its_pane() {
        let key = project_key(Path::new("/Users/me/work/thing"));
        assert_eq!(key.len(), 12);
        assert!(key.chars().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()));
        assert_eq!(key, project_key(Path::new("/Users/me/work/thing")), "the same every time");
        assert_ne!(key, project_key(Path::new("/Users/me/work/other")));
        assert_eq!(agent_id("3f9a1c07b2de", 4), "3f9a1c07b2de-4");
    }

    fn unit(id: &str, title: &str) -> Unit {
        Unit {
            ask_id: id.into(),
            title: title.into(),
            harness: "claude".into(),
            session_ref: Some("s_1".into()),
            confirmed: true,
            sent: weft_core::ledger::Sent::TakenByAgent,
            ..Default::default()
        }
    }

    fn opened() -> Project {
        let answer = json!({
            "panes": [{"pane": 4, "harness": "claude", "spec": "claude", "running": true}],
            "agents": {"panes": ["waiting"], "sessions": [
                {"harness": "claude", "id": "s_1", "state": "running", "turn": "waiting",
                 "started": 0, "last": 0, "title": "fix login", "asks": 1, "pane": 4,
                 "resumable": true}]},
            "harnesses": [{"name": "claude", "title": "Claude Code"}],
            "units": [unit("ask_1", "fix login")],
            "work": work_of(&[unit("ask_1", "fix login")], &[]),
            "readiness": {"claude": "ready"},
        });
        Project::opened(Path::new("/work/weft"), &answer)
    }

    /// The units of work of these Asks and these Eval and Seal events.
    fn work_of(units: &[Unit], events: &[Value]) -> weft_core::work::Work {
        weft_core::work::work(units, &weft_core::work::record(events))
    }

    /// Each unit's title and status.
    fn work_rows(tree: &Value) -> Vec<(String, String)> {
        tree["work"]["units"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|w| {
                (
                    w["title"].as_str().unwrap().to_string(),
                    w["status"]["state"].as_str().unwrap().to_string(),
                )
            })
            .collect()
    }

    fn judged_events(asks: &[&str]) -> Vec<Value> {
        vec![
            json!({"type": "eval.opened", "id": "evl_1", "time": "2026-10-08T10:00:00Z",
                   "data": {"basis": {"asks": asks}}}),
            json!({"type": "eval.completed", "id": "evl_1", "time": "2026-10-08T10:05:00Z",
                   "data": {"basis": {"asks": asks}, "report": {"faults": 0}}}),
        ]
    }

    fn closing(id: &str, asks: &[&str]) -> Vec<Value> {
        vec![
            json!({"type": "eval.opened", "id": id, "time": "2026-10-08T10:00:00Z",
                   "data": {"basis": {"asks": asks}}}),
            json!({"type": "eval.completed", "id": id, "time": "2026-10-08T10:05:00Z",
                   "data": {"basis": {"asks": asks}, "report": {"faults": 0}}}),
        ]
    }

    /// An Eval that closes while the project is open is told once, with
    /// what it asks of the person; one closed before it opened is not.
    #[test]
    fn an_eval_closing_is_told_once_and_one_closed_before_is_not() {
        use crate::push::Finished;
        use weft_core::board::Notice;
        let units = [unit("ask_1", "fix login"), unit("ask_2", "old work")];
        let before = closing("evl_0", &["ask_2"]);
        let answer = json!({
            "panes": [], "units": units, "readiness": {},
            "harnesses": [{"name": "claude", "title": "Claude Code"}],
            "work": work_of(&units, &before),
            "records": {"evl_0": {"notice": "needs_you"}},
        });
        let mut p = Project::opened(Path::new("/work/weft"), &answer);
        assert_eq!(p.finished(), [], "closed before it opened");
        let events = [before, closing("evl_1", &["ask_1"])].concat();
        p.heard(&Event::Units {
            units: units.to_vec(),
            records: json!({"evl_0": {"notice": "needs_you"},
                            "evl_1": {"notice": "ready_to_seal"}}),
            work: work_of(&units, &events),
        });
        assert_eq!(
            p.finished(),
            [Finished {
                notice: Notice::ReadyToSeal,
                unit: "ask_1".into(),
                eval: "evl_1".into(),
                title: "fix login".into(),
                harness: "Claude Code".into(),
            }]
        );
        assert_eq!(p.finished(), [], "told once");
    }

    /// A step staged and an item made ready are each pushed once, with a tag
    /// and words of its own; what a weave held when first heard of is not.
    #[test]
    fn a_staged_step_and_a_ready_item_are_each_pushed_once() {
        let answer =
            json!({"panes": [], "units": [], "readiness": {}, "harnesses": [], "records": {}});
        let mut p = Project::opened(Path::new("/work/weft"), &answer);
        let state = |staged: Value, cards: Value| Event::Weave {
            state: json!({"weave": "delivery", "staged": staged, "cards": cards}),
        };
        let old = json!([{"id": "delivery/st-1", "agent": "builder", "text": "Old."}]);
        p.heard(&state(old.clone(), json!([])));
        assert_eq!(p.weave_pushes(1), [], "held before");
        let staged = json!({"id": "delivery/st-2", "agent": "builder", "text": "Fix #601."});
        let card = json!({"id": "c-1", "kind": "ready", "item": "ask_9", "text": "Merged to dev."});
        p.heard(&state(json!([old[0], staged]), json!([card])));
        let pushed = p.weave_pushes(2);
        let said: Vec<(&str, &str, &str)> = pushed
            .iter()
            .map(|(tag, v)| {
                (tag.as_str(), v["title"].as_str().unwrap(), v["body"].as_str().unwrap())
            })
            .collect();
        assert_eq!(
            said,
            [
                ("staged:delivery/st-2", "delivery in weft", "Send? builder: Fix #601."),
                ("ready:ask_9", "delivery in weft", "Ready: Merged to dev."),
            ]
        );
        assert_eq!(pushed[0].1["count"], 2);
        assert_eq!(p.weave_pushes(2), [], "told once");
    }

    #[test]
    fn the_weaves_a_project_opened_with_are_kept_and_what_they_held_is_no_news() {
        let staged = json!([{"id": "delivery/st-1", "agent": "builder", "text": "Old."}]);
        let answer = json!({"panes": [], "units": [], "readiness": {}, "harnesses": [],
                            "records": {},
                            "weaves": [{"weave": "research", "running": false, "staged": []},
                                       {"weave": "delivery", "running": true, "staged": staged}]});
        let mut p = Project::opened(Path::new("/work/weft"), &answer);
        let names: Vec<Value> = p.weaves().iter().map(|w| w["weave"].clone()).collect();
        assert_eq!(names, [json!("delivery"), json!("research")]);
        assert_eq!(p.weave_pushes(1), [], "held when it opened");
    }

    /// Once an agent's turn has ended, its row puts forward the next act for
    /// its session's latest work, as the desktop's bar does.
    #[test]
    fn an_agents_row_puts_forward_the_next_act_once_its_turn_has_ended() {
        let p = opened();
        assert_eq!(p.rows()[0]["next"], Value::Null, "waiting on its person");
        let answer = json!({
            "panes": [{"pane": 4, "harness": "claude", "spec": "claude", "running": true}],
            "agents": {"panes": ["turn_ended"], "sessions": [
                {"harness": "claude", "id": "s_1", "state": "running", "turn": "turn_ended",
                 "started": 0, "last": 0, "title": "fix login", "asks": 1, "pane": 4,
                 "resumable": true}]},
            "harnesses": [{"name": "claude", "title": "Claude Code"}],
            "units": [unit("ask_1", "fix login")],
            "work": work_of(&[unit("ask_1", "fix login")], &[]),
            "readiness": {"claude": "ready"},
        });
        let ended = Project::opened(Path::new("/work/weft"), &answer);
        assert_eq!(ended.rows()[0]["next"], "eval");
        // A turn that ended with a reply asking its person needs them: no Eval yet.
        let mut asking = answer.clone();
        asking["agents"]["sessions"][0]["asked"] = json!(true);
        let asking = Project::opened(Path::new("/work/weft"), &asking);
        assert_eq!(
            (asking.rows()[0]["turn"].clone(), asking.rows()[0]["next"].clone()),
            (json!("waiting"), Value::Null)
        );
        assert_eq!(asking.tree()["needs"], 1);
        assert_eq!(asking.tree()["agents"]["rows"][0]["asked"], true);
    }

    /// remote.md §6: AGENTS with each session's agent, and WORK's units.
    #[test]
    fn the_tree_names_each_sessions_agent_and_the_units_of_work() {
        let p = opened();
        let tree = p.tree();
        assert_eq!(
            (tree["project"].clone(), tree["open"].clone(), tree["needs"].clone()),
            (json!("weft"), json!(1), json!(1))
        );
        let a = &tree["agents"];
        assert_eq!(
            (a["running"].clone(), a["ended"].clone(), a["earlier"].clone()),
            (json!(1), json!(0), json!(0))
        );
        let s = &a["rows"][0];
        assert_eq!(s["agent"], agent_id(&p.key, 4));
        assert_eq!(
            (s["session"].clone(), s["turn"].clone(), s["title"].clone()),
            (json!("s_1"), json!("waiting"), json!("fix login"))
        );
        assert_eq!(work_rows(&tree), [("fix login".into(), "asked".into())]);
        assert_eq!(tree["work"]["units"][0]["eval"], Value::Null);
        assert!(tree.get("harnesses").is_none(), "no harness rows");
    }

    #[test]
    fn a_unit_added_an_eval_recorded_and_an_agent_ending_change_the_tree() {
        let mut p = opened();
        let mut later = unit("ask_2", "telemetry");
        later.asked_at = "2026-10-08T09:00:00Z".into();
        let units = vec![unit("ask_1", "fix login"), later];
        assert!(p.heard(&Event::Units {
            units: units.clone(),
            records: json!({}),
            work: work_of(&units, &[]),
        }));
        assert_eq!(
            work_rows(&p.tree()),
            [("telemetry".into(), "asked".into()), ("fix login".into(), "asked".into())]
        );
        assert!(p.heard(&Event::Units {
            units: units.clone(),
            records: json!({}),
            work: work_of(&units, &judged_events(&["ask_1"])),
        }));
        let tree = p.tree();
        let g = &tree["work"]["units"][0];
        assert_eq!(
            (g["title"].clone(), g["status"].clone()),
            (
                json!("fix login"),
                json!({"state": "evaluated", "report": {"faults": 0, "cannot_settle": 0, "declared": 0, "against_decisions": 0}})
            )
        );
        assert!(p.heard(&Event::Exited { pane: 4 }));
        assert_eq!(
            p.rows()[0]["running"],
            false,
            "a device tells an agent that ended from a turn that did"
        );
    }

    #[test]
    fn a_judge_pane_names_the_eval_it_judges() {
        let mut p = opened();
        let judge = PaneInfo {
            pane: 5,
            harness: "claude".into(),
            spec: "claude --model opus".into(),
            running: true,
            turbo: false,
            judge: Some("evl_1".into()),
        };
        let mut panes = p.panes.clone();
        panes.push(judge);
        assert!(p.heard(&Event::Panes { panes }));
        let rows = p.rows();
        assert_eq!((&rows[0]["judge"], &rows[1]["judge"]), (&Value::Null, &json!("evl_1")));
    }

    #[test]
    fn a_pane_weft_opens_carries_its_steps_and_since_when_until_it_is_through() {
        let mut p = opened();
        assert_eq!(p.rows()[0]["opening"], Value::Null);
        let step = |key: &str, state| weft_proto::JobStep {
            key: key.into(),
            args: Default::default(),
            state,
            ms: None,
            done: None,
            total: None,
            unit: None,
        };
        let opening = weft_proto::Opening {
            pane: 4,
            steps: vec![
                step("step.starting", weft_proto::StepState::Done),
                step("step.waiting_ready", weft_proto::StepState::Now),
            ],
            age_ms: 4000,
            stuck: false,
        };
        let before = now();
        assert!(p.heard(&Event::Opening { panes: vec![opening] }));
        let row = &p.rows()[0]["opening"];
        assert_eq!(row["steps"][1]["key"], "step.waiting_ready");
        assert_eq!(row["stuck"], false);
        let since = row["since"].as_i64().unwrap();
        assert!(since <= before - 4000 + 50 && since >= before - 4000 - 50, "{since}");
        assert!(p.heard(&Event::Opening { panes: vec![] }));
        assert_eq!(p.rows()[0]["opening"], Value::Null);
    }

    #[test]
    fn a_harness_not_set_up_is_said_where_eval_and_ask_are() {
        let mut p = opened();
        assert!(p.heard(&Event::Readiness { states: json!({"claude": "no_plugin"}) }));
        let tree = p.tree();
        let why = json!({"key": "why.not_set_up", "harness": "claude"});
        assert_eq!(tree["work"]["units"][0]["eval"], why);
        assert_eq!(tree["agents"]["rows"][0]["ask"], why);
    }

    #[test]
    fn the_tree_says_what_a_project_needs_until_ringframe_is_set_up_in_it() {
        use weft_core::workspace::Needs;
        assert_eq!(opened().tree()["setup"], Value::Null, "set up");
        let answer = json!({"panes": [], "units": [], "readiness": {},
            "setup": {"ringframe": true, "git": false, "commit": false}});
        let mut p = Project::opened(Path::new("/work/test"), &answer);
        assert_eq!(p.tree()["setup"], answer["setup"]);
        let no_commit = Needs::refused(Some("workspace.no_commit"));
        assert!(p.heard(&Event::Workspace { setup: Some(no_commit), gap: None }));
        assert_eq!(p.tree()["setup"], json!({"ringframe": true, "git": true, "commit": false}));
        assert!(p.heard(&Event::Workspace { setup: None, gap: None }));
        assert_eq!(p.tree()["setup"], Value::Null, "set up as soon as it all held");
    }

    /// Folded on the wire: the earlier sealed units are a count.
    #[test]
    fn earlier_sealed_units_travel_as_a_count() {
        let tree = opened().tree();
        assert!(tree.get("folded").is_none());
        assert_eq!(tree["work"]["earlier"], 0);
        assert_eq!(work_rows(&tree).len(), 1);
    }

    fn act(p: &Project, m: Value) -> Result<Call, Refusal> {
        p.act(&m, Some(4))
    }

    fn call(act: &str, unit: Option<&str>, pane: Option<u32>, text: Option<&str>) -> Call {
        Call::Act {
            act: act.into(),
            unit: unit.map(str::to_string),
            pane,
            text: text.map(str::to_string),
            eval: None,
            start: None,
            draft: None,
        }
    }

    /// Undo goes to the daemon as its own act on the unit, with the commit
    /// the device picked; Done is every sealed unit, searched by its words.
    #[test]
    fn offers_on_sealed_work_go_to_the_daemon_and_done_is_searched() {
        let mut p = opened();
        let mut events = judged_events(&["ask_1"]);
        events.push(json!({"type": "seal.created", "id": "sel_1", "time": "2026-10-08T10:06:00Z",
            "actor": {"kind": "human", "id": "local-user"},
            "links": [{"rel": "seals", "id": "ask_1"}, {"rel": "seals", "id": "evl_1"}],
            "data": {"basis": {"asks": ["ask_1"]}, "disposition": "rejected",
                     "reason": "broke_something"}}));
        p.units[0].sealed = Some("rejected".into());
        p.units[0].seal_id = Some("sel_1".into());
        p.work = work_of(&p.units, &events);
        let picked = act(&p, json!({"act": "undo", "unit": "ask_1", "commit": "7ab3d10"}));
        assert!(
            matches!(&picked, Ok(Call::Act { act, unit, text: Some(c), .. })
                if act == "undo" && unit.as_deref() == Some("ask_1") && c == "7ab3d10"),
            "Undo carries the commit picked: {picked:?}"
        );
        for gone in ["draft_rule", "keep_rule", "commit"] {
            assert!(act(&p, json!({"act": gone, "unit": "ask_1"})).is_err(), "no {gone}");
        }
        assert!(act(&p, json!({"act": "undo", "unit": "ask_9"})).is_err(), "no such work");

        let found = |q: &str| -> Vec<String> {
            p.done(Some(q), None)["rows"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|d| {
                    format!(
                        "{} · {}",
                        d["title"].as_str().unwrap(),
                        d["reason"].as_str().unwrap_or("")
                    )
                })
                .collect()
        };
        assert_eq!(found("broke"), ["fix login · broke something"]);
        assert!(found("accepted").is_empty());
        assert_eq!(p.done(None, None)["total"], 1);
    }

    /// `opened`, with Eval 1 judged over ask_1, and ask_2 a work of its own.
    fn judged() -> Project {
        let mut p = opened();
        let mut telemetry = unit("ask_2", "telemetry");
        telemetry.sent = weft_core::ledger::Sent::ReadyToSend;
        p.units.push(telemetry);
        let events = judged_events(&["ask_1"]);
        p.units[0].check = Some(weft_core::ledger::Check {
            eval_id: "evl_1".into(),
            report: weft_core::ledger::Report::default(),
            judged_by: None,
        });
        p.work = work_of(&p.units, &events);
        p
    }

    #[test]
    fn each_act_makes_its_daemon_call() {
        let mut p = opened();
        let mut waiting = unit("ask_2", "telemetry");
        waiting.sent = weft_core::ledger::Sent::ReadyToSend;
        p.units.push(waiting);
        for (m, want) in [
            (
                json!({"act": "ask", "text": "add /health"}),
                call("ask", None, Some(4), Some("add /health")),
            ),
            (
                json!({"act": "follow_up", "unit": "ask_1", "text": "and a test"}),
                call("follow_up", Some("ask_1"), Some(4), Some("and a test")),
            ),
            (json!({"act": "proceed", "unit": "ask_2"}), call("send", Some("ask_2"), None, None)),
        ] {
            assert_eq!(act(&p, m.clone()), Ok(want), "{m}");
        }
        // Eval and Seal on a unit of work, Seal also by its Eval (remote.md §6).
        let p = judged();
        assert_eq!(
            act(&p, json!({"act": "eval", "project": "weft", "unit": "ask_2"})),
            Ok(call("check", Some("ask_2"), None, None))
        );
        let sealed = Call::Act {
            act: "decide".into(),
            unit: Some("ask_1".into()),
            pane: None,
            text: None,
            eval: Some("evl_1".into()),
            start: None,
            draft: None,
        };
        assert_eq!(
            act(&p, json!({"act": "seal", "project": "weft", "unit": "ask_1"})),
            Ok(sealed.clone())
        );
        assert_eq!(
            act(&p, json!({"act": "seal", "project": "weft", "eval": "evl_1"})),
            Ok(sealed.clone())
        );
        // The Seal's dialog sends the disposition and the reason picked.
        let picked = json!({"act": "seal", "project": "weft", "unit": "ask_1", "text": "rejected",
                            "draft": {"reason": "not_what_i_asked"}});
        let reason =
            weft_core::ask::Draft { reason: Some("not_what_i_asked".into()), ..Default::default() };
        let Call::Act { text, draft, .. } = act(&p, picked).unwrap() else { panic!("an act") };
        assert_eq!((text.as_deref(), draft), (Some("rejected"), Some(reason)));
        // Stop names the running Eval; weftd shows its one dialog.
        let stop = Call::Act {
            act: "stop".into(),
            unit: None,
            pane: None,
            text: None,
            eval: Some("evl_1".into()),
            start: None,
            draft: None,
        };
        assert_eq!(act(&p, json!({"act": "stop", "project": "weft", "eval": "evl_1"})), Ok(stop));
        assert_eq!(act(&p, json!({"act": "stop"})).unwrap_err().0, "bad_request");
    }

    #[test]
    fn an_act_that_cannot_run_is_refused_with_its_why_not() {
        let p = opened();
        let refused = |p: &Project, m: Value| act(p, m).unwrap_err();
        assert_eq!(
            refused(&p, json!({"act": "proceed", "unit": "ask_1"})),
            (
                "why.nothing_to_send",
                "fix login has nothing to send. Follow up asks for more.".into()
            )
        );
        assert_eq!(refused(&p, json!({"act": "proceed", "unit": "ask_9"})).0, "no_unit");
        assert_eq!(refused(&p, json!({"act": "seal"})).0, "no_unit");
        assert_eq!(refused(&p, json!({"act": "seal", "eval": "evl_9"})).0, "no_unit");
        assert_eq!(
            refused(&p, json!({"act": "seal", "unit": "ask_1"})),
            ("why.no_eval", "No Eval of this work yet: Eval starts one.".into())
        );
        assert_eq!(refused(&p, json!({"act": "ask", "text": " "})).0, "bad_request");
        assert_eq!(refused(&p, json!({"act": "start"})).0, "not_allowed");
        // A sealed unit keeps its acts, which say so.
        let mut s = judged();
        s.units[0].seal_id = Some("sel_1".into());
        let mut events = judged_events(&["ask_1"]);
        events.push(json!({"type": "seal.created", "id": "sel_1", "time": "2026-10-08T10:06:00Z",
            "actor": {"kind": "human"}, "links": [{"rel": "seals", "id": "evl_1"}],
            "data": {"disposition": "accepted"}}));
        s.work = work_of(&s.units, &events);
        assert_eq!(
            refused(&s, json!({"act": "seal", "eval": "evl_1"})),
            ("why.sealed_already", "Eval 1 is sealed already.".into())
        );
        assert_eq!(
            refused(&s, json!({"act": "eval", "unit": "ask_1"})),
            ("why.closed", "fix login is closed. Follow up asks again.".into())
        );
        // What Weft reads of a harness's setup stops no act: the device
        // warns, and the reading may be wrong.
        let mut p = judged();
        assert!(p.heard(&Event::Readiness { states: json!({"claude": "no_plugin"}) }));
        for m in [
            json!({"act": "eval", "unit": "ask_2"}),
            json!({"act": "seal", "eval": "evl_1"}),
            json!({"act": "ask", "text": "x"}),
        ] {
            assert!(matches!(act(&p, m.clone()), Ok(Call::Act { .. })), "{m}");
        }
    }

    /// M3.6: whose history is behind which key, from the harness's own file.
    #[test]
    fn an_agent_names_the_key_its_own_history_is_behind() {
        let files = weft_core::harness::fixture::harnesses();
        let answer = json!({
            "panes": [{"pane": 1, "harness": "codex", "spec": "codex", "running": true},
                      {"pane": 2, "harness": "claude-code", "spec": "claude", "running": true}],
            "harnesses": [serde_json::to_value(files.find("codex").unwrap()).unwrap(),
                          serde_json::to_value(files.find("claude-code").unwrap()).unwrap()],
        });
        let p = Project::opened(Path::new("/work/weft"), &answer);
        assert_eq!(p.transcript(1).as_deref(), Some("Ctrl+T"));
        assert_eq!(p.transcript(2), None, "it prints inline: the terminal keeps its history");
    }

    /// Settings' rows carry what a judge in each harness takes, from its
    /// file, and nothing for a harness whose file says none.
    #[test]
    fn each_supported_harness_says_what_a_judge_there_takes() {
        let files = weft_core::harness::fixture::harnesses();
        let mut codex = serde_json::to_value(files.find("codex").unwrap()).unwrap();
        codex["eval"] = Value::Null;
        let answer = json!({"harnesses": [
            serde_json::to_value(files.find("claude-code").unwrap()).unwrap(), codex]});
        let rows = Project::opened(Path::new("/work/weft"), &answer).supported();
        assert_eq!(rows[0]["eval"]["effort"], "model");
        assert_eq!(rows[0]["eval"]["default"]["read"], "medium");
        assert_eq!(rows[1]["eval"], Value::Null);
    }

    /// The header's ⚡ turbo (M2.9): the project's switch, as opened and as
    /// switched since, from the desktop app or another window.
    #[test]
    fn the_tree_says_whether_the_project_starts_agents_in_turbo() {
        let p = Project::opened(Path::new("/work/weft"), &json!({"turbo": true}));
        assert_eq!(p.tree()["turbo"], true);
        let mut p = p;
        assert!(p.heard(&Event::Turbo { on: false }), "a change a device sees");
        assert_eq!(p.tree()["turbo"], false);
    }

    #[test]
    fn a_device_starts_only_what_the_daemon_offers_fresh() {
        let mut p = opened();
        let answer = json!({"starts": [
            {"harness": "claude", "label": "claude · pick up", "spec": "claude --resume s_1", "session": {"id": "s_1"}},
            {"harness": "claude", "label": "claude · start fresh", "spec": "claude", "session": null},
            {"harness": "codex", "label": "codex · start fresh", "spec": "codex", "session": null}]});
        assert!(p.available(&answer));
        assert!(!p.available(&answer), "the same list is no change");
        assert_eq!(
            p.harnesses(),
            [
                json!({"project": "weft", "harness": "claude", "title": "Claude Code"}),
                json!({"project": "weft", "harness": "codex", "title": "codex"})
            ]
        );
        assert_eq!(
            p.start("codex"),
            Ok(Call::StartAgent { harness: "codex".into(), spec: "codex".into(), session: None })
        );
        assert_eq!(p.start("sh").unwrap_err().0, "no_harness");
    }

    /// An Ask into a new agent names a harness this project starts, and no
    /// pane: the daemon starts it on the person's Enter.
    #[test]
    fn an_ask_into_a_new_agent_names_a_harness_offered_fresh() {
        let mut p = opened();
        p.available(&json!({"starts": [
            {"harness": "codex", "label": "codex · start fresh", "spec": "codex", "session": null}]}));
        let ask = json!({"act": "ask", "agent": "x", "text": "do it", "start": "codex"});
        let mut want = call("ask", None, None, Some("do it"));
        if let Call::Act { start, .. } = &mut want {
            *start = Some("codex".into());
        }
        assert_eq!(act(&p, ask), Ok(want));
        let nowhere = json!({"act": "ask", "agent": "x", "text": "do it", "start": "sh"});
        assert_eq!(act(&p, nowhere).unwrap_err().0, "no_harness");
    }

    /// T11.2's payload: the Ask, its breadcrumb, and its session as AGENTS
    /// reads it, with its agent.
    #[test]
    fn a_works_details_hold_its_ask_its_crumb_and_its_session() {
        let p = judged();
        let u = p.unit("ask_1").unwrap().clone();
        let d = p.detail(&u, Some("Refresh it"), Some("Refresh the token"));
        assert_eq!(
            d["crumb"]["eval"],
            json!({"eval": "evl_1", "n": 1, "report": {"faults": 0, "cannot_settle": 0, "declared": 0, "against_decisions": 0}})
        );
        assert_eq!(d["ask"]["lines"][0], "You asked:");
        assert_eq!(d["session"]["agent"], agent_id(&p.key, 4));
        assert!(d.get("sections").is_none(), "no Eval or Seal section");
    }

    /// A Seal's facts carry nothing of its receipt; RingFrame's check of it
    /// says whether it holds, and what no longer does.
    #[test]
    fn a_seals_facts_say_nothing_of_its_receipt_until_it_is_checked() {
        let mut p = opened();
        let mut events = judged_events(&["ask_1"]);
        events.push(json!({"type": "seal.created", "id": "sel_1", "time": "2026-10-08T10:06:00Z",
            "actor": {"kind": "human", "id": "local-user"},
            "links": [{"rel": "seals", "id": "ask_1"}, {"rel": "seals", "id": "evl_1"}],
            "data": {"basis": {"asks": ["ask_1"]}, "disposition": "accepted"}}));
        p.units[0].seal_id = Some("sel_1".into());
        p.work = work_of(&p.units, &events);

        let facts = p.seal("sel_1", None, None).unwrap();
        assert_eq!(
            (facts["decision"].clone(), facts["holds"].clone()),
            (json!("accepted"), Value::Null)
        );
        let holds =
            p.receipt("sel_1", &json!({"seal_id": "sel_1", "subject_matches": true})).unwrap();
        assert_eq!(holds, json!({"receipt": "sel_1", "holds": true, "broken": []}));
        let moved =
            p.receipt("sel_1", &json!({"seal_id": "sel_1", "subject_matches": false})).unwrap();
        assert_eq!(
            moved,
            json!({"receipt": "sel_1", "holds": false,
                   "broken": ["the work has moved on since it was sealed"]})
        );
        assert_eq!(p.receipt("sel_9", &json!({})).unwrap_err().0, "no_seal");
    }

    /// A unit of work's Details: its workflow and its acts.
    #[test]
    fn a_units_details_are_its_workflow() {
        let p = judged();
        let d = p.work("ask_1").unwrap();
        assert_eq!(d["title"], "fix login");
        let steps: Vec<&str> =
            d["steps"].as_array().unwrap().iter().map(|s| s["step"].as_str().unwrap()).collect();
        assert_eq!(steps, ["ask", "eval", "not_sealed"]);
        assert_eq!((d["eval"].clone(), d["seal"].clone()), (Value::Null, Value::Null));
        assert_eq!(p.work("ask_9").unwrap_err().0, "no_unit");
    }

    /// T11.3, T11.5: an Eval once, a session with its Asks.
    #[test]
    fn an_eval_and_a_session_are_read_once_each() {
        let p = judged();
        let e = p.eval("evl_1").unwrap();
        assert_eq!(
            (e["n"].clone(), e["report"]["faults"].clone(), e["seal"].clone()),
            (json!(1), json!(0), Value::Null)
        );
        assert_eq!(p.eval("evl_9").unwrap_err().0, "no_eval");
        let s = p.session("s_1").unwrap();
        assert_eq!(s["agent"], agent_id(&p.key, 4));
        assert_eq!(s["asks"].as_array().map(Vec::len), Some(2));
        assert_eq!(s["resume"], false, "running: go to it");
    }

    /// A session is resumed by its id, one the index holds and
    /// nothing runs; never a harness's latest (the `gl` case).
    #[test]
    fn a_session_is_resumed_by_its_id_and_nothing_else() {
        let mut p = opened();
        p.sessions.push(weft_core::sessions::Row::of(
            "claude",
            "s_old",
            weft_core::sessions::State::Ended,
            None,
            5,
        ));
        assert_eq!(
            p.resume("claude", "s_old"),
            Ok(Call::StartAgent {
                harness: "claude".into(),
                spec: String::new(),
                session: Some("s_old".into())
            })
        );
        let refused = |id: &str| p.resume("claude", id).unwrap_err();
        assert_eq!(refused("s_9").0.0, "no_session");
        assert_eq!(refused("--last").0.0, "no_session");
        assert_eq!(
            refused("s_1"),
            (("running", "s_1 is running".into()), Some(agent_id(&p.key, 4)))
        );
        assert_eq!(p.resume("codex", "s_old").unwrap_err().0.0, "no_session", "of that harness");
        // An act that has no agent names the session its work was asked in.
        let mut gone = judged();
        gone.panes[0].running = false;
        let (harness, session) = gone.missing(&json!({"act": "seal", "eval": "evl_1"})).unwrap();
        assert_eq!((harness.as_str(), session["session"].clone()), ("claude", json!("s_1")));
    }

    /// A large project: the tree carries Sealed and the earlier sessions as
    /// counts, and stays under one WebSocket message; the earlier sessions
    /// are weftd's pages, each row kept so a device can open or resume it.
    #[test]
    fn three_hundred_sessions_and_four_hundred_asks_travel_as_counts_and_pages() {
        use weft_core::sessions::{Row, State};
        let row = |i: i64| {
            let state = if i < 5 { State::Running } else { State::Ended };
            let harness = if i % 2 == 0 { "claude" } else { "codex" };
            let mut r = Row::of(harness, &format!("s{i:03}"), state, None, 10_000 - i);
            r.title = Some(format!("work number {i}"));
            r
        };
        let mut p = opened();
        // The daemon carries the running and the newest ended, and counts the rest.
        p.sessions = (0..8).map(row).collect();
        p.earlier = 292;
        let mut events = Vec::new();
        for i in 0..400 {
            events.push(json!({"type": "ask.compiled", "id": format!("ask_{i:03}"), "time": "2026-10-08T10:00:00Z",
                "data": {"title": format!("an Ask with a title of some length, number {i}"), "delivery_mode": "native_dispatch",
                         "host": {"name": "claude"}}}));
        }
        for k in 0..39 {
            let asks: Vec<String> = (k * 10..k * 10 + 10).map(|i| format!("ask_{i:03}")).collect();
            let links: Vec<Value> = asks.iter().map(|a| json!({"rel": "seals", "id": a})).collect();
            events.push(json!({"type": "seal.created", "id": format!("sel_{k:02}"), "time": "2026-10-08T11:00:00Z",
                "actor": {"kind": "human"}, "links": links, "data": {"basis": {"asks": asks}, "disposition": "accepted"}}));
        }
        p.units = weft_core::ledger::project(&events);
        p.work = work_of(&p.units, &events);
        let tree = p.tree();
        let size = tree.to_string().len();
        assert!(size < crate::socket::MAX_MESSAGE, "{size} bytes");
        assert_eq!(tree["work"]["earlier"], 387, "three sealed listed");
        assert_eq!(
            (tree["agents"]["rows"].as_array().map(Vec::len), tree["agents"]["earlier"].clone()),
            (Some(8), json!(292))
        );
        assert_eq!(tree["work"]["units"].as_array().map(Vec::len), Some(13));

        // A page as weftd answers it, as a device reads it.
        let answer = json!({"total": 292, "next": "codex/s057",
                            "rows": (8..58).map(row).collect::<Vec<_>>()});
        let page = p.sessions(&answer, 10_000);
        assert_eq!(
            (page["total"].clone(), page["next"].clone()),
            (json!(292), json!("codex/s057"))
        );
        assert_eq!(
            page["rows"][0],
            json!({"session": "s008", "harness": "claude",
            "title": "work number 8", "asks": 0, "at": 9_992, "group": "today"})
        );
        assert_eq!(p.session_row("s057").map(|r| r.harness.as_str()), Some("codex"));
        assert!(p.resume("codex", "s057").is_ok(), "an earlier session read is resumed");
        assert!(p.session_row("s200").is_none(), "one never read");
        let mut sealed = Vec::new();
        let mut after: Option<String> = None;
        loop {
            let page = p.sealed(after.as_deref());
            sealed.extend(
                page["units"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|u| u["unit"].as_str().unwrap().to_string()),
            );
            match page["next"].as_str() {
                Some(n) => after = Some(n.to_string()),
                None => break,
            }
        }
        let want: Vec<String> = (0..387).rev().map(|i| format!("ask_{i:03}")).collect();
        assert_eq!(sealed, want, "every earlier sealed unit once, newest first");
    }
}
