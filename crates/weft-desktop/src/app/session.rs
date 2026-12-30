//! The agents that run with no terminal: what their conversations and their
//! foot hold here, and what each act there does.

use std::path::{Path, PathBuf};

use weft_core::conversation::{Item, Kind};
use weft_core::queue::{Message, State};
use weft_core::session::{Runs, Session};
use weft_core::steps::Step;
use weft_proto::SessionVerb;

use super::WeftDesktopApp;
use crate::action::{Focus, FootMenu, Menu, SessionAct, SheetAct};
use crate::daemon::Then;
use crate::gpui::Element;
use crate::panes_view::file_list;
use crate::request::{Answering, Need};
use crate::session_view::{Foot, render_foot};
use crate::text_field::TextField;
use crate::tree_view::now_millis;

/// What the window holds of one agent besides what weftd tells of it.
#[derive(Debug, Default)]
pub struct Talk {
    /// What it needs of the person, as chosen so far.
    pub answering: Option<Answering>,
    /// What was answered in it, and when: kept in its conversation.
    pub answered: Vec<(i64, String)>,
    /// The step picked for the message in its field.
    pub step: Option<Step>,
}

impl WeftDesktopApp {
    /// The session of the agent in front, when it runs with no terminal.
    pub(super) fn front_agent(&self) -> Option<(PathBuf, &Session)> {
        let tab = self.active_tab()?;
        let s = self.client(&tab.project)?.agent(tab.pane)?;
        Some((tab.project, s))
    }

    /// Whether the agent in front shows: its pane, its Eval's page, or its
    /// page as a team's coach.
    pub(super) fn front_shows(&self) -> bool {
        self.places.page().is_none()
            || self.eval_in_front().is_some()
            || self.opening_in_front()
            || self.coach_shown().is_some()
    }

    /// The step picked for the message in this agent's field.
    pub(super) fn step_of(&self, project: &Path, pane: u32) -> Option<Step> {
        self.talks.get(&(project.to_path_buf(), pane))?.step
    }

    pub(super) fn set_step(&mut self, project: &Path, pane: u32, step: Option<Step>) {
        self.talks.entry((project.to_path_buf(), pane)).or_default().step = step;
    }

    /// Where the keyboard rests: the message field of the agent in front, or
    /// its terminal where that is what shows.
    pub(super) fn rest(&self) -> Focus {
        match self.front_agent() {
            Some((_, s))
                if self.front_shows() && matches!(s.runs, Runs::Starting | Runs::Headless) =>
            {
                if s.signed_out { Focus::Terminal } else { Focus::Message }
            }
            _ => Focus::Terminal,
        }
    }

    /// Each agent's request as it stands, and the keyboard where there is
    /// something to type in. A request that arrives never takes it.
    pub(crate) fn settle(&mut self) {
        let mut needs = Vec::new();
        for c in &self.store.clients {
            for p in &c.panes {
                needs
                    .extend(p.session.as_ref().map(|s| ((c.root.clone(), p.id), Answering::of(s))));
            }
        }
        for (key, now) in needs {
            let talk = self.talks.entry(key).or_default();
            if talk.answering.as_ref().map(|a| a.need) != now.as_ref().map(|a| a.need) {
                talk.answering = now;
            }
        }
        let resting = match self.typing.focus {
            Focus::Request(part) => self.request_field(part).is_none(),
            Focus::Terminal | Focus::Message => self.front_agent().is_some(),
            // The button it was on is gone.
            Focus::Button => !self.button_shows(),
            _ => false,
        };
        if resting {
            self.typing.focus = self.rest();
        }
    }

