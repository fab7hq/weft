//! An Eval of a session's or an item's work: its dialog, its page, and the
//! Seal that the person may put on what it found.

use std::path::{Path, PathBuf};

use weft_core::eval_line::EvalLine;
use weft_core::eval_page::{Head, agent, head};
use weft_core::eval_stages;
use weft_core::eval_view::EvalView;
use weft_core::models::Offers;
use weft_core::session::{Named, Session};
use weft_core::words::word;

use super::{ActiveSheet, BottomBarState, SealQuestions, WeftDesktopApp};
use crate::action::Focus;
use crate::daemon::{Doing, Then, Working};
use crate::eval_dialog::{Choice, EvalAsk, EvalMenu, Props, Reader};
use crate::gpui::Element;
use crate::places::Place;
use crate::seal_dialog::Sealed;
use crate::tree_view::now_millis;

impl WeftDesktopApp {
    /// The session an Eval's unit is of, while a pane has it.
    fn session_of(&self, project: &Path, unit: &str) -> Option<&Session> {
        let sessions = self.client(project)?.panes.iter().filter_map(|p| p.session.as_ref());
        sessions.filter(|s| s.judge.is_none()).find(|s| s.unit.as_deref() == Some(unit))
    }

    /// Eval's dialog on `unit`: nothing starts until Proceed.
    pub(super) fn ask_eval(&mut self, project: PathBuf, unit: String) {
        let ask = EvalAsk {
            project: project.clone(),
            unit: unit.clone(),
            request: format!("{}-{}", std::process::id(), now_millis()),
            reads: None,
            harness: None,
            model: None,
            effort: None,
            menu: None,
        };
        self.bottom_bar = BottomBarState::EvalAsk(Box::new(ask));
        if let Some(c) = self.client_mut(&project) {
            c.skip_refused = None;
        }
        self.read_for_eval(&project, &unit);
    }

    /// What an Eval of `unit` would read, read now.
    pub(super) fn read_for_eval(&mut self, project: &Path, unit: &str) {
        if let Some(ask) = self.eval_ask_mut() {
            // What it said before stands until it is read again.
            ask.reads = ask.reads.take().filter(Result::is_ok);
        }
        let then = Then::Review { unit: unit.to_string() };
        let sent = self.client_mut(project).map(|c| c.read("review", unit, None, then));
        if let Some(Err(e)) = sent {
            self.read_for_eval_answered(project, unit, Err(e.to_string()));
        }
    }

    pub(super) fn read_for_eval_answered(
        &mut self,
        project: &Path,
        unit: &str,
        answer: Result<serde_json::Value, String>,
    ) {
        if let Some(ask) = self.eval_ask_mut().filter(|a| a.project == project && a.unit == unit) {
            ask.reads = Some(answer);
        }
    }

    fn eval_ask_mut(&mut self) -> Option<&mut EvalAsk> {
        match &mut self.bottom_bar {
            BottomBarState::EvalAsk(ask) => Some(ask),
            _ => None,
        }
    }

    pub(super) fn eval_menu(&mut self, menu: EvalMenu) {
        if let Some(ask) = self.eval_ask_mut() {
            ask.menu = (ask.menu != Some(menu)).then_some(menu);
        }
    }

    /// Who reads it, on what: a model is its harness's, and an effort its
    /// model's.
    pub(super) fn pick_reader(&mut self, menu: EvalMenu, id: String) {
        let Some(ask) = self.eval_ask_mut() else { return };
        ask.menu = None;
        match menu {
            EvalMenu::Readers => (ask.harness, ask.model, ask.effort) = (Some(id), None, None),
            EvalMenu::Models => (ask.model, ask.effort) = (Some(id), None),
            EvalMenu::Efforts => ask.effort = Some(id),
        }
    }

    /// What an agent app on this machine offers to run on.
    fn offers(&self, harness: &str) -> Option<Offers> {
        self.links().find_map(|c| Offers::of(c.config.as_ref()?, harness))
    }

    /// Whose work the dialog is about, by its harness's name.
    fn agent_asked(&self, ask: &EvalAsk) -> String {
        let read = ask.reads.as_ref().and_then(|r| r.as_ref().ok());
        let session = self.session_of(&ask.project, &ask.unit).map(|s| s.harness.clone());
        session.or_else(|| read?["agent"].as_str().map(String::from)).unwrap_or_default()
    }

