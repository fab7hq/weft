//! The machine's settings as the person sees and changes them.

use super::*;

impl WeftDesktopApp {
    /// The machine's turbo, as the daemon last said.
    pub fn turbo(&self) -> bool {
        self.links().find(|c| c.config.is_some()).is_some_and(|c| c.machine_turbo())
    }

    /// A machine switch that is on until turned off (`notify`), as
    /// the daemon last said.
    pub(crate) fn machine_setting(&self, key: &str) -> bool {
        self.links()
            .find_map(|c| c.config.as_ref())
            .is_none_or(|c| c["machine"][key].as_bool() != Some(false))
    }

    /// One of the machine's settings turned, through the first daemon that
    /// answers: it tells every project.
    pub(crate) fn turn(&mut self, key: &str, on: bool) {
        self.set_setting(&[key.to_string()], Some(serde_json::json!(on)));
    }

    /// A setting of the machine's set, or taken out. A line of what judges must not do (`ringframe.eval.deny.<n | +>`) is written as
    /// the list that holds it.
    pub(crate) fn set_setting(&mut self, key: &[String], value: Option<serde_json::Value>) {
        let (key, value) = self.as_written(key, value);
        if let Some(c) = self.machine_link_mut()
            && let Ok(id) = c.set_config(&key, value)
        {
            c.owed_for(id, Then::Refusal);
        }
    }

    /// A key into a list written as the whole list, as the daemon last said it.
    pub(super) fn as_written(
        &self,
        key: &[String],
        value: Option<serde_json::Value>,
    ) -> (Vec<String>, Option<serde_json::Value>) {
        use serde_json::Value;
        let k: Vec<&str> = key.iter().map(String::as_str).collect();
        match k[..] {
            ["ringframe", "eval", "deny", which] => {
                let list_key: Vec<String> =
                    ["ringframe", "eval", "deny"].map(String::from).to_vec();
                // Nothing set here yet: the list that applies now, as RingFrame said it.
                let mut list =
                    self.setting_now(&list_key).as_array().cloned().unwrap_or_else(|| {
                        let then = crate::daemon::Then::Rules;
                        self.links()
                            .find_map(|c| c.read.get(&then))
                            .and_then(|r| r["judges"]["deny"].as_array().cloned())
                            .unwrap_or_default()
                    });
                match (which, value) {
                    ("+", Some(v)) => list.push(v),
                    (n, None) => {
                        if let Ok(i) = n.parse::<usize>()
                            && i < list.len()
                        {
                            list.remove(i);
                        }
                    }
                    _ => {}
                }
                // Emptied, the list denies nothing: it stays, as written.
                (list_key, Some(Value::Array(list)))
            }
            // One rule of a step: its text, whether it is on, or none of it.
            ["steps", step, "rules", at] => {
                let set = self.steps().into_iter().find(|s| s.step.id() == step);
                let mut rules = set.map(|s| s.rules).unwrap_or_default();
                let at = at.parse().unwrap_or(rules.len());
                match (value, rules.get_mut(at)) {
                    (Some(Value::Bool(on)), Some(rule)) => rule.on = on,
                    (Some(Value::String(text)), Some(rule)) => rule.text = text,
                    (Some(Value::String(text)), None) => rules.push(Rule { text, on: true }),
                    (None, Some(_)) => _ = rules.remove(at),
                    _ => {}
                }
                let list = ["steps", step, "rules"].map(String::from).to_vec();
                (list, serde_json::to_value(rules).ok())
            }
            _ => (key.to_vec(), value),
        }
    }

    /// The steps as the machine last said them.
    pub(crate) fn steps(&self) -> Vec<weft_core::steps::Set> {
        let config = self.links().find_map(|c| c.config.as_ref());
        config.map(weft_core::steps::of_config).unwrap_or_default()
    }

