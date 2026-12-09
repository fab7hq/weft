//! A team's acts: its screen's rows, Stop and Start, its Settings, Delete of
//! a draft, its coach and To review, and making or changing a team with the
//! person's own agent in a pane, then Test and Save. Every one is the
//! daemon's to do; this only asks.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde_json::Value;
use weft_proto::WeaveVerb;

use super::{ActiveSheet, WeftDesktopApp};
use crate::action::{Focus, SheetAct, TeamAct, TeamSetting, TreeAct};
use crate::daemon::Then;
use crate::team::{Making, RowAct, Run, Team};
use crate::team_edit::Made;

impl WeftDesktopApp {
    /// The team open, on its page, its Settings, its coach or To review,
    /// by its project and name.
    pub(crate) fn team_open(&self) -> Option<(PathBuf, String)> {
        match &self.active_sheet {
            Some(
                ActiveSheet::Team { project, weave }
                | ActiveSheet::TeamSettings { project, weave }
                | ActiveSheet::Coach { project, weave }
                | ActiveSheet::Review { project, weave, .. },
            ) => Some((project.clone(), weave.clone())),
            _ => None,
        }
    }

    /// A team as the daemon last said it.
    pub(crate) fn team_view(&self, root: &Path, name: &str) -> Option<&Value> {
        self.client(root)?.weaves.iter().find(|w| w["weave"] == name)
    }

    /// The work an item is, by its root Ask: its title.
    pub(crate) fn item_title(&self, root: &Path, item: &str) -> Option<String> {
        let client = self.client(root)?;
        client.units.iter().find(|u| u.ask_id == item).map(|u| u.title.clone())
    }