    /// Who would read it, and on what, as the dialog says and as it is sent.
    fn reader(&self, ask: &EvalAsk) -> Option<Reader> {
        let c = self.client(&ask.project)?;
        let own = self.agent_asked(ask);
        let (stages, eval) = (c.routing.eval_stages.as_ref(), c.routing.get("eval"));
        let stage = eval_stages::resolve(stages, eval, &own);
        let stage = eval_stages::picked(stage, ask.harness.as_deref());
        let harness = stage.harness_of("read").to_string();
        let title = c.harnesses.0.iter().find(|h| h.name == harness);
        let title = title.map_or_else(|| harness.clone(), |h| h.title.clone());
        let named = |id: &str, all: &[Named]| {
            let known = all.iter().find(|n| n.id == id).cloned();
            known.unwrap_or_else(|| Named { id: id.into(), name: id.into() })
        };
        let offers = self.offers(&harness).unwrap_or_default();
        let models = offers.named();
        // The work's own app reads on what its session runs on; another on
        // what it starts on.
        let session = self.session_of(&ask.project, &ask.unit);
        let session = session.filter(|s| s.harness == harness && !s.model.is_empty());
        let starts = match session {
            Some(s) => (s.model.clone(), s.effort.clone()),
            None => (offers.model.clone(), offers.effort.clone()),
        };
        let role = stage.roles.iter().find(|(r, ..)| r == "read");
        let set = role.is_some();
        let (model, effort) = match role {
            Some((_, model, effort)) => {
                (model.clone().or(Some(offers.model.clone())), effort.clone())
            }
            None => (Some(starts.0), starts.1),
        };
        let model = ask.model.clone().or(model).filter(|m| !m.is_empty());
        let efforts = model.as_deref().and_then(|m| offers.efforts(m));
        let efforts = efforts.unwrap_or_default().to_vec();
        // Another model may not take the effort of the one before.
        let takes = |e: &String| efforts.iter().any(|n| n.id == *e);
        // With no effort set it reads at Balanced's, where its model has it.
        let balanced = eval_stages::BALANCED.to_string();
        let unset = role.is_none_or(|r| r.2.is_none());
        let effort = if unset && takes(&balanced) { Some(balanced) } else { effort };
        let effort = effort.filter(|e| (set && ask.model.is_none()) || takes(e));
        let effort = ask.effort.clone().or(effort);
        Some(Reader {
            harness,
            title,
            model: model.map(|m| named(&m, &models)),
            effort: effort.map(|e| named(&e, &efforts)),
            models,
            efforts,
            set: set && ask.model.is_none() && ask.effort.is_none(),
        })
    }

    pub(super) fn eval_dialog(&self) -> Option<Element> {
        let BottomBarState::EvalAsk(ask) = &self.bottom_bar else { return None };
        let c = self.client(&ask.project)?;
        let own = self.agent_asked(ask);
        let choices = c.harnesses.0.iter().map(|h| Choice {
            harness: h.name.clone(),
            title: h.title.clone(),
            ready: self.not_ready(&h.name).is_none(),
            own: h.name == own,
        });
        Some(crate::eval_dialog::render(&Props {
            ask,
            client: c,
            project: &c.name,
            agent: &own,
            reader: self.reader(ask)?,
            choices: choices.collect(),
            now: now_millis(),
            zone: c.zone,
        }))
    }

    /// Proceed: the Eval opens, as its dialog said.
    pub(super) fn open_eval(&mut self) {
        let BottomBarState::EvalAsk(ask) = &self.bottom_bar else { return };
        if !ask.ready() {
            return;
        }
        let Some(reader) = self.reader(ask) else { return };
        let ask = ask.clone();
        self.bottom_bar = BottomBarState::None;
        let sent = |n: Option<Named>| n.map(|n| n.id).filter(|_| !reader.set);
        let call = weft_proto::Call::EvalOpen {
            unit: ask.unit.clone(),
            request: ask.request,
            harness: Some(reader.harness),
            model: sent(reader.model),
            effort: sent(reader.effort),
        };
        let working =
            Working { doing: Doing::Opening, about: String::new(), work: Some(ask.unit.clone()) };
        let sent = self.client_mut(&ask.project).map(|c| c.tell(call, Then::Working(working)));
        match sent {
            Some(Err(e)) => self.fail(e.to_string()),
            // Its page shows it open: its steps, then its readings.
            Some(Ok(_)) => {
                let (project, unit) = (ask.project, ask.unit);
                let session = self.session_of(&project, &unit);
                let title = session
                    .and_then(|s| self.session_title(&project, s))
                    .or_else(|| self.places.page().map(|s| self.sheet_name(s)))
                    .unwrap_or_default();
                self.places.push(ActiveSheet::EvalOpening { project, unit, title });
            }
            None => {}
        }
    }

