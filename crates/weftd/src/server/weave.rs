//! Weaves: a lead agent in a pane starts work in other agents' panes through
//! `weft`'s verbs. A lead's verb names its pane and that pane's token, as a
//! hook's signal does, and counts only from the pane Weft started as that
//! weave's lead. A weave is defined in `.fab7/weaves/<name>/` and keeps its
//! state in `.fab7/weft/weave/<name>/state.json`.

mod asking;
mod asks;
mod coach;
mod heal;
mod heard;
mod kept;
mod mail;
mod native;
mod runs;
mod sending;
#[cfg(test)]
mod tests;
mod triggers;
mod views;

use std::path::{Path, PathBuf};

use weft_core::turns::Turn;
use weft_core::weave::state::{
    Began, ItemState, MailKind, MailState, NotAsked, StepState, Waits, Woke,
};
use weft_core::weave::work::{
    self, Coach, GONE, GoesAgain, Item, Mail, NATIVE, Next, Staged, Started, Step, Tell, Work,
};
use weft_core::weave::{Folder, Route, Trigger};
use weft_proto::WeaveVerb;

use super::headless::new_id;
use super::own::Says;
use super::{Answer, Session, Waiting, Wake};

pub(super) use asks::*;
use coach::*;
pub(super) use kept::*;
pub(super) use mail::*;
use native::*;
use runs::*;
pub(super) use triggers::*;
use views::*;

/// The teams of a project.
pub(super) struct Teams {
    /// Those that are on.
    pub on: Vec<Running>,
    /// What clients are shown of every weave here, running or not.
    pub shown: Shown,
    /// The panes Weft opened with the `weave` skill.
    pub making: Vec<super::weave_make::Making>,
    /// The sessions they ran, which are no agent of the person's:
    /// `.fab7/weft/weave/sessions.json`.
    pub sessions: std::collections::HashSet<String>,
    /// Those that ran when an earlier daemon ended are yet to run again.
    pub resume: bool,
    /// Stopped with all else in the project, until a window opens it.
    pub stopped: bool,
}

impl Teams {
    pub(super) fn of(sessions: std::collections::HashSet<String>) -> Self {
        let (on, shown, making) = Default::default();
        Teams { on, shown, making, sessions, resume: true, stopped: false }
    }
}

/// What clients are shown of a project's weaves, running or not.
#[derive(Default)]
pub(super) struct Shown {
    /// Each weave folder here, by name, as it last read: its files with
    /// their hashes, and its team and agents or its problems.
    pub folders: std::collections::BTreeMap<String, serde_json::Value>,
    /// Each weave's view as clients were last told it.
    pub told: std::collections::HashMap<String, serde_json::Value>,
    /// What each of the coaches' changes changed, by its commit.
    changed: std::collections::HashMap<String, serde_json::Value>,
    /// How many files each finished item changed, by its id; none while
    /// it is counted.
    pub files: std::collections::HashMap<String, Option<usize>>,
}

