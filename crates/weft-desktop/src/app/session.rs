//! The agents that run with no terminal: what their conversations and their
//! foot hold here, and what each act there does.

use std::path::{Path, PathBuf};

use weft_core::conversation::{Item, Kind};
use weft_core::queue::{Message, State};
use weft_core::session::{Runs, Session};
use weft_core::steps::Step;
use weft_core::words::{fill, word};
use weft_proto::SessionVerb;

use super::WeftDesktopApp;
use crate::action::{Action, Focus, Menu, PaneAct, SessionAct, SheetAct};
use crate::added::{Added, Given, Shown};
use crate::daemon::Then;
use crate::gpui::Element;
use crate::panes_view::file_list;
use crate::request::{Answering, Need};
use crate::session_view::{Foot, render_foot};
use crate::store::Apart;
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
    /// The files added to it.
    pub added: Vec<Added>,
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

    pub(crate) fn added(&self, project: &Path, pane: u32) -> &[Added] {
        self.talks.get(&(project.to_path_buf(), pane)).map_or(&[], |t| &t.added)
    }

    /// Files added to the message of an agent, in its field: each shows at once and
    /// goes once it is ready, as the window says when it has seen to
    /// `to_make_ready`.
    fn add(&mut self, project: &Path, pane: u32, given: Vec<Given>) {
        let key = (project.to_path_buf(), pane);
        for given in given {
            self.last_added += 1;
            let id = self.last_added;
            let added = Added { id, name: given.name(), shown: None, file: None };
            self.talks.entry(key.clone()).or_default().added.push(added);
            self.to_make_ready.push((id, given));
        }
    }

    /// Files the person gave now: their agent is in front, its field ready. One
    /// that takes no message takes none.
    pub fn give(&mut self, project: &Path, pane: u32, given: Vec<Given>) {
        let s = self.client(project).and_then(|c| c.agent(pane));
        let (runs, asks) = (s.map(|s| s.runs), s.is_some_and(|s| !s.asks.is_empty()));
        if !matches!(runs, Some(Runs::Starting | Runs::Headless)) || asks {
            return;
        }
        self.acts.failed = None;
        self.add(project, pane, given);
        if self.front() != Some((project.to_path_buf(), pane)) {
            self.bring_to_front(project.to_path_buf(), pane);
        }
        self.typing.focus = self.rest();
        self.settle();
    }

    /// A file is ready to go, or could not be read. One taken off meanwhile
    /// goes with nothing.
    pub fn made_ready(&mut self, id: u64, made: std::io::Result<(PathBuf, Option<Shown>)>) {
        let mut all = self.talks.values_mut();
        let Some(of) = all.find_map(|t| t.added.iter().any(|a| a.id == id).then_some(&mut t.added))
        else {
            return;
        };
        let at = of.iter().position(|a| a.id == id).unwrap_or_default();
        match made {
            Ok((file, shown)) => (of[at].file, of[at].shown) = (Some(file), shown),
            Err(e) => {
                let gone = of.remove(at);
                let why = match e.kind() {
                    std::io::ErrorKind::NotFound => word("refused.no_file"),
                    _ => word("refused.failed"),
                };
                self.fail(fill("composer.not_added", &[("name", &gone.name), ("why", why)]));
            }
        }
    }

    pub(super) fn take_off(&mut self, project: &Path, pane: u32, id: u64) {
        if let Some(t) = self.talks.get_mut(&(project.to_path_buf(), pane)) {
            t.added.retain(|a| a.id != id);
        }
    }

    /// Where the keyboard rests: the message field of the agent in front, or
    /// its terminal where that is what shows.
    pub(super) fn rest(&self) -> Focus {
        if self.takes_words() && !self.speaks_here() { Focus::Message } else { Focus::Terminal }
    }

    /// Each agent's request as it stands, and the keyboard where there is
    /// something to type in. A request that arrives never takes it.
    pub(crate) fn settle(&mut self) {
        let mut needs = Vec::new();
        for c in &self.store.clients {
            for p in &c.panes {
                let of = |s| ((c.root.clone(), p.id), Answering::of(s), c.is_connected());
                needs.extend(p.session.as_ref().map(of));
            }
        }
        for (key, now, connected) in needs {
            let talk = self.talks.entry(key).or_default();
            // An answer on its way as the daemon went is not known to be there.
            if let Some(a) = talk.answering.as_mut().filter(|_| !connected) {
                a.sent = false;
            }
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
    /// A subagent opened in its place takes no words.
    pub(super) fn foot(&self) -> Option<Element> {
        if self.sub_agent_in_front() {
            return None;
        }
        let tab = self.active_tab()?;
        let c = self.client(&tab.project)?;
        let view = c.view(tab.pane)?;
        let typing = self.typing.focus == Focus::Message;
        let coach = self.coach_shown();
        let files = self.file_matches().map(|(found, chosen)| file_list(&found, chosen));
        let session = view.session.as_ref()?;
        // Let go of, the slider stays where it was until the daemon answers.
        let asked = |a: &Action| match a {
            Action::Pane(PaneAct::Session { project, pane, act: SessionAct::Effort(id) })
                if *project == tab.project && *pane == tab.pane =>
            {
                session.efforts.iter().position(|e| e.id == *id)
            }
            _ => None,
        };
        let level = self.dialogs.level.or_else(|| self.acts.waits(asked));
        let called = crate::panes_view::tab_name(&self.store.clients, &tab)?;
        render_foot(Foot {
            project: &c.root,
            name: &c.name,
            called: &called,
            title: c.row_of(tab.pane).and_then(|r| r.title.as_deref()),
            session,
            connected: c.is_connected(),
            heard: c.lost,
            draft: self.message_text(),
            step: self.step_of(&tab.project, tab.pane),
            added: self.added(&tab.project, tab.pane),
            typing,
            files,
            menu: match self.dialogs.menu {
                Some(Menu::Foot(menu)) => Some(menu),
                _ => None,
            },
            level,
            speech: self.speech_shown(),
            no_mic: self.speech.no,
            width: self.panes_width(),
            above: self.above_field(),
            split: self.state.panes.groups.len() > 1,
            coach_of: coach.as_deref(),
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
        let answering = self.front_talk()?.answering.as_mut().filter(|a| !a.sent)?;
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

    /// What the person answered could not be taken: it asks still, as they
    /// chose.
    pub(super) fn answer_again(&mut self, project: &Path, pane: u32) {
        if let Some(a) = self.answering(project, pane) {
            a.sent = false;
        }
    }

    pub(super) fn session_act(&mut self, project: PathBuf, pane: u32, act: SessionAct) {
        let Some(s) = self.client(&project).and_then(|c| c.agent(pane)).cloned() else { return };
        let does = match act {
            SessionAct::Menu(menu) => {
                self.toggle(Menu::Foot(menu));
                if menu == crate::action::FootMenu::Model && self.dialogs.menu.is_some() {
                    self.session_verb(&project, pane, SessionVerb::Limits);
                }
                return;
            }
            SessionAct::Speak => return self.speak(&project, pane),
            SessionAct::Step(step) => return self.set_step(&project, pane, step),
            SessionAct::TakeOff(id) => {
                self.take_off(&project, pane, id);
                return;
            }
            SessionAct::Model(id) => SessionVerb::Pick { model: Some(id), effort: None },
            SessionAct::Effort(id) => SessionVerb::Pick { model: None, effort: Some(id) },
            SessionAct::Stop => SessionVerb::Cancel,
            SessionAct::StopOne(id) => SessionVerb::Stop { id },
            SessionAct::SubAgent(sub) => {
                let key = (project.clone(), pane);
                match sub {
                    Some(id) => {
                        self.store.sub_agents.insert(key, id.clone());
                        self.read_apart(&project, Apart::Child { pane, id });
                    }
                    None => _ = self.store.sub_agents.remove(&key),
                }
                return self.settle();
            }
            SessionAct::Message { id, act } => {
                if act == "delete" {
                    let again = SessionAct::Message { id: id.clone(), act };
                    let yes = crate::session_view::session_act(&project, pane, again);
                    if self.asks_first("delete_message", &[], yes) {
                        return;
                    }
                }
                if act == "edit" {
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
        let Some(a) = answering.filter(|a| !a.sent) else { return };
        if a.need == Need::SignedOut {
            let account = s.account.as_ref().map(|a| a.id.clone()).unwrap_or_default();
            return self.sign_in(&s.harness, crate::daemon::Whose::Account(account));
        }
        if !matches!(a.need, Need::Ask(_)) {
            let verb = self.terminal_of(project, s.pane);
            return self.session_verb(project, s.pane, verb);
        }
        let Some((verb, words)) = a.answer(s) else { return };
        let now = now_millis();
        let zone = self.client(project).map_or(0, |c| c.zone);
        let kept = a.kept(s, &verb, &crate::tree_view::clock(now, zone));
        let call = weft_proto::Call::Session { pane: s.pane, verb };
        let then = Then::Answered { pane: s.pane };
        if let Some(Err(e)) = self.client_mut(project).map(|c| c.tell(call, then)) {
            return self.fail(e.to_string());
        }
        if let Some(talk) = self.talks.get_mut(&key) {
            talk.answered.extend(kept.map(|k| (now, k)));
            // One answer each: what is asked next comes with what weftd says.
            if let Some(a) = &mut talk.answering {
                a.sent = true;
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
        let verb = SessionVerb::Prompt { text: text.clone(), step: None, files: vec![] };
        let call = weft_proto::Call::Session { pane, verb };
        let then = Then::Said { pane, text: text.clone(), step: None, files: vec![] };
        let sent = self.client_mut(project).map(|c| c.tell(call, then));
        if let Some(Err(e)) = sent {
            self.fail(e.to_string());
            self.back_in_field(project, pane, &text, None, vec![]);
        }
    }

    /// Words put back in an agent's message field, before what it holds now,
    /// with the files that went with them.
    pub(super) fn back_in_field(
        &mut self,
        project: &Path,
        pane: u32,
        words: &str,
        step: Option<Step>,
        files: Vec<PathBuf>,
    ) {
        if step.is_some() {
            self.set_step(project, pane, step);
        }
        self.add(project, pane, files.into_iter().map(Given::File).collect());
        self.put_before_speech(project, pane, words);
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
/// it since the first of these. Its app's clock may be a little before weftd's:
/// what it has from just before is the first of these only in the same words,
/// or it is the message before it. One without times has those that its last ones are, by their words.
fn shown(items: &[Item], took: &[&Message]) -> usize {
    let Some(first) = took.first() else { return 0 };
    let persons: Vec<&Item> = items.iter().filter(|i| i.kind == Kind::Person).collect();
    let most = persons.len().min(took.len());
    // `/plan` and the like may be kept without the command.
    let is = |(i, m): (&&Item, &&Message)| {
        i.text.as_deref().is_some_and(|t| m.text.trim().ends_with(t.trim()))
    };
    if persons.iter().all(|i| i.at.is_some()) {
        let near = |i: &&Item| i.at.is_some_and(|at| at >= first.at - 2_000);
        let before = |i: &&Item| i.at.is_some_and(|at| at < first.at) && !is((i, first));
        return persons.into_iter().filter(near).skip_while(before).count().min(most);
    }
    let last = |n: &usize| persons[persons.len() - n..].iter().zip(took).all(is);
    (1..=most).rev().find(last).unwrap_or(0)
}