    /// What sits under the agent in front: its Eval line and message field,
    /// its own terminal, or Resume.
    pub(super) fn foot(&self) -> Option<Element> {
        let tab = self.active_tab()?;
        let c = self.client(&tab.project)?;
        let view = c.view(tab.pane)?;
        let typing = self.typing.focus == Focus::Message;
        let coach = self.coach_shown();
        let files = self.file_matches().map(|(found, chosen)| file_list(&found, chosen));
        let session = view.session.as_ref()?;
        render_foot(Foot {
            project: &c.root,
            name: &c.name,
            title: c.row_of(tab.pane).and_then(|r| r.title.as_deref()),
            session,
            connected: c.is_connected(),
            heard: c.lost,
            draft: self.message_text(),
            step: self.step_of(&tab.project, tab.pane),
            typing,
            files,
            menu: match self.dialogs.menu {
                Some(Menu::Foot(menu)) => Some(menu),
                _ => None,
            },
            width: self.panes_width(),
            split: self.state.panes.groups.len() > 1,
            coach_of: coach.as_deref(),
            reviews: self.talks.get(&(tab.project.clone(), tab.pane)).is_some_and(|t| {
                let shown = t.answering.as_ref().filter(|a| !a.closed);
                shown.is_some_and(|a| matches!(a.need, Need::Hooks(_) | Need::Servers(_)))
            }),
            making: self.making_panes().contains_key(&(tab.project.clone(), tab.pane)),
            on: self.eval_in_front(),
            opening: c.opens_eval(session.unit.as_deref()),
            now: now_millis(),
            zone: c.zone,
        })
    }

    fn front_talk(&mut self) -> Option<&mut Talk> {
        let tab = self.active_tab()?;
        self.talks.get_mut(&(tab.project, tab.pane))
    }

    /// The person's own words for one part of what the agent in front asks.
    pub fn request_field(&mut self, part: usize) -> Option<&mut TextField> {
        let answering = self.front_talk()?.answering.as_mut().filter(|a| !a.closed)?;
        answering.own.get_mut(part)
    }

    /// The field with the keyboard changed.
    pub(crate) fn typed(&mut self) {
        match self.typing.focus {
            Focus::Message => self.message_changed(),
            Focus::Request(part) => self.request_changed(part),
            _ => {}
        }
    }

    /// Words were typed there: they stand in place of the option picked.
    fn request_changed(&mut self, part: usize) {
        let many = self.front_agent().is_some_and(|(_, s)| {
            let asks = s.asks.first();
            asks.is_some_and(|a| {
                crate::request::chooses(a, &s.harness).get(part).is_some_and(|c| c.many)
            })
        });
        if let Some(a) = self.front_talk().and_then(|t| t.answering.as_mut()) {
            a.wrote(part, many);
        }
    }

    /// A request put away shows again once its agent is brought to front.
    pub(super) fn show_request(&mut self, project: &Path, pane: u32) {
        let talk = self.talks.get_mut(&(project.to_path_buf(), pane));
        if let Some(a) = talk.and_then(|t| t.answering.as_mut()) {
            a.closed = false;
        }
    }