/// A weave whose lead is running in this project.
pub(super) struct Running {
    pub name: String,
    /// The lead's pane; none in a team of one agent.
    pub lead: Option<u32>,
    /// When it started, as receipts count time.
    pub since: i64,
    /// What it was asked, and how each part stands.
    pub work: Work,
    /// What was typed into the lead at its start.
    pub prompt: String,
    /// Its pane said it received that prompt.
    pub received: bool,
    /// The batch last typed into the lead, until its pane reports it.
    pub batch: Option<String>,
    /// What waits for the person: items said ready.
    pub cards: Vec<serde_json::Value>,
    /// How many cards it has made: each card's id is its own.
    pub cards_made: usize,
    /// The last mail id given, in this run or one before: each is its own.
    pub mail_made: usize,
    /// How many steps the gate has put in front of the person.
    pub next_staged: usize,
    /// Agent panes whose last step was reported, and since when.
    pub idle: Vec<(u32, std::time::Instant)>,
    /// Agent panes the person typed in: never closed for being idle.
    pub typed_in: Vec<u32>,
    /// The steps of agent panes closed while their sessions may go on (idle,
    /// or the team stopped), with their harness and session: a later step on
    /// their item resumes it.
    pub closed_idle: Vec<(String, String, String)>,
    /// Agent panes started under a prompt a change replaced: each closes
    /// once its step reports.
    pub stale: Vec<u32>,
    /// A change replaced the lead's prompt: a new lead takes over at its
    /// next idle.
    pub replace_lead: bool,
    /// The person pressed Stop: it ends once the lead's wrap-up turn and
    /// each working turn ended.
    pub stopping: bool,
    /// The wrap-up mail, until the lead's turn that received it ends.
    pub wrap: Option<String>,
    /// The checks the lead asked to have typed back at a time.
    pub wakes: Vec<Timed>,
    /// When each of its triggers (`on`) is next due, in milliseconds.
    pub next: Vec<Option<i64>>,
    /// Each agent of an item restarted after an exit, by both, and the lead.
    pub heals: std::collections::HashMap<String, u32>,
    pub lead_heals: u32,
    /// When each agent pane with a step at work was last heard from, and
    /// the panes already told stalled.
    pub heard: Vec<(u32, std::time::Instant)>,
    pub stalled: Vec<u32>,
    /// The agent panes that started subagents of their own.
    pub own: Vec<Own>,
    /// The coach: its pane, whether a round runs in it, and the round that
    /// waits for the lead's idle.
    pub coach: Coach,
    /// What went wrong that the steps do not show (a step refused, a stall,
    /// the person typing in an agent's pane, `ready --not-done`), oldest first.
    pub friction: Vec<serde_json::Value>,
    /// Each watch's last output, and whether it is failing (told once).
    pub last: Vec<Option<String>>,
    pub failing: Vec<bool>,
    /// This is a test round of it (`weft weave test`, the person's Test): one
    /// real round beside the team, its lead and agents its own, no trigger of
    /// its own, never in front of the person.
    pub trial: bool,
    /// The pane told when the test round starts and ends: the pane making
    /// the team.
    pub tester: Option<u32>,
    /// The coach's change under test, by its card.
    pub proposal: Option<String>,
    /// The test round is done: its lead said its work ready.
    pub tested: bool,
    /// A turn ended on an error: nothing is typed into its panes until a
    /// turn ends well or the person resumes it.
    pub held: bool,
    /// The lead received work since it started: once that work is over, the
    /// run is, and its pane closes.
    pub ran: bool,
    /// The team's runs as they stood when it was switched on, for its first
    /// lead: what was at work then is named as such once.
    pub runs: Option<String>,
}

/// A pane agent's own subagents: those still going, each by its id or a text
/// that holds it, and whether the agent's turn ended while some were. Its
/// report is then what it says once they are done.
pub(super) struct Own {
    pub pane: u32,
    pub going: Vec<String>,
    pub over: bool,
}

/// Why a step ended that was at work when its team stopped.
const STOPPED_BEFORE: &str = "the team stopped before its report";

impl Running {
    /// The team's name: a test round of it runs beside it, under a name of
    /// its own ([`test_of`]).
    pub(super) fn team(&self) -> &str {
        &self.work.folder.team.name
    }
}

/// The name a test round of the team `name` runs under and keeps its state
/// by: no team can have it.
pub(super) fn test_of(name: &str) -> String {
    format!("{name}.test")
}

