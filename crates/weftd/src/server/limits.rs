//! What is left of the person's plan, for each account of each agent app, as
//! the app itself last said. An app is asked when the daemon starts, once the
//! person looked at the apps, when a session of it opens, after each of its
//! turns, and when the person looks at an agent's limits. Nothing is kept on
//! disk: it is old at once.

use std::collections::{BTreeMap, BTreeSet};

use weft_core::accounts::OWN;
use weft_core::limits::Limit;
use weft_core::onboarding::View;

use super::models::{App, key};
use super::{Out, Session, Wake};
use crate::turns::now_millis;

/// How old an answer may be before a look at it asks again, in milliseconds.
const FRESH: i64 = 60_000;

#[derive(Default)]
pub(super) struct Kept {
    /// By the account's key: when it was said, and what.
    said: BTreeMap<String, (i64, Vec<Limit>)>,
    asking: BTreeSet<String>,
    /// Of those, the ones to ask again after: a turn ended meanwhile.
    again: BTreeSet<String>,
}

/// An app's answer: none when it could not tell.
pub(super) struct Said(pub App, pub Option<Vec<Limit>>);

impl Kept {
    pub(super) fn of(&self, app: &str, account: &str) -> Vec<Limit> {
        self.said.get(&key(app, account)).map(|(_, limits)| limits.clone()).unwrap_or_default()
    }

    /// Each row's own, for the apps with one account, and each account's.
    pub(super) fn fill(&self, view: &mut View) {
        for r in &mut view.rows {
            match &mut r.accounts {
                Some(all) => all.iter_mut().for_each(|a| a.limits = self.of(&r.name, &a.id)),
                None => r.limits = self.of(&r.name, OWN),
            }
        }
    }
}

impl Session {
    /// Ask one app, beside whatever it does. One being asked is asked again
    /// after only when something was used meanwhile.
    pub(super) fn ask_limits(&mut self, app: App, used: bool) {
        if app.run.limits.is_none() {
            return;
        }
        if !self.limits.asking.insert(app.key.clone()) {
            if used {
                self.limits.again.insert(app.key);
            }
            return;
        }
        let (tx, out) = (self.tx.clone(), self.outside.clone());
        let folder = self.socket.with_file_name("models");
        std::thread::spawn(move || {
            let _ = std::fs::create_dir_all(&folder);
            let limits = out.limits(&app.run, &folder);
            let _ = tx.send(Wake::Limits(Box::new(Said(app, limits))));
        });
    }

    pub(super) fn limits_said(&mut self, Said(app, limits): Said) {
        self.limits.asking.remove(&app.key);
        // What it said before stands where it cannot tell.
        if let Some(limits) = limits {
            self.keep_limits(&app.key, limits);
        }
        if self.limits.again.remove(&app.key) {
            self.ask_limits(app, false);
        }
    }

    /// The account this agent runs as is asked: in its own session where its
    /// protocol tells it, else by its command.
    pub(super) fn ask_agents_limits(&mut self, at: usize, pane: u32) {
        let Some(a) = self.projects[at].roster.agents.iter().find(|a| a.pane == pane) else {
            return;
        };
        let (harness, account) = (a.who().0, a.account.clone());
        let Some(run) = self.app_as(at, &harness, &account).filter(|h| h.limits.is_some()) else {
            return;
        };
        if !a.asks_limits() {
            self.ask_limits(App { key: key(&harness, &account), run }, true);
        }
    }

    /// The person looks at them: asked again unless it was said just now.
    pub(super) fn look_at_limits(&mut self, at: usize, pane: u32) {
        let agents = &self.projects[at].roster.agents;
        let Some(a) = agents.iter().find(|a| a.pane == pane) else { return };
        let of = key(&a.who().0, &a.account);
        let said = self.limits.said.get(&of).map(|(at, _)| *at);
        if said.is_none_or(|at| now_millis() - at > FRESH) {
            self.ask_agents_limits(at, pane);
        }
    }

    /// An agent's own session answered.
    pub(super) fn agents_limits(&mut self, at: usize, pane: u32, answer: &serde_json::Value) {
        let agents = &self.projects[at].roster.agents;
        let Some(a) = agents.iter().find(|a| a.pane == pane) else { return };
        let (harness, account) = (a.who().0, a.account.clone());
        let says = self.projects[at].known.harnesses.find(&harness).and_then(|h| h.limits.as_ref());
        let Some(limits) = says.map(|says| says.read(answer)) else { return };
        self.keep_limits(&key(&harness, &account), limits);
    }

    /// Nobody is signed in to it now: what was left was another's.
    pub(super) fn forget_limits(&mut self, at: usize, pane: u32) {
        let agents = &self.projects[at].roster.agents;
        let Some(a) = agents.iter().find(|a| a.pane == pane) else { return };
        let of = key(&a.who().0, &a.account);
        if self.limits.said.contains_key(&of) {
            self.keep_limits(&of, Vec::new());
        }
    }

    /// Those of accounts that are gone.
    pub(super) fn keep_limits_of(&mut self, apps: &[App]) {
        self.limits.said.retain(|of, _| apps.iter().any(|a| a.key == *of));
    }

    /// Keep them, and tell every agent of that account and the apps' view.
    fn keep_limits(&mut self, of: &str, limits: Vec<Limit>) {
        let before = self.limits.said.insert(of.into(), (now_millis(), limits.clone()));
        if before.is_some_and(|(_, before)| before == limits) {
            return;
        }
        let mut moved = Vec::new();
        for (at, p) in self.projects.iter_mut().enumerate().filter(|(_, p)| !p.closed) {
            for a in &mut p.roster.agents {
                if key(&a.who().0, &a.account) == of && a.limits != limits {
                    a.limits.clone_from(&limits);
                    moved.push((at, a.pane));
                }
            }
        }
        moved.into_iter().for_each(|(at, pane)| self.tell_agent(at, pane));
        self.setup_again();
    }

    /// The view as it was last told, with what is kept beside it as it stands.
    pub(super) fn setup_again(&mut self) {
        if let Some(view) = self.looks.seen() {
            let view = self.setup_told(serde_json::to_value(view).unwrap_or_default());
            self.clients.broadcast_all(&Out::Setup { view });
        }
    }
}
