//! A team's acts: its screen's rows, its settings and an agent's Save, and
//! New team's three steps. Every one is the daemon's to do; this only asks.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use weft_core::words::{self, word};
use weft_proto::WeaveVerb;

use super::{ActiveSheet, WeftDesktopApp};
use crate::action::{Focus, SheetAct, TeamAct};
use crate::team::{RowAct, Team};
use crate::team_edit::{AgentDraft, NewTeam, Read, Refused, TeamDraft, TeamField};

impl WeftDesktopApp {
    /// The team open, by its project and name.
    pub(crate) fn team_open(&self) -> Option<(PathBuf, String)> {
        match &self.active_sheet {
            Some(
                ActiveSheet::Team { project, weave }
                | ActiveSheet::TeamSettings { project, weave }
                | ActiveSheet::TeamAgent { project, weave, .. },
            ) => Some((project.clone(), weave.clone())),
            Some(ActiveSheet::NewTeam { project }) => {
                let name = self.team.new.as_ref()?.name.clone()?;
                Some((project.clone(), name))
            }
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

    /// A team, as its screen shows it.
    pub(crate) fn team_model(&self, root: &Path, name: &str) -> Option<Team> {
        let view = self.team_view(root, name)?;
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as i64);
        let zone = self.client(root).map_or(0, |c| c.zone);
        Some(Team::of(view, &|item| self.item_title(root, item), now, zone))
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

    pub(super) fn team_act(&mut self, a: TeamAct) {
        match a {
            TeamAct::Show { project, weave } => {
                self.leave_team_edit();
                self.active_sheet = Some(ActiveSheet::Team { project, weave });
            }
            TeamAct::New(project) => {
                self.leave_team_edit();
                self.team.new = Some(NewTeam { step: 1, each_step: true, ..Default::default() });
                self.team.fields.fill(TeamField::Describe, "");
                self.team.fields.fill(TeamField::Say, "");
                self.active_sheet = Some(ActiveSheet::NewTeam { project });
                self.focus = Focus::Team(TeamField::Describe);
            }
            TeamAct::Settings => {
                let Some((project, weave)) = self.team_open() else { return };
                let Some(draft) = self.team_view(&project, &weave).and_then(TeamDraft::of) else {
                    return;
                };
                self.leave_team_edit();
                self.team.fields.fill(TeamField::Does, &draft.does);
                self.team.team = Some(draft);
                self.active_sheet = Some(ActiveSheet::TeamSettings { project, weave });
            }
            TeamAct::Agent(agent) => {
                // New team's picture shows the team; it opens no agent.
                if matches!(self.active_sheet, Some(ActiveSheet::NewTeam { .. })) {
                    return;
                }
                let Some((project, weave)) = self.team_open() else { return };
                let view = self.team_view(&project, &weave);
                let Some(draft) = view.and_then(|v| AgentDraft::of(v, &agent)) else { return };
                self.leave_team_edit();
                self.team.fields.fill(TeamField::Does, &draft.does);
                self.team.fields.fill(TeamField::Prompt, &draft.body);
                self.team.fields.fill(TeamField::Expect, &draft.expect);
                self.team.agent = Some(draft);
                self.active_sheet = Some(ActiveSheet::TeamAgent { project, weave, agent });
            }
            TeamAct::Back | TeamAct::Cancel => self.team_back(),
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
            TeamAct::CloseRow => self.team.open = None,
            TeamAct::SendRow => {
                let Some((root, _)) = self.team_open() else { return };
                let Some((id, act)) = self.team.open.clone() else { return };
                let words = self.team.fields.row.text().trim().to_string();
                if words.is_empty() {
                    return;
                }
                match act {
                    // The step goes with the person's words: one Send.
                    RowAct::Edit => {
                        self.weave_act(&root, "weave.edit", &id, Some(&words));
                        self.weave_act(&root, "weave.send", &id, None);
                    }
                    _ => self.weave_act(&root, "weave.change", &id, Some(&words)),
                }
                self.team.open = None;
                self.focus = Focus::Terminal;
            }
            TeamAct::EachStep(each) => {
                if let Some(d) = &mut self.team.team {
                    d.now.each_step = each;
                }
                if let Some(n) = &mut self.team.new {
                    n.each_step = each;
                }
            }
            TeamAct::Pick(key) => {
                let open = self.team.choice.as_deref() == Some(key.as_str());
                self.team.choice = (!open).then_some(key);
            }
            TeamAct::Choose { key, value } => {
                self.choose(&key, value);
                self.team.choice = None;
            }
            TeamAct::Toggle(key) => match key.as_str() {
                "starts_work" => {
                    if let Some(d) = &mut self.team.team {
                        d.now.starts_work = !d.now.starts_work;
                    }
                }
                _ => {
                    if let Some(d) = &mut self.team.agent {
                        d.now.needs_me = !d.now.needs_me;
                    }
                }
            },
            TeamAct::Route(route) => {
                if let Some(d) = &mut self.team.agent {
                    d.now.route = route;
                }
            }
            TeamAct::Add(list) => {
                self.team.fields.fill(TeamField::Add, "");
                self.team.adding = Some(list);
                self.focus = Focus::Team(TeamField::Add);
            }
            TeamAct::CommitAdd => {
                let added = self.team.fields.add.text().trim().to_string();
                let Some(list) = self.team.adding.take() else { return };
                self.focus = Focus::Terminal;
                if added.is_empty() {
                    return;
                }
                if let (Some(d), "on") = (&mut self.team.team, list.as_str()) {
                    d.now.on.push(json!({"every": "1d", "say": added}));
                }
                if let Some(d) = &mut self.team.agent {
                    let now = &mut d.now;
                    let to = match list.as_str() {
                        "skills" => &mut now.skills,
                        "tools" => &mut now.tools,
                        _ => &mut now.mcp,
                    };
                    if !to.contains(&added) {
                        to.push(added);
                    }
                }
            }
            TeamAct::Remove { list, at } => {
                if let (Some(d), "on") = (&mut self.team.team, list.as_str())
                    && at < d.now.on.len()
                {
                    d.now.on.remove(at);
                }
                if let Some(d) = &mut self.team.agent {
                    let now = &mut d.now;
                    let from = match list.as_str() {
                        "skills" => &mut now.skills,
                        "tools" => &mut now.tools,
                        _ => &mut now.mcp,
                    };
                    if at < from.len() {
                        from.remove(at);
                    }
                }
            }
            TeamAct::EditPrompt => {
                self.team.prompt_open = true;
                self.focus = Focus::Team(TeamField::Prompt);
            }
            TeamAct::ChangeRepo => {
                let first = self.team.agent.as_ref().and_then(|d| d.now.repos.first().cloned());
                self.team.fields.fill(TeamField::Repo, &first.unwrap_or_else(|| ".".into()));
                self.team.repo_open = true;
                self.focus = Focus::Team(TeamField::Repo);
            }
            TeamAct::EditFiles => {
                let Some((root, name)) = self.team_open() else { return };
                let read = self.team_view(&root, &name).and_then(|v| Read::of(v, "team.md"));
                if let Some(read) = read {
                    self.team.fields.fill(TeamField::File, &read.text);
                    self.team.file = Some(read);
                    self.team.refused = None;
                }
            }
            TeamAct::Save => self.team_save(),
            TeamAct::Template(t) => {
                if let Some(n) = &mut self.team.new {
                    let same = n.template.as_deref() == Some(t.as_str());
                    n.template = (!same).then_some(t);
                }
            }
            TeamAct::Next => self.new_team_next(),
            TeamAct::BackStep => {
                // A team there already has no ①: back is its screen.
                if self.team.new.as_ref().is_some_and(|n| n.existing && n.step <= 2) {
                    return self.team_back();
                }
                if let Some(n) = &mut self.team.new {
                    n.step = n.step.saturating_sub(1).max(1);
                    n.failed = None;
                }
            }
            TeamAct::RunAgain => self.run_trial(),
            TeamAct::ChangeWithAgent => {
                let Some((project, weave)) = self.team_open() else { return };
                let each_step = self
                    .team_view(&project, &weave)
                    .is_none_or(|v| v["team"]["you_decide"] != "within_limits");
                self.leave_team_edit();
                self.team.new = Some(NewTeam {
                    step: 2,
                    name: Some(weave),
                    each_step,
                    existing: true,
                    ..Default::default()
                });
                self.team.fields.fill(TeamField::Say, "");
                self.active_sheet = Some(ActiveSheet::NewTeam { project });
                self.focus = Focus::Terminal;
                self.new_team_step(2);
            }
            TeamAct::SayIt => {
                let said = self.team.fields.say.text().trim().to_string();
                if !said.is_empty() {
                    self.say_to_writer(&said);
                    self.team.fields.fill(TeamField::Say, "");
                }
            }
        }
    }

    /// Leave a team's settings or agent for its screen; New team closes, to
    /// the team's screen when it changed one there already.
    fn team_back(&mut self) {
        let back = match &self.active_sheet {
            Some(ActiveSheet::TeamSettings { project, weave })
            | Some(ActiveSheet::TeamAgent { project, weave, .. }) => {
                Some(ActiveSheet::Team { project: project.clone(), weave: weave.clone() })
            }
            Some(ActiveSheet::NewTeam { project }) => {
                let n = self.team.new.as_ref().filter(|n| n.existing);
                n.and_then(|n| n.name.clone())
                    .map(|weave| ActiveSheet::Team { project: project.clone(), weave })
            }
            _ => None,
        };
        // Edit files closes first, back to the settings it was opened from.
        if self.team.file.take().is_some() && back.is_some() {
            self.team.refused = None;
            return;
        }
        self.leave_team_edit();
        if matches!(self.active_sheet, Some(ActiveSheet::NewTeam { .. })) {
            self.team.new = None;
        }
        self.active_sheet = back;
        self.focus = Focus::Terminal;
    }

    /// Whatever was being changed goes, unsaved.
    fn leave_team_edit(&mut self) {
        let ui = &mut self.team;
        (ui.open, ui.shown, ui.team, ui.agent, ui.choice, ui.adding) =
            (None, None, None, None, None, None);
        (ui.prompt_open, ui.repo_open, ui.file, ui.saving, ui.refused) =
            (false, false, None, false, None);
    }

    fn row_act(&mut self, act: RowAct, id: String) {
        let Some((root, name)) = self.team_open() else { return };
        let Some(team) = self.team_model(&root, &name) else { return };
        let Some(row) = team.rows.into_iter().find(|r| r.id == id) else { return };
        match act {
            RowAct::Drop => self.weave_act(&root, "weave.drop", &id, None),
            RowAct::Send => self.weave_act(&root, "weave.send", &id, None),
            RowAct::Build => self.weave_act(&root, "weave.build", &id, None),
            RowAct::DropProposal => self.weave_act(&root, "weave.drop_proposal", &id, None),
            RowAct::Accept => self.weave_act(&root, "weave.accept", &id, None),
            RowAct::Dismiss => self.weave_act(&root, "weave.dismiss", &id, None),
            RowAct::Edit | RowAct::Change => {
                let text = if act == RowAct::Edit { row.text.as_str() } else { "" };
                self.team.fields.fill(TeamField::Row, text);
                self.team.open = Some((id, act));
                self.focus = Focus::Team(TeamField::Row);
            }
            RowAct::SeeChange => {
                let shown = self.team.shown.as_deref() == Some(id.as_str());
                self.team.shown = (!shown).then_some(id);
            }
            RowAct::Eval | RowAct::Seal => {
                if let Some(unit) = row.item {
                    let project = root.clone();
                    self.dispatch(match act {
                        RowAct::Eval => SheetAct::EvalWork { project, unit },
                        _ => SheetAct::SealWork { project, unit },
                    });
                }
            }
            RowAct::StartAgain => {
                let verb = WeaveVerb::Start { folder: Self::folder(&root), name: name.clone() };
                self.weave_verb(&root, &name, verb);
            }
            RowAct::Open | RowAct::ReadPlan => {
                // A plan is read where its step wrote it.
                let pane = row.pane.or_else(|| self.plan_pane(&root, &name, &id));
                if let Some(pane) = pane {
                    self.active_sheet = None;
                    self.bring_to_front(root, pane);
                }
            }
        }
    }

    /// The pane of the step that wrote a plan card's plan.
    fn plan_pane(&self, root: &Path, name: &str, id: &str) -> Option<u32> {
        let view = self.team_view(root, name)?;
        let card = view["cards"].as_array()?.iter().find(|c| c["id"] == id)?;
        let item = &view["items"][card["item"].as_str()?];
        let steps = item["steps"].as_array()?;
        let step = steps.iter().find(|s| s["ask"] == card["step"]).or(steps.last())?;
        step["pane"].as_u64().map(|p| p as u32)
    }

    /// A pick's choice, put in what is being changed.
    fn choose(&mut self, key: &str, value: Option<String>) {
        if let Some(d) = &mut self.team.team {
            let now = &mut d.now;
            let n = || value.as_deref().and_then(|v| v.parse().ok());
            match key {
                "harness" => now.harness = value.clone(),
                "model" => now.model = value.clone(),
                "effort" => now.effort = value.clone(),
                "agents_at_once" => now.agents_at_once = n().unwrap_or(now.agents_at_once),
                "steps_per_item" => now.steps_per_item = n().unwrap_or(now.steps_per_item),
                "silent_after" => now.silent_after = value.clone().unwrap_or_default(),
                k => {
                    if let Some(at) = k.strip_prefix("on.").and_then(|i| i.parse::<usize>().ok())
                        && let (Some(t), Some(v)) = (now.on.get_mut(at), &value)
                    {
                        t["every"] = json!(v);
                    }
                }
            }
        }
        if let Some(d) = &mut self.team.agent {
            let now = &mut d.now;
            match key {
                "harness" => now.harness = value.unwrap_or_default(),
                "model" => now.model = value,
                "effort" => now.effort = value,
                _ => {}
            }
        }
    }

    /// Save what is open: a file's whole text, the team's settings, or an
    /// agent; only over the text read, which the daemon checks.
    fn team_save(&mut self) {
        let Some((root, name)) = self.team_open() else { return };
        let ui = &mut self.team;
        let (read, text) = if let Some(read) = &ui.file {
            (read.clone(), Some(ui.fields.file.text().to_string()))
        } else if let Some(d) = &ui.team {
            (d.read.clone(), d.text(ui.fields.does.text()))
        } else if let Some(d) = &mut ui.agent {
            if ui.repo_open {
                let repo = ui.fields.repo.text().trim().to_string();
                if !repo.is_empty() {
                    let rest = d.now.repos.iter().skip(1).cloned();
                    d.now.repos = std::iter::once(repo).chain(rest).collect();
                }
            }
            let f = &ui.fields;
            (d.read.clone(), d.text(f.does.text(), f.prompt.text(), f.expect.text()))
        } else {
            return;
        };
        let Some(text) = text else {
            ui.refused = Some(Refused::Other(word("team.would_not_read").to_string()));
            return;
        };
        if text == read.text && ui.file.is_none() {
            return self.team_back();
        }
        ui.saving = true;
        let verb = WeaveVerb::Save {
            folder: Self::folder(&root),
            name: name.clone(),
            file: read.file,
            text,
            base: read.base,
        };
        self.weave_verb(&root, &name, verb);
    }

    /// The daemon answered one of a team's verbs.
    pub(super) fn weave_answered(
        &mut self,
        root: &Path,
        name: &str,
        verb: &str,
        answer: Result<Value, String>,
    ) {
        let creating = self.team.new.as_ref().is_some_and(|n| n.name.as_deref() == Some(name));
        if creating {
            return self.new_team_answered(root, name, verb, answer);
        }
        match (verb, answer) {
            ("save", Ok(v)) => {
                self.team.saving = false;
                match v["refused"].as_str() {
                    None if v["saved"] == true => {
                        self.team.file = None;
                        self.team_back();
                    }
                    Some("stale") => {
                        // The person's changes go onto the text there now.
                        let text = v["text"].as_str().unwrap_or_default().to_string();
                        let base = v["hash"].as_str().map(str::to_string);
                        let ui = &mut self.team;
                        let read = match (&mut ui.file, &mut ui.team, &mut ui.agent) {
                            (Some(r), _, _) => r,
                            (None, Some(d), _) => &mut d.read,
                            (None, None, Some(d)) => &mut d.read,
                            _ => return,
                        };
                        (read.text, read.base) = (text.clone(), base);
                        ui.refused = Some(Refused::Stale { text });
                    }
                    _ => {
                        let problems = v["problems"].as_array().cloned().unwrap_or_default();
                        self.team.refused = Some(Refused::Check { problems });
                    }
                }
            }
            ("save", Err(why)) => {
                self.team.saving = false;
                self.team.refused = Some(Refused::Other(why));
            }
            (_, Err(why)) => self.fail(why),
            _ => {}
        }
    }

    /// New team's Next: ① writes the team's folder, ② checks it and runs a
    /// trial round, ③ starts it.
    fn new_team_next(&mut self) {
        let Some(ActiveSheet::NewTeam { project }) = self.active_sheet.clone() else { return };
        let Some(n) = self.team.new.clone() else { return };
        match n.step {
            1 if n.name.is_some() => self.new_team_step(2),
            1 => {
                let words = self.team.fields.describe.text().trim().to_string();
                if words.is_empty() && n.template.is_none() {
                    return;
                }
                let taken: Vec<String> = self
                    .client(&project)
                    .map(|c| {
                        c.weaves
                            .iter()
                            .filter_map(|w| w["weave"].as_str())
                            .map(str::to_string)
                            .collect()
                    })
                    .unwrap_or_default();
                let template = n.template.as_deref();
                let name = crate::team_edit::new_name(&words, template, &taken);
                let verb = WeaveVerb::New {
                    folder: Self::folder(&project),
                    name: name.clone(),
                    template: template.filter(|t| *t != "self").map(str::to_string),
                    self_lead: template.is_none_or(|t| t == "self"),
                    write: true,
                };
                if let Some(n) = &mut self.team.new {
                    (n.name, n.failed) = (Some(name.clone()), None);
                }
                self.weave_verb(&project, &name, verb);
            }
            2 => self.new_team_step(3),
            _ => {
                let Some(name) = n.name.clone() else { return };
                let folder = Self::folder(&project);
                let view = self.team_view(&project, &name);
                let then_each = view.is_none_or(|v| v["team"]["you_decide"] != "within_limits");
                // A running team (its trial round started it) takes how the
                // person decides from the file again, written even unchanged.
                let running = view.is_some_and(|v| v["running"] == true);
                let read = view.and_then(|v| Read::of(v, "team.md"));
                match read.filter(|_| running || then_each != n.each_step) {
                    // How the person decides is written first, then it starts.
                    Some(read) => {
                        let you = if n.each_step { "each_step" } else { "within_limits" };
                        let sets = [("you_decide", Some(json!(you)))];
                        let Some(text) = weft_core::weave::edit(&read.text, &sets, None) else {
                            return;
                        };
                        let verb = WeaveVerb::Save {
                            folder,
                            name: name.clone(),
                            file: read.file,
                            text,
                            base: read.base,
                        };
                        self.weave_verb(&project, &name, verb);
                    }
                    None => self.weave_verb(
                        &project,
                        &name,
                        WeaveVerb::Start { folder, name: name.clone() },
                    ),
                }
            }
        }
    }

    /// New team goes to `step`: ② and ③ check the folder again.
    fn new_team_step(&mut self, step: u8) {
        let Some(ActiveSheet::NewTeam { project }) = self.active_sheet.clone() else { return };
        let Some(n) = &mut self.team.new else { return };
        let Some(name) = n.name.clone() else { return };
        (n.step, n.problems, n.failed) = (step, None, None);
        let verb = WeaveVerb::Check { folder: Self::folder(&project), name: name.clone() };
        self.weave_verb(&project, &name, verb);
    }

    fn new_team_answered(
        &mut self,
        root: &Path,
        name: &str,
        verb: &str,
        answer: Result<Value, String>,
    ) {
        let Some(n) = &mut self.team.new else { return };
        let v = match answer {
            Ok(v) => v,
            Err(why) => {
                n.failed = Some(why);
                if verb == "test" {
                    n.trial = Some(Err(n.failed.clone().unwrap_or_default()));
                }
                if verb == "new" {
                    n.name = None;
                }
                return;
            }
        };
        match verb {
            "new" => {
                // The person's words are the team's need: its body.
                let words = self.team.fields.describe.text().trim().to_string();
                let read = self.team_view(root, name).and_then(|v| Read::of(v, "team.md"));
                if let Some(read) = read.filter(|_| !words.is_empty())
                    && let Some(text) = weft_core::weave::edit(&read.text, &[], Some(&words))
                {
                    let verb = WeaveVerb::Save {
                        folder: Self::folder(root),
                        name: name.to_string(),
                        file: read.file,
                        text,
                        base: read.base,
                    };
                    self.weave_verb(root, name, verb);
                }
                self.new_team_step(2);
            }
            "check" => {
                let ok = v["ok"] == true;
                n.problems = Some(v["problems"].as_array().cloned().unwrap_or_default());
                // A new team that reads runs its trial round once, on ②.
                if ok && n.step == 2 && n.trial.is_none() && !n.existing {
                    self.run_trial();
                }
            }
            "test" => {
                // The person asked for the round: its steps go as their Send.
                let staged: Vec<String> = v["staged"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|s| s.as_str().map(str::to_string))
                    .collect();
                n.trial = Some(Ok(v));
                for id in staged {
                    self.weave_act(root, "weave.send", &id, None);
                }
            }
            "save" if v["saved"] != true => {
                n.failed = Some(v["why"].as_str().unwrap_or_default().to_string());
            }
            // How the person decides was written: the team starts, or goes
            // on when it runs already.
            "save" if n.step == 3 => {
                if self.team_view(root, name).is_some_and(|v| v["running"] == true) {
                    self.team.new = None;
                    self.active_sheet = Some(ActiveSheet::Team {
                        project: root.to_path_buf(),
                        weave: name.to_string(),
                    });
                    return;
                }
                let verb = WeaveVerb::Start { folder: Self::folder(root), name: name.to_string() };
                self.weave_verb(root, name, verb);
            }
            "start" => {
                self.team.new = None;
                self.active_sheet = Some(ActiveSheet::Team {
                    project: root.to_path_buf(),
                    weave: name.to_string(),
                });
            }
            _ => {}
        }
    }

    /// The trial round: a read-only step for each agent of the team in New
    /// team.
    fn run_trial(&mut self) {
        let Some(ActiveSheet::NewTeam { project }) = self.active_sheet.clone() else { return };
        let Some(n) = &mut self.team.new else { return };
        let Some(name) = n.name.clone() else { return };
        n.trial = Some(Ok(Value::Null));
        let verb = WeaveVerb::Test { folder: Self::folder(&project), name: name.clone() };
        self.weave_verb(&project, &name, verb);
    }

    /// Words for the person's own agent that writes the team, with the
    /// `weave` skill named as its agent app names a skill: typed into it,
    /// started first when it is not running.
    fn say_to_writer(&mut self, words: &str) {
        let Some((root, name)) = self.team_open() else { return };
        let Some(client) = self.client(&root) else { return };
        let view = self.team_view(&root, &name);
        let lead = view.and_then(|v| {
            let agents = v["agents"].as_array()?;
            let lead = agents.iter().find(|a| a["role"] == "lead").or(agents.first())?;
            lead["execution"]["harness"].as_str().map(str::to_string)
        });
        let harness = lead
            .filter(|h| client.harnesses.find(h).is_some())
            .or_else(|| client.harnesses.iter().next().map(|h| h.name.clone()));
        let Some(harness) = harness else { return };
        let invoke = client
            .harnesses
            .find(&harness)
            .and_then(|h| h.skills.as_ref().map(|s| s.invoke.clone()))
            .unwrap_or_else(|| "{name}".into());
        let text = words::fill(
            "team.say_prompt",
            &[
                ("skill", &invoke.replace("{name}", "weave")),
                ("folder", &format!(".fab7/weaves/{name}")),
                ("words", words),
            ],
        );
        let writer = self.team.new.as_ref().and_then(|n| n.writer);
        let running = writer.filter(|p| client.panes.iter().any(|v| v.id == *p && v.running));
        match running {
            Some(pane) => {
                if let Some(Err(e)) = self.client_mut(&root).map(|c| c.say(pane, &text)) {
                    self.why_not(e.to_string());
                }
            }
            None => {
                if self.start_agent_in_project(&root, &harness, None)
                    && let Some(n) = &mut self.team.new
                {
                    n.to_say = Some(text);
                }
            }
        }
    }

    /// An agent started: the writer New team waits for is given its words.
    pub(super) fn team_started(&mut self, root: &Path, pane: u32) {
        let Some(n) = &mut self.team.new else { return };
        let Some(text) = n.to_say.take() else { return };
        n.writer = Some(pane);
        if let Some(Err(e)) = self.client_mut(root).map(|c| c.say(pane, &text)) {
            self.why_not(e.to_string());
        }
    }
}

#[cfg(test)]
mod tests;