    /// An Eval opened, or would not: its opening page becomes its page, or
    /// goes, and the bar says why.
    pub(super) fn eval_opened(&mut self, root: &Path, unit: Option<&str>, eval: Option<&str>) {
        let held = |p: &&ActiveSheet| {
            matches!(p, ActiveSheet::EvalOpening { project, unit: u, .. }
                if project == root && Some(u.as_str()) == unit)
        };
        let Some(opening) = self.places.pages().find(held).cloned() else { return };
        let shown = self.places.page() == Some(&opening);
        match eval {
            Some(eval) => {
                let (project, eval) = (root.to_path_buf(), eval.to_string());
                let at = Vec::new();
                let page =
                    ActiveSheet::EvalView { project: project.clone(), eval: eval.clone(), at };
                self.places.replace(&opening, page);
                if shown {
                    self.show_eval(project, eval, Vec::new());
                }
            }
            None if shown => self.sheet_act(crate::action::SheetAct::Back),
            None => self.places.retain(|p| *p != Place::Page(opening.clone())),
        }
    }

    /// An Eval's page, over the panes: its session is the one in front, so
    /// what is said under it goes there.
    pub(super) fn show_eval(&mut self, project: PathBuf, eval: String, at: Vec<String>) {
        let unit = self.client(&project).and_then(|c| {
            c.work.record.evals.iter().find(|e| e.id == eval)?.of.as_ref().map(|of| of.unit.clone())
        });
        let pane = unit.and_then(|u| self.session_of(&project, &u)).map(|s| s.pane);
        if let Some(pane) = pane {
            self.bring_to_front(project.clone(), pane);
        }
        if let Some(c) = self.client_mut(&project) {
            let _ = c.read("eval", &eval, None, Then::EvalView { eval: eval.clone() });
        }
        self.places.push(ActiveSheet::EvalView { project, eval, at });
        self.settle();
    }

    /// The Eval whose page shows, when it is of the agent in front.
    pub(super) fn eval_in_front(&self) -> Option<&str> {
        let Some(ActiveSheet::EvalView { project, eval, .. }) = self.places.page() else {
            return None;
        };
        let (root, s) = self.front_agent()?;
        let e = self.client(project)?.work.record.evals.iter().find(|e| e.id == *eval)?;
        let of = e.of.as_ref()?;
        (root == *project && s.unit.as_deref() == Some(of.unit.as_str())).then_some(eval.as_str())
    }

    /// Whether the page shows an Eval of the agent in front that opens.
    pub(super) fn opening_in_front(&self) -> bool {
        let Some(ActiveSheet::EvalOpening { project, unit, .. }) = self.places.page() else {
            return false;
        };
        self.front_agent()
            .is_some_and(|(root, s)| root == *project && s.unit.as_deref() == Some(unit.as_str()))
    }

    /// What stands over an Eval's page.
    pub(super) fn eval_head(&self, project: &Path, eval: &str) -> Option<Head> {
        let c = self.client(project)?;
        let record = &c.work.record;
        let e = record.evals.iter().find(|e| e.id == eval)?;
        let unit = e.of.as_ref().map(|of| of.unit.as_str()).unwrap_or_default();
        let s = self.session_of(project, unit);
        let agent = s.and_then(|s| {
            let row = c.sessions.iter().find(|r| Some(&r.id) == s.session.as_ref());
            agent(s, row.map(|r| r.last))
        });
        let harness = self.eval_view(project, eval).map(|v| v.agent).filter(|a| !a.is_empty());
        let harness = harness.or_else(|| s.map(|s| s.harness.clone())).unwrap_or_default();
        let line: Option<&EvalLine> = s.and_then(|s| s.eval.as_ref());
        Some(head(e, record, (&harness, agent), line, (now_millis(), c.zone)))
    }