impl Session {
    /// One of `weft`'s weave verbs.
    pub(super) fn weave(
        &mut self,
        by: (u64, u64),
        pane: Option<u32>,
        token: Option<String>,
        verb: WeaveVerb,
    ) -> Answer {
        let from_pane = pane.is_some() || token.is_some();
        if let Some(why) = persons_own(&verb).filter(|_| from_pane) {
            return Answer::No("not_a_person", why.into());
        }
        let of = (pane, token.as_deref());
        match verb {
            WeaveVerb::Start { folder, name } => self.start_weave(Path::new(&folder), &name),
            WeaveVerb::Stop { folder, name } => self.stop_weave(Path::new(&folder), &name),
            WeaveVerb::StopTest { folder, name } => self.stop_test(Path::new(&folder), &name),
            WeaveVerb::Run { folder, name } => self.run_now(Path::new(&folder), &name),
            WeaveVerb::Check { folder, name } => self.check_weave(by, Path::new(&folder), &name),
            WeaveVerb::New { folder, name, template, self_lead, write } => {
                self.new_weave(Path::new(&folder), &name, (template.as_deref(), self_lead), write)
            }
            WeaveVerb::Test { folder, name } => self.test_weave(Path::new(&folder), &name),
            WeaveVerb::Save { folder, name, file, text, base } => {
                self.save_weave(Path::new(&folder), &name, (&file, text, base))
            }
            WeaveVerb::Settings { folder, name, auto_eval, auto_coach } => {
                let set = [("auto_eval", auto_eval), ("auto_coach", auto_coach)];
                self.weave_settings(Path::new(&folder), &name, set)
            }
            WeaveVerb::Make { folder, harness, name } => {
                self.make_weave(Path::new(&folder), &harness, name)
            }
            WeaveVerb::Apply { folder, pane } => self.apply_making(Path::new(&folder), pane),
            WeaveVerb::Delete { folder, name } => self.delete_weave(Path::new(&folder), &name),
            WeaveVerb::Making => self.making_of(of.0, of.1),
            WeaveVerb::Status { folder, name } => self.weave_status(Path::new(&folder), &name),
            WeaveVerb::Coach { name } => match self.coach_of(of.0, of.1) {
                Some((at, w)) if self.projects[at].teams.on[w].name == name => {
                    self.coach_reads(at, w)
                }
                _ => not_the_coach(),
            },
            WeaveVerb::Learned { text, weft } => match self.coach_of(of.0, of.1) {
                Some((at, w)) => self.learned(at, w, text, weft),
                None => not_the_coach(),
            },
            verb => match self.lead_of(of.0, of.1) {
                Some((at, w, leads)) => self.lead_says(by, (at, w), leads, verb),
                None => match (verb, self.coach_of(of.0, of.1)) {
                    // The coach reads the whole record, as the lead does, to
                    // judge the team.
                    (WeaveVerb::State { item, step }, Some(coach)) => {
                        self.weave_state(coach, item, step)
                    }
                    _ => not_a_lead(),
                },
            },
        }
    }

    /// A verb of a team's own agent: its lead, or the one agent of a team
    /// without one, which `leads` no other.
    fn lead_says(
        &mut self,
        by: (u64, u64),
        (at, w): (usize, usize),
        leads: bool,
        verb: WeaveVerb,
    ) -> Answer {
        match verb {
            WeaveVerb::Ask { .. } if !leads => Answer::No(
                "no_lead_verbs",
                "a team of one agent takes its work from its triggers; its agent may run \
                 weft ready, weft wake and weft weave"
                    .into(),
            ),
            WeaveVerb::Ask { agent, from, after, text, build } => {
                let on = after.clone();
                let answer = self.ask_agent(by, (at, w), &agent, (from, after), (text, build));
                // A step refused is something that went wrong.
                if let Answer::No(_, why) = &answer {
                    let p = &mut self.projects[at];
                    note(&mut p.teams.on[w], "refused", on.as_deref(), Some(&agent), why);
                    keep(&p.root, &p.teams.on[w]);
                }
                answer
            }
            WeaveVerb::Ready { item, text, without, not_done } => {
                self.ready((at, w), &item, text, (without, not_done))
            }
            WeaveVerb::Unask { step } => self.unask((at, w), &step),
            WeaveVerb::Unwake { item, at: when } => self.unwake((at, w), &item, &when),
            WeaveVerb::Wake { item, at: when, text } => self.wake((at, w), &item, &when, text),
            WeaveVerb::State { item, step } => self.weave_state((at, w), item, step),
            _ => not_a_lead(),
        }
    }

