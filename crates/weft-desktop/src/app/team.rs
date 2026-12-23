//! A team's acts: its screen's rows, Stop and Start, its Settings, Delete of
//! a draft, its coach and what opens from it, one of its agents, and making or changing a team with the
//! person's own agent in a pane, then Test and Save. Every one is the
//! daemon's to do; this only asks.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde_json::Value;
use weft_proto::WeaveVerb;

use super::{ActiveSheet, WeftDesktopApp};
use weft_core::words::{fill, word};

use crate::action::{Focus, TeamAct, TeamSetting};
use crate::files::SHEET;
use crate::team::{Making, RowAct, Team};
use crate::team_edit::{Made, Refused};

impl WeftDesktopApp {
    /// The team open, on its page or one that opens from it, by its project
    /// and name.
    pub(crate) fn team_open(&self) -> Option<(PathBuf, String)> {
        match &self.active_sheet {
            Some(
                ActiveSheet::Team { project, weave }
                | ActiveSheet::TeamWork { project, weave, .. }
                | ActiveSheet::TeamSettings { project, weave }
                | ActiveSheet::Coach { project, weave }
                | ActiveSheet::CoachWrong { project, weave, .. }
                | ActiveSheet::CoachChange { project, weave, .. }
                | ActiveSheet::TeamAgent { project, weave, .. },
            ) => Some((project.clone(), weave.clone())),
            _ => None,
        }
    }

    /// A team as the daemon last said it.
    pub(crate) fn team_view(&self, root: &Path, name: &str) -> Option<&Value> {
        self.client(root)?.weaves.iter().find(|w| w["weave"] == name)
    }