    pub(super) fn session_act(&mut self, project: PathBuf, pane: u32, act: SessionAct) {
        let Some(s) = self.client(&project).and_then(|c| c.agent(pane)).cloned() else { return };
        let does = match act {
            SessionAct::Menu(menu) => {
                self.toggle(Menu::Foot(menu));
                return;
            }
            // The ring stays, for another look or another pick.
            SessionAct::Step(step) => {
                let picked = self.step_of(&project, pane) == Some(step);
                self.set_step(&project, pane, (!picked).then_some(step));
                return;
            }
            SessionAct::Model(id) => SessionVerb::Pick { model: Some(id), effort: None },
            SessionAct::Effort(id) => SessionVerb::Pick { model: None, effort: Some(id) },
            SessionAct::Stop => SessionVerb::Cancel,
            SessionAct::Inbox { id, act } => {
                if act == "delete" {
                    let again = SessionAct::Inbox { id: id.clone(), act };
                    let yes = crate::session_view::session_act(&project, pane, again);
                    if self.asks_first("delete_message", &[], yes) {
                        return;
                    }
                }
                self.dialogs.menu = (s.inbox.len() > 1).then_some(Menu::Foot(FootMenu::Inbox));
                if act == "edit" {
                    self.dialogs.menu = None;
                    let verb = SessionVerb::Inbox { id, act: act.into() };
                    let call = weft_proto::Call::Session { pane, verb };
                    self.ask_of(&project, call, Then::Draft { pane });
                    return;
                }
                SessionVerb::Inbox { id, act: act.into() }
            }
            SessionAct::Choose { part, option, many } => {
                if let Some(a) = self.answering(&project, pane) {
                    a.choose(part, option, many);
                }
                return;
            }
            SessionAct::Close => {
                if let Some(a) = self.answering(&project, pane) {
                    a.closed = true;
                }
                self.settle();
                return;
            }
            SessionAct::Proceed => return self.proceed(&project, &s),
            SessionAct::Terminal => match s.runs {
                Runs::Terminal => SessionVerb::Back,
                _ => self.terminal_of(&project, pane),
            },
            SessionAct::Resume => SessionVerb::Resume,
            SessionAct::End => SessionVerb::End,
            SessionAct::Eval => {
                if let Some(unit) = s.unit {
                    self.ask_eval(project, unit);
                }
                return;
            }
            SessionAct::StopEval(eval) => {
                return self.sheet_act(SheetAct::StopEval { project, eval });
            }
            SessionAct::OpenEval(eval) => {
                return self.sheet_act(SheetAct::EvalView { project, eval });
            }
        };
        self.session_verb(&project, pane, does);
    }

    fn answering(&mut self, project: &Path, pane: u32) -> Option<&mut Answering> {
        self.talks.get_mut(&(project.to_path_buf(), pane))?.answering.as_mut()
    }

    /// The app's own terminal, the size its place on screen last had.
    fn terminal_of(&self, project: &Path, pane: u32) -> SessionVerb {
        let (rows, cols) = self.pane_view(project, pane).map_or((24, 80), |v| v.size());
        SessionVerb::Terminal { rows, cols, light: self.light }
    }

    fn session_verb(&mut self, project: &Path, pane: u32, verb: SessionVerb) {
        let sent = self.client_mut(project).map(|c| c.session_act(pane, verb));
        if let Some(Err(e)) = sent {
            self.fail(e.to_string());
        }
    }

    fn ask_of(&mut self, project: &Path, call: weft_proto::Call, then: Then) {
        let sent = self.client_mut(project).map(|c| c.tell(call, then));
        if let Some(Err(e)) = sent {
            self.fail(e.to_string());
        }
    }

    /// What was chosen is answered; what its app asks for itself opens there.
    fn proceed(&mut self, project: &Path, s: &Session) {
        let key = (project.to_path_buf(), s.pane);
        let answering = self.talks.get(&key).and_then(|t| t.answering.clone());
        let Some(a) = answering.filter(|a| !a.closed) else { return };
        if a.need == Need::SignedOut {
            return self.sign_in(&s.harness);
        }
        if !matches!(a.need, Need::Ask(_)) {
            let verb = self.terminal_of(project, s.pane);
            return self.session_verb(project, s.pane, verb);
        }
        let Some((verb, words)) = a.answer(s) else { return };
        let now = now_millis();
        let zone = self.client(project).map_or(0, |c| c.zone);
        let kept = a.kept(s, &verb, &crate::tree_view::clock(now, zone));
        self.session_verb(project, s.pane, verb);
        if let Some(talk) = self.talks.get_mut(&key) {
            talk.answered.extend(kept.map(|k| (now, k)));
            // One answer each: what is asked next comes with what weftd says.
            if let Some(a) = &mut talk.answering {
                a.closed = true;
            }
        }
        if let Some(words) = words {
            self.say_to(project, s.pane, words);
        }
        self.settle();
    }