    /// The person's answer to a staged step (`weave.send`, `weave.edit` with
    /// new words, `weave.drop`), by its id, `<weave>/st-<n>`.
    pub(super) fn weave_act(
        &mut self,
        (client, call_id): (u64, u64),
        at: usize,
        act: &str,
        id: Option<&str>,
        text: Option<&str>,
    ) -> Answer {
        if matches!(act, "weave.accept" | "weave.drop_proposal" | "weave.test_proposal") {
            return self.proposal_act(at, act, id);
        }
        if act == "weave.coach" {
            return self.coach_asked(at, id);
        }
        if act == "weave.undo" {
            return self.undo_change(at, id);
        }
        if act == "weave.dismiss" {
            return self.dismiss_card(at, id);
        }
        if act == "weave.resume" {
            return self.resume_work(at, id);
        }
        if act == "weave.dismiss_all" {
            let answer = self.dismiss_all(at, id);
            self.tell_weaves(at);
            return answer;
        }
        let found = id.and_then(|id| {
            let weaves = &self.projects[at].teams.on;
            weaves
                .iter()
                .enumerate()
                .find_map(|(w, r)| Some((w, r.work.staged.iter().position(|s| s.id == id)?)))
        });
        let Some((weave, i)) = found else {
            return Answer::No("gone", "that step is no longer staged".into());
        };
        let p = &mut self.projects[at];
        let running = &mut p.teams.on[weave];
        match (act, text) {
            ("weave.edit", Some(words)) if !words.trim().is_empty() => {
                running.work.staged[i].text = words.to_string();
                running.work.staged[i].edited = true;
                keep(&p.root, running);
                Answer::nothing()
            }
            ("weave.drop", _) => {
                let s = running.work.staged.remove(i);
                let of = running.work.items.iter_mut().find(|i| s.item.as_ref() == Some(&i.id));
                let dropped = of.map(|item| {
                    item.cancelled.push(work::cancelled(&s.who(), NotAsked::Cancelled));
                    let said = one_line(&s.text, EVIDENCE_CHARS);
                    item.by_person.push(format!("dropped a step for {}: \"{said}\"", s.who()));
                    (item.id.clone(), format!("Do not do this: {}", s.text))
                });
                keep(&p.root, running);
                if let Some((item, text)) = dropped {
                    self.own_said(&item, Says { by: "person", text: &text, asked: true });
                }
                Answer::nothing()
            }
            ("weave.send", _) => {
                let s = running.work.staged.remove(i);
                let again = s.clone();
                let (from, after) = (s.from.clone(), s.item.clone());
                let changed = s.edited.then(|| {
                    let said = one_line(&s.text, EVIDENCE_CHARS);
                    let whose = if s.woke.is_some() { "team" } else { "lead" };
                    format!("rewrote the {whose}'s step for {} before it went: \"{said}\"", s.who())
                });
                // Sent as it was, it is still what woke the team that says it.
                let by = match (s.woke, changed) {
                    (Some(woke), None) => By::woken(woke),
                    (_, changed) => By::Person(changed, s.at),
                };
                let who = work::called(&s.agent, s.worker);
                let sent = self.send_step(
                    (client, call_id),
                    (at, weave),
                    &who,
                    (from, after),
                    (s.text, s.build, s.said),
                    by,
                );
                // Not sent, it is still the person's to send.
                if let Answer::No("not_started", _) = sent {
                    let p = &mut self.projects[at];
                    let running = &mut p.teams.on[weave];
                    let i = i.min(running.work.staged.len());
                    running.work.staged.insert(i, Staged { why: Waits::NotStarted, ..again });
                    keep(&p.root, running);
                }
                sent
            }
            _ => Answer::No("unknown_act", format!("{act} is no answer to a staged step")),
        }
    }