    pub(super) fn now() -> i64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as i64)
    }

    /// A team, as its screen shows it.
    pub(crate) fn team_model(&self, root: &Path, name: &str) -> Option<Team> {
        let view = self.team_view(root, name)?;
        Some(crate::team::shown(self.client(root)?, view, Self::now()))
    }

    /// The team whose coach's page shows, with the coach in front.
    pub(super) fn coach_shown(&self) -> Option<String> {
        let Some(ActiveSheet::Coach { project, weave }) = &self.active_sheet else { return None };
        let team = self.team_model(project, weave)?;
        let front = self.active_tab()?;
        let coach = team.coach.and_then(|c| c.pane) == Some(front.pane);
        (coach && front.project == *project).then_some(team.title)
    }

    /// On the coach's screen, its pane in front once a round has one, so
    /// what the person types goes to it.
    pub(super) fn coach_in_front(&mut self) {
        let Some(ActiveSheet::Coach { project, weave }) = self.active_sheet.clone() else {
            return;
        };
        let pane = self.team_model(&project, &weave).and_then(|t| t.coach?.pane);
        let front = self.active_tab().map(|t| (t.project, t.pane));
        if let Some(pane) = pane.filter(|p| front != Some((project.clone(), *p))) {
            self.bring_to_front(project, pane);
            self.focus = self.rest();
        }
    }

    /// What each pane making or changing a team shows beside it: what its
    /// team's view says, or, before a view names it, nothing yet.
    pub(crate) fn making_panes(&self) -> HashMap<(PathBuf, u32), Making> {
        let mut out = HashMap::new();
        for c in &self.clients {
            let named = c.weaves.iter().filter_map(|v| v["making"]["pane"].as_u64());
            for pane in named {
                let pane = pane as u32;
                if let Some(mut m) = Making::of(&c.weaves, pane, Self::now(), c.zone) {
                    m.saving = self.waits(&c.root, "apply", &self.made_by(&c.root, pane));
                    out.insert((c.root.clone(), pane), m);
                }
            }
            let running = |pane: u32| c.panes.iter().any(|p| p.id == pane && p.running);
            for made in self.team.made.iter().filter(|m| m.project == c.root && running(m.pane)) {
                out.entry((c.root.clone(), made.pane)).or_default();
            }
        }
        out
    }

    fn weave_verb(&mut self, root: &Path, name: &str, verb: WeaveVerb) {
        let asked = self.client_mut(root).map(|c| c.weave(verb, name));
        if let Some(Err(e)) = asked {
            self.fail(e.to_string());
        }
    }

    fn weave_act(&mut self, root: &Path, act: &str, id: &str, text: Option<&str>) {
        let asked = self.client_mut(root).map(|c| c.act(act, Some(id), text, None));
        if let Some(Err(e)) = asked {
            self.fail(e.to_string());
        }
    }

    fn folder(root: &Path) -> String {
        root.to_string_lossy().into_owned()
    }

    /// The team a making pane makes or changes, once a view names it.
    fn made_by(&self, root: &Path, pane: u32) -> String {
        let views = self.client(root).map(|c| &c.weaves[..]).unwrap_or_default();
        let view = views.iter().find(|v| v["making"]["pane"].as_u64() == Some(u64::from(pane)));
        view.and_then(|v| v["weave"].as_str()).unwrap_or_default().to_string()
    }

    /// Whether a button of `verb` on team `name` waits for Weft: since when,
    /// or why Weft refused it.
    pub(crate) fn waits(&self, root: &Path, verb: &str, name: &str) -> crate::waiting::Waits {
        crate::waiting::waits(self.client(root), &self.team.refused, root, verb, name)
    }

    pub(super) fn team_act(&mut self, a: TeamAct) {
        // A refusal shown beside its button goes once the person acts again.
        self.team.refused = None;
        match a {
            TeamAct::Show { project, weave } => {
                self.leave_team_edit();
                // A team's page opens with no file beside it.
                let sheet = |v: &crate::files::Viewer| v.project == project && v.pane == SHEET;
                self.files.viewers.retain(|v| !sheet(v));
                (self.team.notice, self.team.earlier) = (None, false);
                self.active_sheet = Some(ActiveSheet::Team { project, weave });
            }
            TeamAct::New(project) => {
                self.leave_team_edit();
                self.team.harness = None;
                self.active_sheet = Some(ActiveSheet::MakeTeam { project, change: None });
            }
            TeamAct::Change => {
                let Some((project, weave)) = self.team_open() else { return };
                self.leave_team_edit();
                self.team.harness = None;
                self.active_sheet = Some(ActiveSheet::MakeTeam { project, change: Some(weave) });
            }
            TeamAct::Continue => {
                let Some((project, weave)) = self.team_open() else { return };
                let Some(harness) = self.picked_harness(&project) else { return };
                self.leave_team_edit();
                let folder = Self::folder(&project);
                let verb = WeaveVerb::Make { folder, harness, name: Some(weave.clone()) };
                self.weave_verb(&project, &weave, verb);
            }
            TeamAct::Stop | TeamAct::RunNow => {
                let Some((root, name)) = self.team_open() else { return };
                let folder = Self::folder(&root);
                let verb = match a {
                    TeamAct::Stop => WeaveVerb::Stop { folder, name: name.clone() },
                    _ => WeaveVerb::Run { folder, name: name.clone() },
                };
                self.weave_verb(&root, &name, verb);
            }
            TeamAct::Row { act, id } => self.row_act(act, id),
            TeamAct::Work(item) => {
                let Some((project, weave)) = self.team_open() else { return };
                self.leave_team_edit();
                self.active_sheet = Some(ActiveSheet::TeamWork { project, weave, item });
            }
            TeamAct::Resume => {
                let Some((project, weave)) = self.team_open() else { return };
                self.weave_act(&project, "weave.resume", &weave, None);
            }
            TeamAct::Eval(item) => {
                let Some((project, _)) = self.team_open() else { return };
                self.ask_eval(project, weft_core::eval_page::unit_of(&item));
            }
            TeamAct::Coach => {
                let Some((project, weave)) = self.team_open() else { return };
                self.leave_team_edit();
                if self.team_model(&project, &weave).is_some_and(|t| t.running) {
                    self.weave_act(&project, "weave.coach", &weave, None);
                }
                self.active_sheet = Some(ActiveSheet::Coach { project, weave });
                self.coach_in_front();
            }
            TeamAct::CoachAgain => {
                let Some((project, weave)) = self.team_open() else { return };
                self.active_sheet = Some(ActiveSheet::Coach { project, weave });
                self.coach_in_front();
            }
            TeamAct::Wrong(kind) => {
                let Some((project, weave)) = self.team_open() else { return };
                self.active_sheet = Some(ActiveSheet::CoachWrong { project, weave, kind });
            }
            TeamAct::Edits(id) => {
                let Some((project, weave)) = self.team_open() else { return };
                self.active_sheet = Some(ActiveSheet::CoachChange { project, weave, id });
            }
            TeamAct::Agent { project, weave, agent } => {
                self.leave_team_edit();
                self.active_sheet = Some(ActiveSheet::TeamAgent { project, weave, agent });
            }
            TeamAct::Earlier => self.team.earlier = !self.team.earlier,
            TeamAct::DropProposal(id) => {
                let (question, what) =
                    (word("confirm.drop_change"), word("confirm.drop_change_what"));
                let yes = TeamAct::DropProposal(id.clone());
                if !self.asks_first(question.into(), what.into(), "act.drop", yes) {
                    self.coach_act("weave.drop_proposal", &id);
                }
            }
            TeamAct::TestProposal(id) => self.coach_act("weave.test_proposal", &id),
            TeamAct::SaveProposal(id) => self.coach_act("weave.accept", &id),
            TeamAct::Undo(commit) => self.coach_act("weave.undo", &commit),
            TeamAct::OpenPane { project, pane } => {
                self.active_sheet = None;
                self.bring_to_front(project, pane);
            }
            TeamAct::CloseRow => self.team.open = None,
            TeamAct::SendRow => {
                let Some((root, _)) = self.team_open() else { return };
                let Some(id) = self.team.open.clone() else { return };
                let words = self.team.row.text().trim().to_string();
                if words.is_empty() {
                    return;
                }
                // The step goes with the person's words: one Send.
                self.weave_act(&root, "weave.edit", &id, Some(&words));
                self.weave_act(&root, "weave.send", &id, None);
                self.team.open = None;
                self.focus = self.rest();
            }
            TeamAct::Pick(harness) if self.not_ready(&harness).is_none() => {
                self.team.harness = Some(harness)
            }
            TeamAct::Pick(_) => {}
            TeamAct::Make => {
                let Some(ActiveSheet::MakeTeam { project, change }) = self.active_sheet.clone()
                else {
                    return;
                };
                let Some(harness) = self.picked_harness(&project) else { return };
                let verb = WeaveVerb::Make {
                    folder: Self::folder(&project),
                    harness,
                    name: change.clone(),
                };
                self.weave_verb(&project, change.as_deref().unwrap_or_default(), verb);
            }
            TeamAct::Cancel => {
                let Some(ActiveSheet::MakeTeam { project, change }) = self.active_sheet.take()
                else {
                    return;
                };
                self.active_sheet = change.map(|weave| ActiveSheet::Team { project, weave });
            }
            TeamAct::Test { project, pane } => {
                let name = self.made_by(&project, pane);
                let verb = WeaveVerb::Test { folder: Self::folder(&project), name: name.clone() };
                self.weave_verb(&project, &name, verb);
            }
            TeamAct::Save { project, pane } => {
                let name = self.made_by(&project, pane);
                let verb = WeaveVerb::Apply { folder: Self::folder(&project), pane };
                self.weave_verb(&project, &name, verb);
            }
            TeamAct::Settings => {
                let Some((project, weave)) = self.team_open() else { return };
                self.leave_team_edit();
                self.active_sheet = Some(ActiveSheet::TeamSettings { project, weave });
            }
            TeamAct::Switch(setting) => {
                let Some((root, name)) = self.team_open() else { return };
                let Some(team) = self.team_model(&root, &name) else { return };
                let (auto_eval, auto_coach) = match setting {
                    TeamSetting::AutoEval => (Some(!team.auto_eval), None),
                    TeamSetting::AutoCoach => (None, Some(!team.auto_coach)),
                };
                let folder = Self::folder(&root);
                let verb =
                    WeaveVerb::Settings { folder, name: name.clone(), auto_eval, auto_coach };
                self.weave_verb(&root, &name, verb);
            }
            TeamAct::Delete => {
                let Some((root, name)) = self.team_open() else { return };
                let Some(team) = self.team_model(&root, &name) else { return };
                let (question, what) = match team.draft {
                    true => ("confirm.delete_draft", "confirm.delete_draft_what"),
                    false => ("confirm.delete_team", "confirm.delete_team_what"),
                };
                let question = fill(question, &[("team", &team.title)]);
                let what = fill(what, &[("folder", &format!(".fab7/weaves/{name}"))]);
                if self.asks_first(question, what, "act.delete", TeamAct::Delete) {
                    return;
                }
                let verb = WeaveVerb::Delete { folder: Self::folder(&root), name: name.clone() };
                self.weave_verb(&root, &name, verb);
            }
        }
    }

    /// The harness the picker has picked: the person's pick while the
    /// project has it and it is ready, else its first that is.
    pub(crate) fn picked_harness(&self, project: &Path) -> Option<String> {
        let harnesses = &self.client(project)?.harnesses;
        let ready = |h: &str| harnesses.find(h).is_some() && self.not_ready(h).is_none();
        let picked = self.team.harness.as_deref().filter(|&h| ready(h));
        picked.map(str::to_string).or_else(|| {
            harnesses.iter().map(|h| h.name.clone()).find(|h| self.not_ready(h).is_none())
        })
    }

    /// One of the coach's screen's acts, on the team open.
    fn coach_act(&mut self, act: &str, id: &str) {
        if let Some((root, _)) = self.team_open() {
            self.weave_act(&root, act, id, None);
        }
    }

    /// Whatever was being changed goes, unsent.
    fn leave_team_edit(&mut self) {
        (self.team.open, self.team.shown) = (None, None);
    }

    fn row_act(&mut self, act: RowAct, id: String) {
        let Some((root, name)) = self.team_open() else { return };
        let Some(team) = self.team_model(&root, &name) else { return };
        let Some(row) = team.needs_you.into_iter().find(|r| r.id == id) else { return };
        match act {
            RowAct::Drop => {
                let (question, what) = (word("confirm.drop_step"), word("confirm.drop_step_what"));
                let yes = TeamAct::Row { act, id: id.clone() };
                if !self.asks_first(question.into(), what.into(), "act.drop", yes) {
                    self.weave_act(&root, "weave.drop", &id, None);
                }
            }
            RowAct::Send => self.weave_act(&root, "weave.send", &id, None),
            RowAct::Dismiss => self.weave_act(&root, "weave.dismiss", &id, None),
            RowAct::Resume => self.weave_act(&root, "weave.resume", &name, None),
            RowAct::Edit => {
                self.team.fill_row(&row.text);
                self.team.open = Some(id);
                self.focus = Focus::TeamRow;
            }
            RowAct::Show => {
                let shown = self.team.shown.as_deref() == Some(id.as_str());
                self.team.shown = (!shown).then_some(id);
            }
            RowAct::Work => {
                if let Some(item) = row.item {
                    self.team_act(TeamAct::Work(item));
                }
            }
            RowAct::Restart => {
                let verb = WeaveVerb::Start { folder: Self::folder(&root), name: name.clone() };
                self.weave_verb(&root, &name, verb);
            }
            RowAct::Open => {
                if let Some(pane) = row.pane {
                    self.active_sheet = None;
                    self.bring_to_front(root, pane);
                }
            }
        }
    }

    /// The daemon answered one of a team's verbs.
    pub(super) fn weave_answered(
        &mut self,
        root: &Path,
        name: &str,
        verb: &str,
        pane: Option<u32>,
        answer: Result<Value, String>,
        code: &str,
    ) {
        match (verb, answer) {
            // The agent that makes the team is in front, as a started one is.
            ("make", Ok(v)) => {
                let Some(pane) = v["pane"].as_u64().map(|p| p as u32) else { return };
                self.team.made.push(Made { project: root.to_path_buf(), pane });
                self.active_sheet = None;
                self.focus = self.rest();
                self.bring_to_front(root.to_path_buf(), pane);
            }
            ("apply", Ok(_)) => {
                self.team.made.retain(|m| m.project != root || Some(m.pane) != pane)
            }
            // The draft is gone, and its page with it.
            ("delete", Ok(_)) if self.team_open().is_some_and(|(p, w)| p == root && w == name) => {
                self.active_sheet = None;
            }
            // Said beside the button that waited, while its page is in front.
            ("run" | "apply" | "delete" | "make", Err(why))
                if self.shows_button_of(root, name, verb) =>
            {
                let why = refusal_said(&why, code);
                let project = root.to_path_buf();
                let verb = match verb {
                    "run" => "run",
                    "apply" => "apply",
                    "delete" => "delete",
                    _ => "make",
                };
                self.team.refused = Some(Refused { project, verb, name: name.to_string(), why });
            }
            (_, Err(why)) => self.fail(refusal_said(&why, code)),
            _ => {}
        }
    }
}

impl WeftDesktopApp {
    /// Whether the button a verb of team `name` came from is on screen: Save
    /// beside its making pane, the others on the team's page.
    fn shows_button_of(&self, root: &Path, name: &str, verb: &str) -> bool {
        match verb {
            "apply" => true,
            _ => self.team_open().is_some_and(|(p, w)| p == root && w == name),
        }
    }
}

/// A refusal as the person reads it, short: a folder that does not read
/// says where its first problem is and what it is; else a word for its code.
fn refusal_said(why: &str, code: &str) -> String {
    let problems: Option<Vec<Value>> = serde_json::from_str(why).ok();
    let Some(p) = problems.as_ref().and_then(|p| p.first()) else {
        return weft_core::words::refused(code).to_string();
    };
    let at = match p["line"].as_u64() {
        Some(n) => format!("{}:{n}", p["file"].as_str().unwrap_or_default()),
        None => p["file"].as_str().unwrap_or_default().to_string(),
    };
    format!("{at} {}", p["why"].as_str().unwrap_or_default())
}

#[cfg(test)]
mod tests;