    /// What a setting's field starts with: the setting as written, or a
    /// RingFrame rule's field as RingFrame merged it (a list with commas).
    pub(crate) fn field_now(&self, key: &[String]) -> String {
        let k: Vec<&str> = key.iter().map(String::as_str).collect();
        let v = match k[..] {
            // The name starts as what the machine is called now.
            ["name"] => serde_json::json!(self.machine_name()),
            // What it looks for starts empty; a key is never shown.
            ["voice", "find" | "key"] => serde_json::Value::Null,
            ["voice", of] => {
                let service = self.links().find_map(|c| Some(&c.voice.as_ref()?.service));
                serde_json::json!(service.map(|s| if of == "address" {
                    &s.address
                } else {
                    &s.model
                }))
            }
            ["accounts", app, id] => {
                let row = self.setup_view().and_then(|v| v.row(app)?.account(id));
                serde_json::json!(row.map(|a| &a.name))
            }
            // The days as they apply now, set or not.
            _ if let Some(of) = crate::sheets::days_of(key) => self
                .links()
                .find_map(|c| c.config.as_ref()?["effective"][of].as_u64())
                .map_or(serde_json::Value::Null, |d| serde_json::json!(d.to_string())),
            ["steps", step, part, of] => {
                let set = self.steps().into_iter().find(|s| s.step.id() == step);
                let said = set.and_then(|s| match part {
                    "rules" => Some(s.rules.get(of.parse::<usize>().ok()?)?.text.clone()),
                    _ => Some(s.commands.get(of)?.command.clone()),
                });
                serde_json::json!(said)
            }
            _ => self.setting_now(key),
        };
        match v {
            serde_json::Value::String(s) => s,
            serde_json::Value::Array(items) => {
                items.iter().filter_map(|i| i.as_str()).collect::<Vec<_>>().join(", ")
            }
            _ => String::new(),
        }
    }

    /// What an open settings page asks of the daemon: what judges must not do,
    /// as RingFrame says it.
    pub(crate) fn want_settings(&mut self) {
        use crate::action::SettingsTab;
        if self.places.page() != Some(&ActiveSheet::Settings { tab: SettingsTab::Eval }) {
            return;
        }
        let Some(c) = self.machine_link_mut() else { return };
        let then = Then::Rules;
        if !c.read.contains_key(&then) && !c.refused.contains_key(&then) {
            let _ = c.read("rules", "machine", None, then);
        }
    }

    /// A setting of the machine's, as the daemon last said it; null when it
    /// says nothing.
    pub(crate) fn setting_now(&self, key: &[String]) -> serde_json::Value {
        let config = self.links().find_map(|c| c.config.as_ref());
        let mut v = config.map_or(&serde_json::Value::Null, |c| &c["machine"]);
        for k in key {
            v = &v[k.as_str()];
        }
        v.clone()
    }

    /// The setting field, while one is being typed.
    pub fn setting_field_mut(&mut self) -> Option<&mut TextField> {
        self.settings.editing.is_some().then_some(&mut self.settings.field)
    }

    /// What is installed, as the daemon last said: through a project, or
    /// through Weft's own link when none is open.
    pub fn setup_view(&self) -> Option<&weft_core::onboarding::View> {
        self.setup_link()?.setup.as_ref()
    }

    /// The link whose setup view is the one shown: a project's, or Weft's own.
    pub(super) fn setup_link(&self) -> Option<&ProjectClient> {
        self.store
            .clients
            .iter()
            .find(|c| c.setup.is_some())
            .or_else(|| self.store.own_link.as_ref().filter(|c| c.setup.is_some()))
    }

    /// Why a new agent of this harness is not offered, as a words key: what
    /// the setup view says of it, or that it is still being asked while the
    /// view has not come.
    pub fn not_ready(&self, harness: &str) -> Option<&'static str> {
        match self.setup_link() {
            Some(c) => c.not_ready(harness),
            None => Some("settings.apps.checking"),
        }
    }

    /// The one link a setup act goes through: what an app has is the
    /// machine's, and the daemon tells every project what it did. The link
    /// whose view is shown, else the first project connected, else Weft's own.
    pub(crate) fn setup_link_mut(&mut self) -> Option<&mut ProjectClient> {
        let shown = self.store.clients.iter().position(|c| c.is_connected() && c.setup.is_some());
        let first = self.store.clients.iter().position(ProjectClient::is_connected);
        match shown.or(first) {
            Some(i) => self.store.clients.get_mut(i),
            None => self.store.own_link.as_mut(),
        }
    }
}