    /// The person's Save of one of a weave's files: written whole, only over
    /// the text they read, and only when the folder reads with it. A running
    /// weave goes on with the folder as saved; nothing is typed again.
    fn save_weave(
        &mut self,
        folder: &Path,
        name: &str,
        (file, text, base): (&str, String, Option<String>),
    ) -> Answer {
        let agent = file.strip_prefix("agents/").and_then(|f| f.strip_suffix(".md"));
        let theirs = file == "team.md" || agent.is_some_and(weft_core::weave::is_name);
        if !weft_core::weave::is_name(name) || !theirs {
            let why = format!("{file}: a Save writes the weave's team.md or agents/<agent>.md");
            return Answer::No("outside_the_weave", why);
        }
        let Some(root) = home_of(folder, name) else {
            let why = format!("no .fab7/weaves/{name}/team.md in {} or above", folder.display());
            return Answer::No("unknown_weave", why);
        };
        let at = self.project_at(root);
        if let Some(no) = self.coach_changes(at, name) {
            return no;
        }
        let root = self.projects[at].root.clone();
        let dir = root.join(".fab7/weaves").join(name);
        let path = dir.join(file);
        // A link could point anywhere: only the folder's own files are written.
        let linked = [root.join(".fab7"), root.join(".fab7/weaves"), dir.clone()]
            .into_iter()
            .chain([dir.join("agents"), path.clone()])
            .find(|p| std::fs::symlink_metadata(p).is_ok_and(|m| m.file_type().is_symlink()));
        if let Some(link) = linked {
            return Answer::No(
                "linked",
                format!("{} is a link: nothing was written", link.display()),
            );
        }
        let now = std::fs::read_to_string(&path).ok();
        let now_hash = now.as_deref().map(weft_core::weave::hash);
        if now_hash != base {
            return Answer::Ok(serde_json::json!({"saved": false, "refused": "stale",
                "why": format!("{file} changed since it was read: nothing was written"),
                "file": file, "text": now, "hash": now_hash}));
        }
        let mut files = super::weave_setup::folder_files(&root, name);
        match files.iter_mut().find(|(f, _)| f == file) {
            Some(found) => found.1 = text.clone(),
            None => {
                files.push((file.to_string(), text.clone()));
                files[1..].sort();
            }
        }
        let harnesses: Vec<String> =
            self.projects[at].known.harnesses.iter().map(|h| h.name.clone()).collect();
        let read = match super::weave_setup::read_files(name, &files, &harnesses) {
            Ok(read) => read,
            Err(problems) => {
                return Answer::Ok(serde_json::json!({"saved": false, "refused": "check",
                    "why": "the folder would not read with it: nothing was written",
                    "file": file, "problems": super::weave_setup::problems_json(&problems)}));
            }
        };
        if let Err(e) = crate::kept::write(&path, &text) {
            return Answer::No("not_written", format!("{}: {e}", path.display()));
        }
        let p = &mut self.projects[at];
        if let Some(weave) = p.teams.on.iter().position(|w| w.name == name) {
            // The coach's change is made on the team as it is now.
            if p.teams.on[weave].coach.round
                && let Ok(base) = commit_folder(&p.root, name, "saved by the person")
            {
                p.teams.on[weave].coach.base = base;
            }
            self.take_folder(at, weave, read);
        }
        self.read_weave(at, name);
        self.tell_weaves(at);
        Answer::Ok(serde_json::json!({"saved": true, "file": file,
                                      "hash": weft_core::weave::hash(&text)}))
    }