    /// The work an Eval read, as its page and its Seal name it.
    pub(super) fn sealed(&self, project: &Path, eval: &str) -> Sealed {
        let view = self.eval_view(project, eval);
        let unit = self.client(project).and_then(|c| {
            let of = c.work.record.evals.iter().find(|e| e.id == eval)?.of.as_ref();
            of.map(|of| of.unit.clone())
        });
        let session = unit.and_then(|u| self.session_of(project, &u));
        let told = |say: fn(&EvalView) -> &String| view.as_ref().map(say).cloned();
        Sealed {
            title: told(|v| &v.title)
                .or_else(|| self.session_title(project, session?))
                .filter(|t| !t.is_empty())
                .unwrap_or_else(|| {
                    let root = self.client(project).and_then(|c| c.work.of_eval(eval));
                    root.map(|u| self.work_title(project, &u.root)).unwrap_or_default()
                }),
            scope: self.eval_head(project, eval).map(|h| h.scope).unwrap_or_default(),
            agent: told(|v| &v.agent)
                .or_else(|| session.map(|s| s.harness.clone()))
                .unwrap_or_default(),
        }
    }

    /// A session's title, as the list of sessions has it.
    fn session_title(&self, project: &Path, s: &Session) -> Option<String> {
        let rows = &self.client(project)?.sessions;
        rows.iter().find(|r| Some(&r.id) == s.session.as_ref())?.title.clone()
    }

    fn eval_view(&self, project: &Path, eval: &str) -> Option<EvalView> {
        let read = &self.client(project)?.read;
        let view = read.get(&Then::EvalView { eval: eval.to_string() })?;
        serde_json::from_value(view.clone()).ok()
    }

    /// Put what an Eval found in the message field of its session, quoted.
    pub(super) fn quote(&mut self, project: &Path, words: &str) {
        let Some((root, s)) = self.front_agent().filter(|(root, _)| root == project) else {
            return;
        };
        let pane = s.pane;
        let quoted: Vec<String> = words.lines().map(|l| format!("> {l}")).collect();
        let field = self.field_of(&root, pane);
        let held = field.text().trim_end().to_string();
        let before = if held.is_empty() { String::new() } else { format!("{held}\n\n") };
        field.set_text(&format!("{before}{}\n", quoted.join("\n")));
        self.focus = Focus::Message;
    }

    /// Undo reads where the work started, then asks.
    pub(super) fn offer_undo(&mut self, project: &Path, eval: String) {
        if let Some(c) = self.client_mut(project) {
            let _ = c.read("commits", &eval, None, Then::Commits { eval: eval.clone() });
        }
    }

    /// The commit picked: its session is asked to put the code back.
    pub(super) fn undo(&mut self) {
        let bar = std::mem::replace(&mut self.bottom_bar, BottomBarState::None);
        let BottomBarState::Undo { project, eval, commits, picked } = bar else { return };
        let Some(c) = self.client_mut(&project) else { return };
        let sent = c.act("undo", None, Some(&commits[picked].id), Some(&eval));
        if let Err(e) = sent {
            self.fail(e.to_string());
        }
    }

    /// The Seal of an Eval: what it asks first, then the decision.
    pub(super) fn offer_seal(&mut self, project: PathBuf, eval: String) {
        let Some(c) = self.client_mut(&project) else { return };
        if let Some(why) = weft_core::work::sealed_already(&c.work.record, &eval) {
            return self.fail(&why);
        }
        let completed = |e: &&weft_core::work::Eval| e.id == eval && e.completed() && !e.voided;
        if !c.work.record.evals.iter().any(|e| completed(&e)) {
            return self.fail(word("why.no_eval"));
        }
        let then = Then::Questions { eval: eval.clone() };
        let questions = match c.read("questions", &eval, None, then) {
            Ok(()) => SealQuestions::Reading,
            Err(_) => SealQuestions::Unasked,
        };
        self.bottom_bar = BottomBarState::SealDisposition {
            project,
            eval,
            selected: "accepted".into(),
            reason: None,
            questions,
            note: None,
        };
    }
}