    /// A message for an agent: the field is free at once, and has the words
    /// back if it could not be taken.
    pub(super) fn say_to(&mut self, project: &Path, pane: u32, text: String) {
        let verb = SessionVerb::Prompt { text: text.clone(), step: None };
        let call = weft_proto::Call::Session { pane, verb };
        let then = Then::Said { pane, text: text.clone(), step: None };
        let sent = self.client_mut(project).map(|c| c.tell(call, then));
        if let Some(Err(e)) = sent {
            self.fail(e.to_string());
            self.back_in_field(project, pane, &text, None);
        }
    }

    /// Words put back in an agent's message field, before what it holds now.
    pub(super) fn back_in_field(
        &mut self,
        project: &Path,
        pane: u32,
        words: &str,
        step: Option<Step>,
    ) {
        if step.is_some() {
            self.set_step(project, pane, step);
        }
        let field = self.field_of(project, pane);
        let held = field.text().to_string();
        let all = if held.is_empty() { words.to_string() } else { format!("{words}\n{held}") };
        field.set_text(&all);
        self.settle();
    }

    /// What its agent took that its conversation shows by now is no longer
    /// shown after it. What the conversation has from the person since then
    /// is these, in their order: an app may keep a command in other words.
    pub(super) fn landed(&mut self, project: &Path, pane: u32) {
        let key = (project.to_path_buf(), pane);
        let Some(items) = self.store.conversations.get(&key).cloned() else {
            return;
        };
        // With older pages not read, the first item is as far back as this
        // tells: what was taken before it is in one of those pages.
        let older = self.store.conversation_cursors.get(&key).is_some_and(|c| c.0.is_some());
        let reach = items.iter().find_map(|i| i.at).filter(|_| older);
        if let Some(view) = self.pane_view_mut(project, pane) {
            view.landed.retain(|m| reach.is_none_or(|first| m.at >= first));
            let shown = shown(&items, &view.landed.iter().collect::<Vec<_>>());
            view.landed.drain(..shown);
        }
    }
}

/// What the conversation does not show yet, each with whether it is still on
/// its way: what its agent took, then what is on its way. An app may say that
/// it took a message only as its turn ends, and have it there before.
pub(crate) fn coming<'a>(
    landed: &'a [Message],
    sending: &'a [Message],
    items: &[Item],
) -> Vec<(&'a Message, bool)> {
    let handed = sending.iter().filter(|m| m.state == State::Handed);
    let took: Vec<(&Message, bool)> =
        landed.iter().map(|m| (m, false)).chain(handed.map(|m| (m, true))).collect();
    let seen = shown(items, &took.iter().map(|(m, _)| *m).collect::<Vec<_>>());
    let waiting = sending.iter().filter(|m| m.state != State::Handed).map(|m| (m, true));
    took[seen..].iter().copied().chain(waiting).collect()
}

/// How many of what its agent took a conversation has: what is the person's in
/// it since the first of these, whose app's clock may be a little before
/// weftd's. One without times has those that its last ones are, by their words.
fn shown(items: &[Item], took: &[&Message]) -> usize {
    let Some(first) = took.first() else { return 0 };
    let persons: Vec<&Item> = items.iter().filter(|i| i.kind == Kind::Person).collect();
    let most = persons.len().min(took.len());
    if persons.iter().all(|i| i.at.is_some()) {
        let since = persons.iter().filter(|i| i.at.is_some_and(|at| at >= first.at - 2_000));
        return since.count().min(most);
    }
    // `/plan` and the like may be kept without the command.
    let is = |(i, m): (&&Item, &&Message)| {
        i.text.as_deref().is_some_and(|t| m.text.trim().ends_with(t.trim()))
    };
    let last = |n: &usize| persons[persons.len() - n..].iter().zip(took).all(is);
    (1..=most).rev().find(last).unwrap_or(0)
}