    /// The person's settings of a team, written into its `team.md` as a Save
    /// would write it: each one named is set, the rest of the file kept.
    fn weave_settings(
        &mut self,
        folder: &Path,
        name: &str,
        sets: [(&str, Option<bool>); 2],
    ) -> Answer {
        let Some(root) = home_of(folder, name).filter(|_| weft_core::weave::is_name(name)) else {
            let why = format!("no .fab7/weaves/{name}/team.md in {} or above", folder.display());
            return Answer::No("unknown_weave", why);
        };
        let path = root.join(".fab7/weaves").join(name).join("team.md");
        let Ok(text) = std::fs::read_to_string(&path) else {
            return Answer::No("unknown_weave", format!("{} does not read", path.display()));
        };
        let sets: Vec<(&str, Option<serde_json::Value>)> =
            sets.iter().filter_map(|(k, v)| v.map(|v| (*k, Some(v.into())))).collect();
        let Some(new) = weft_core::weave::edit(&text, &sets, None) else {
            return Answer::No("unreadable", "team.md has no frontmatter that reads".into());
        };
        let base = Some(weft_core::weave::hash(&text));
        self.save_weave(folder, name, ("team.md", new, base))
    }

    /// The project and the weave this pane may run verbs for, with this
    /// pane's token, and whether it is the weave's lead: the agent of a team
    /// of one may run `ready` and `weave`.
    fn lead_of(&self, pane: Option<u32>, token: Option<&str>) -> Option<(usize, usize, bool)> {
        let (pane, token) = (pane?, token?);
        self.projects.iter().enumerate().filter(|(_, p)| !p.closed).find_map(|(at, p)| {
            p.vouches(pane, token).then_some(())?;
            let leads = |w: &Running| w.lead == Some(pane);
            let its_own =
                |w: &Running| w.work.folder.lead().is_none() && w.work.step_in(pane).is_some();
            let weave = p.teams.on.iter().position(|w| leads(w) || its_own(w))?;
            Some((at, weave, p.teams.on[weave].lead.is_some()))
        })
    }

    /// The project and the weave whose coach runs in this pane, with this
    /// pane's token.
    fn coach_of(&self, pane: Option<u32>, token: Option<&str>) -> Option<(usize, usize)> {
        let (pane, token) = (pane?, token?);
        self.projects.iter().enumerate().filter(|(_, p)| !p.closed).find_map(|(at, p)| {
            p.vouches(pane, token).then_some(())?;
            Some((at, p.teams.on.iter().position(|w| w.coach.pane == Some(pane))?))
        })
    }
}

fn unknown_item(item: &str) -> Answer {
    Answer::No("unknown_item", format!("{item} is no work item of this weave"))
}

fn stopped_item(item: &str) -> Answer {
    let why = format!("the person stopped item {item}: only they resume it. Leave it as it is");
    Answer::No("stopped", why)
}

impl By {
    fn woken(woke: Woke) -> Self {
        match woke {
            Woke::Trigger => By::Trigger,
            _ => By::Watch,
        }
    }
}

fn not_a_lead() -> Answer {
    Answer::No("not_a_lead", "only a weave's lead, in the pane Weft started it in, may".into())
}

/// The panes the project's running teams hold: their leads, coaches and steps.
pub(super) fn team_panes(p: &super::Project) -> Vec<u32> {
    let panes = p.teams.on.iter().flat_map(|r| {
        let steps = r.work.items.iter().flat_map(|i| i.steps.iter().map(|s| s.pane));
        r.lead.into_iter().chain(r.coach.pane).chain(steps)
    });
    panes.collect()
}

impl Session {}

/// Why a verb is the person's own to use, never an agent's from its pane; or
/// nothing, where an agent may.
fn persons_own(verb: &WeaveVerb) -> Option<&'static str> {
    match verb {
        // A test round goes past the person's gates: theirs alone to start.
        WeaveVerb::Test { .. } => {
            Some("the person tests a team with Test in Weft, or weft weave test in their own shell")
        }
        WeaveVerb::Save { .. } => {
            Some("a weave's files are saved by the person, from Weft, never from a pane")
        }
        WeaveVerb::Settings { .. } => {
            Some("a team's settings are the person's, set in Weft, never from a pane")
        }
        WeaveVerb::Make { .. } | WeaveVerb::Apply { .. } | WeaveVerb::Delete { .. } => {
            Some("a team is made, saved and deleted by the person, from Weft")
        }
        _ => None,
    }
}
