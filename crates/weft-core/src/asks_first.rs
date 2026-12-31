//! The acts that ask the person first, once for both apps: each one's
//! question, what it does, the word on its yes, and what it costs. An act that
//! is not here is done at its press. `asks_first.json`, copied into the web
//! app, is this table.

use serde::Serialize;

use crate::words::{fill, word};

/// What a yes costs, as its button is coloured.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Cost {
    Go,
    /// It stops or closes something that can be had again.
    Warn,
    /// It cannot be undone.
    Danger,
}

/// An act that asks first; its words are keys of the words table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct AskFirst {
    #[serde(skip)]
    pub act: &'static str,
    pub question: &'static str,
    pub what: &'static str,
    pub yes: &'static str,
    pub cost: Cost,
}

const fn ask(
    act: &'static str,
    question: &'static str,
    what: &'static str,
    yes: &'static str,
    cost: Cost,
) -> AskFirst {
    AskFirst { act, question, what, yes, cost }
}

#[rustfmt::skip]
pub const ASKS_FIRST: &[AskFirst] = &[
    ask("delete_team", "confirm.delete_team", "confirm.delete_team_what", "act.remove", Cost::Danger),
    ask("delete_draft", "confirm.delete_draft", "confirm.delete_draft_what", "act.remove", Cost::Danger),
    ask("drop_step", "confirm.drop_step", "confirm.drop_step_what", "act.drop", Cost::Danger),
    ask("drop_change", "confirm.drop_change", "confirm.drop_change_what", "act.drop", Cost::Danger),
    ask("delete_message", "confirm.delete_message", "confirm.delete_message_what", "act.delete", Cost::Danger),
    ask("end_agent", "desktop.end.title", "desktop.end.what", "desktop.end.yes", Cost::Warn),
    ask("close_project", "desktop.close.ask", "desktop.close.what", "desktop.close.yes", Cost::Go),
    ask("close_running_project", "desktop.close.ask", "desktop.close.stops", "desktop.close.stop_yes", Cost::Danger),
    ask("remove_account", "accounts.remove_ask", "accounts.remove_what", "accounts.remove_act", Cost::Go),
    ask("remove_device", "desktop.remote.remove_sure", "desktop.remote.remove_what", "act.remove", Cost::Danger),
    ask("remove_machine", "web.machines.remove_sure", "web.machines.remove_what", "act.proceed", Cost::Warn),
    ask("sign_out", "web.settings.sign_out_ask", "web.settings.sign_out_what", "act.proceed", Cost::Go),
    ask("sign_out_everywhere", "web.settings.everywhere_ask", "web.settings.everywhere_what", "act.proceed", Cost::Go),
    ask("forget_device", "web.settings.forget_ask", "web.settings.forget_what", "act.proceed", Cost::Warn),
    ask("delete_account", "web.settings.delete_ask", "web.settings.delete_what", "act.proceed", Cost::Danger),
];

impl AskFirst {
    /// Its question, with what it is about.
    pub fn question(&self, about: &[(&str, &str)]) -> String {
        fill(self.question, about)
    }

    /// What it does.
    pub fn what(&self, about: &[(&str, &str)]) -> String {
        fill(self.what, about)
    }

    /// The word on its yes.
    pub fn yes(&self) -> &'static str {
        word(self.yes)
    }
}

/// How `act` asks first. An act that is not in the table is a mistake of the
/// app that asks for it.
#[track_caller]
pub fn asks_first(act: &str) -> &'static AskFirst {
    ASKS_FIRST.iter().find(|a| a.act == act).unwrap_or_else(|| panic!("{act} does not ask first"))
}

/// The table as `asks_first.json`: one object, act to how it asks.
pub fn json() -> String {
    let map: std::collections::BTreeMap<_, _> = ASKS_FIRST.iter().map(|a| (a.act, a)).collect();
    serde_json::to_string_pretty(&map).unwrap_or_default() + "\n"
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::words::WORDS;

    #[test]
    fn each_act_is_held_once_with_words_of_the_table() {
        for (i, a) in ASKS_FIRST.iter().enumerate() {
            assert!(ASKS_FIRST[..i].iter().all(|b| b.act != a.act), "{} twice", a.act);
            for key in [a.question, a.what, a.yes] {
                assert!(WORDS.iter().any(|(k, _)| *k == key), "{}: no word {key}", a.act);
            }
        }
    }
}