    pub(super) fn now() -> i64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as i64)
    }

    /// A team, as its screen shows it.
    pub(crate) fn team_model(&self, root: &Path, name: &str) -> Option<Team> {
        let view = self.team_view(root, name)?;
        let client = self.client(root)?;
        let mut team =
            Team::of(view, &|item| self.item_title(root, item), Self::now(), client.zone);
        team.judged(&|item| crate::team::judged_of(&client.work, item).is_some());
        Some(team)
    }

    /// The runs of a team that wait for review, oldest first.
    pub(crate) fn review_runs(&self, root: &Path, name: &str) -> Vec<Run> {
        let (Some(view), Some(c)) = (self.team_view(root, name), self.client(root)) else {
            return Vec::new();
        };
        let title = |item: &str| self.item_title(root, item);
        let judged = |item: &str| crate::team::judged_of(&c.work, item);
        crate::team::to_review(view, &title, &judged, Self::now(), c.zone)
    }

    /// To review's run picked: the one named, else the oldest.
    fn review_picked(&self) -> Option<(PathBuf, Run)> {
        let Some(ActiveSheet::Review { project, weave, item }) = &self.active_sheet else {
            return None;
        };
        let runs = self.review_runs(project, weave);
        let picked = runs.iter().position(|r| Some(&r.item) == item.as_ref()).unwrap_or(0);
        runs.into_iter().nth(picked).map(|r| (project.clone(), r))
    }

    /// To review's run picked, read for what it changed and what its Eval
    /// found.
    fn read_review(&mut self) {
        let Some((project, run)) = self.review_picked() else { return };
        let Some(c) = self.client_mut(&project) else { return };
        let _ = c.read("changes", &run.item, None, Then::Changes { unit: run.item.clone() });
        if let Some(eval) = run.eval.map(|j| j.eval) {
            let _ = c.read("eval", &eval, None, Then::EvalView { eval: eval.clone() });
        }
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
            self.focus = Focus::Terminal;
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
                if let Some(m) = Making::of(&c.weaves, pane, Self::now(), c.zone) {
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
            self.why_not(e.to_string());
        }
    }

    fn weave_act(&mut self, root: &Path, act: &str, id: &str, text: Option<&str>) {
        let asked = self.client_mut(root).map(|c| c.act(act, Some(id), None, text, None, None));
        if let Some(Err(e)) = asked {
            self.why_not(e.to_string());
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

    pub(super) fn team_act(&mut self, a: TeamAct) {
        match a {
            TeamAct::Show { project, weave } => {
                self.leave_team_edit();
                self.team.notice = None;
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
            TeamAct::Stop | TeamAct::Start => {
                let Some((root, name)) = self.team_open() else { return };
                let folder = Self::folder(&root);
                let verb = match a {
                    TeamAct::Stop => WeaveVerb::Stop { folder, name: name.clone() },
                    _ => WeaveVerb::Start { folder, name: name.clone() },
                };
                self.weave_verb(&root, &name, verb);
            }
            TeamAct::Row { act, id } => self.row_act(act, id),
            TeamAct::Coach => {
                let Some((project, weave)) = self.team_open() else { return };
                self.leave_team_edit();
                if self.team_model(&project, &weave).is_some_and(|t| t.running) {
                    self.weave_act(&project, "weave.coach", &weave, None);
                }
                self.active_sheet = Some(ActiveSheet::Coach { project, weave });
                self.coach_in_front();
            }
            TeamAct::DropProposal(id) => self.coach_act("weave.drop_proposal", &id),
            TeamAct::TestProposal(id) => self.coach_act("weave.test_proposal", &id),
            TeamAct::SaveProposal(id) => self.coach_act("weave.accept", &id),
            TeamAct::Undo(commit) => self.coach_act("weave.undo", &commit),
            TeamAct::Review(item) => {
                let Some((project, weave)) = self.team_open() else { return };
                self.leave_team_edit();
                self.active_sheet = Some(ActiveSheet::Review { project, weave, item });
                self.read_review();
            }
            TeamAct::SealRun => {
                if let Some((project, run)) = self.review_picked() {
                    self.dispatch(SheetAct::SealWork { project, unit: run.item });
                }
            }
            // One Seal for each run whose Eval found nothing, each the
            // person's, accepted.
            TeamAct::SealClean => {
                let Some((root, name)) = self.team_open() else { return };
                let evals: Vec<String> = self
                    .review_runs(&root, &name)
                    .into_iter()
                    .filter(Run::clean)
                    .filter_map(|r| r.eval.map(|j| j.eval))
                    .collect();
                for eval in evals {
                    let sealed =
                        self.client_mut(&root).map(|c| c.seal(&eval, "accepted", None, None));
                    if let Some(Err(e)) = sealed {
                        self.why_not(e.to_string());
                    }
                }
            }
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
                self.focus = Focus::Terminal;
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
            RowAct::Drop => self.weave_act(&root, "weave.drop", &id, None),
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
                if let Some(unit) = row.item {
                    self.dispatch(TreeAct::SelectWork { project: root, unit });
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
    ) {
        match (verb, answer) {
            // The agent that makes the team is in front, as a started one is.
            ("make", Ok(v)) => {
                let Some(pane) = v["pane"].as_u64().map(|p| p as u32) else { return };
                self.team.made.push(Made { project: root.to_path_buf(), pane });
                self.active_sheet = None;
                self.focus = Focus::Terminal;
                self.bring_to_front(root.to_path_buf(), pane);
            }
            ("apply", Ok(_)) => {
                self.team.made.retain(|m| m.project != root || Some(m.pane) != pane)
            }
            // The draft is gone, and its page with it.
            ("delete", Ok(_)) if self.team_open().is_some_and(|(p, w)| p == root && w == name) => {
                self.active_sheet = None;
            }
            (_, Err(why)) => self.fail(refusal_said(&why)),
            _ => {}
        }
    }
}

/// A refusal as the person reads it: a folder that does not read says its
/// first problem, where and how to mend it.
fn refusal_said(why: &str) -> String {
    let problems: Option<Vec<Value>> = serde_json::from_str(why).ok();
    let Some(p) = problems.as_ref().and_then(|p| p.first()) else { return why.to_string() };
    let at = match p["line"].as_u64() {
        Some(n) => format!("{}:{n}", p["file"].as_str().unwrap_or_default()),
        None => p["file"].as_str().unwrap_or_default().to_string(),
    };
    let said = |k: &str| p[k].as_str().unwrap_or_default().to_string();
    format!("{at} {} — {}", said("why"), said("fix"))
}

#[cfg(test)]
mod tests;
