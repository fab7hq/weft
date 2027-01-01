//! What a session needs of the person, one thing at a time, and how it is
//! answered: choose or write, then Proceed. It stays until it is answered.

use weft_core::session::{Ask, Runs, Session, What};
use weft_core::words::{fill, word};
use weft_proto::SessionVerb;

use crate::text_field::{Shape, TextField};

/// What stops the session until the person acts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Need {
    Trust,
    SignedOut,
    Hooks(usize),
    Servers(usize),
    Ask(u64),
}

pub fn need(s: &Session) -> Option<Need> {
    if !s.here() || matches!(s.runs, Runs::Opening | Runs::Terminal) {
        return None;
    }
    match s.runs {
        Runs::Untrusted => Some(Need::Trust),
        _ if s.signed_out => Some(Need::SignedOut),
        _ => {
            let ask = s.asks.first().map(|a| Need::Ask(a.id));
            let hooks = (s.hooks_to_review > 0).then_some(Need::Hooks(s.hooks_to_review));
            let servers = (s.servers_to_review > 0).then_some(Need::Servers(s.servers_to_review));
            ask.or(hooks).or(servers)
        }
    }
}

/// One thing to choose: its options, whether many may be picked, and what
/// its own field asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choose {
    pub text: Option<String>,
    /// Each option, and what the app says of it.
    pub options: Vec<(String, String)>,
    pub many: bool,
    pub own: String,
}

pub fn chooses(ask: &Ask, harness: &str) -> Vec<Choose> {
    match &ask.what {
        What::Plan { .. } => {
            let options = ["request.plan_yes", "request.plan_no"];
            let options = options.map(|o| (word(o).to_string(), String::new())).into();
            let own = fill("request.plan_change", &[("harness", harness)]);
            vec![Choose { text: None, options, many: false, own }]
        }
        What::Permission { command, folder, also, for_session, .. } => {
            let more = folder.is_some() || !also.is_empty();
            let say = |key: &str| match command {
                Some(_) if more => word(&format!("{key}_all")).to_string(),
                Some(c) => fill(key, &[("command", c)]),
                None => word("request.once_tool").to_string(),
            };
            let mut options = vec![say("request.once")];
            if command.is_some() && *for_session {
                options.push(say("request.session"));
            }
            options.push(word("request.deny").to_string());
            let options = options.into_iter().map(|o| (o, String::new())).collect();
            let own = fill("request.instead", &[("harness", harness)]);
            vec![Choose { text: None, options, many: false, own }]
        }
        What::Questions { questions } => questions
            .iter()
            .map(|q| Choose {
                text: (questions.len() > 1).then(|| q.text.clone()),
                options: q.options.iter().map(|o| (o.label.clone(), o.about.clone())).collect(),
                many: q.many,
                own: word("request.own").to_string(),
            })
            .collect(),
    }
}

/// What the person has chosen of a request so far.
#[derive(Debug, Clone)]
pub struct Answering {
    pub need: Need,
    /// Of each thing to choose, the options picked and the words written.
    pub picked: Vec<Vec<usize>>,
    pub own: Vec<TextField>,
    /// The answer is on its way: it shows again if that could not be taken.
    pub sent: bool,
}

impl Answering {
    pub fn of(s: &Session) -> Option<Self> {
        let need = need(s)?;
        let parts = match s.asks.first() {
            Some(ask) if need == Need::Ask(ask.id) => chooses(ask, &s.harness).len(),
            _ => 0,
        };
        let own = (0..parts).map(|_| TextField::new(Shape::Area)).collect();
        Some(Self { need, picked: vec![Vec::new(); parts], own, sent: false })
    }

    pub fn choose(&mut self, part: usize, option: usize, many: bool) {
        let Some(picked) = self.picked.get_mut(part) else { return };
        match picked.iter().position(|p| *p == option) {
            Some(at) if many => _ = picked.remove(at),
            Some(_) => {}
            None if many => picked.push(option),
            None => *picked = vec![option],
        }
    }

    /// Words written stand in place of the option picked.
    pub fn wrote(&mut self, part: usize, many: bool) {
        if !many && self.own.get(part).is_some_and(|f| !f.text().trim().is_empty()) {
            self.picked[part].clear();
        }
    }

    /// What Proceed sends: the answer, then words for the agent of their
    /// own. None until every part is chosen.
    pub fn answer(&self, s: &Session) -> Option<(SessionVerb, Option<String>)> {
        let ask = s.asks.iter().find(|a| self.need == Need::Ask(a.id))?;
        let parts = chooses(ask, &s.harness);
        let words =
            |at: usize| Some(self.own.get(at)?.text().trim().to_string()).filter(|w| !w.is_empty());
        if !matches!(ask.what, What::Questions { .. }) {
            let last = parts[0].options.len() - 1;
            let picked = self.picked[0].first().copied();
            let words = words(0).filter(|_| picked.is_none_or(|p| p == last));
            if picked.is_none() && words.is_none() {
                return None;
            }
            let allow = picked.is_some_and(|p| p < last);
            let for_session = allow && picked == Some(1);
            let verb = SessionVerb::Answer { ask: ask.id, allow, for_session, picked: Vec::new() };
            return Some((verb, words));
        }
        let picked = parts.iter().enumerate().map(|(at, part)| {
            let labels = self.picked[at].iter().map(|o| part.options[*o].0.clone());
            // One answer each, unless it takes many.
            let own = words(at).filter(|_| part.many || self.picked[at].is_empty());
            Some(labels.chain(own).collect::<Vec<_>>()).filter(|all| !all.is_empty())
        });
        let picked = picked.collect::<Option<Vec<_>>>()?;
        let verb = SessionVerb::Answer { ask: ask.id, allow: true, for_session: false, picked };
        Some((verb, None))
    }

    /// What the conversation keeps of a permission answered.
    pub fn kept(&self, s: &Session, verb: &SessionVerb, clock: &str) -> Option<String> {
        let SessionVerb::Answer { ask, allow, for_session, .. } = verb else { return None };
        let ask = s.asks.iter().find(|a| a.id == *ask)?;
        let (tool, command) = match &ask.what {
            What::Questions { .. } => return None,
            What::Plan { .. } => {
                let key = if *allow { "request.plan_approved" } else { "request.plan_not_yet" };
                return Some(fill(key, &[("at", clock)]));
            }
            What::Permission { tool, command, .. } => (tool, command),
        };
        let key = match (allow, for_session) {
            (true, true) => "request.allowed_session",
            (true, false) => "request.allowed_once",
            (false, _) => "request.denied",
        };
        let what = command.as_ref().unwrap_or(tool);
        Some(fill(key, &[("command", what), ("at", clock)]))
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn session(asks: serde_json::Value) -> Session {
        serde_json::from_value(json!({"runs": "headless", "harness": "claude", "turn": true,
            "asks": asks}))
        .unwrap()
    }

    fn command(for_session: bool) -> Session {
        session(json!([{"id": 4, "child": null, "tool": "Bash", "input": {},
            "command": "cargo build", "for_session": for_session}]))
    }

    fn yes(allow: bool, for_session: bool) -> SessionVerb {
        SessionVerb::Answer { ask: 4, allow, for_session, picked: Vec::new() }
    }

    #[test]
    fn a_command_is_allowed_once_for_the_session_or_denied() {
        let s = command(true);
        let mut a = Answering::of(&s).unwrap();
        assert_eq!(a.answer(&s), None, "nothing is sent until something is chosen");
        for (option, verb) in [(0, yes(true, false)), (1, yes(true, true)), (2, yes(false, false))]
        {
            a.choose(0, option, false);
            assert_eq!(a.answer(&s), Some((verb, None)));
        }
        // Where it may not be allowed for the session, the second option is no.
        let s = command(false);
        let mut a = Answering::of(&s).unwrap();
        a.choose(0, 1, false);
        assert_eq!(a.answer(&s), Some((yes(false, false), None)));
    }

    #[test]
    fn words_in_place_of_a_yes_deny_it_and_go_to_the_agent() {
        let s = command(true);
        let mut a = Answering::of(&s).unwrap();
        a.choose(0, 0, false);
        a.own[0].set_text("run the tests first");
        a.wrote(0, false);
        let words = Some("run the tests first".to_string());
        assert_eq!(a.answer(&s), Some((yes(false, false), words.clone())));
        a.choose(0, 2, false);
        assert_eq!(a.answer(&s), Some((yes(false, false), words)));
        a.choose(0, 0, false);
        assert_eq!(a.answer(&s), Some((yes(true, false), None)), "the last choice holds");
    }

    #[test]
    fn a_plan_is_approved_or_not_yet_or_told_what_to_change() {
        let s = session(json!([{"id": 4, "child": null, "plan": "# The plan"}]));
        assert_eq!(s.asks_for().as_deref(), Some("has a plan"));
        assert_eq!(s.question("Claude Code").as_deref(), Some("Has a plan"));
        assert_eq!(s.now("Claude Code"), None, "its card says it");
        let mut a = Answering::of(&s).unwrap();
        a.choose(0, 0, false);
        assert_eq!(a.answer(&s), Some((yes(true, false), None)));
        let kept = |a: &Answering| a.kept(&s, &a.answer(&s).unwrap().0, "11:31");
        assert_eq!(kept(&a).as_deref(), Some("You approved the plan, 11:31"));
        a.choose(0, 1, false);
        assert_eq!(a.answer(&s), Some((yes(false, false), None)));
        assert_eq!(kept(&a).as_deref(), Some("You said not yet to the plan, 11:31"));
        a.own[0].set_text("Keep the old timer");
        a.wrote(0, false);
        let words = Some("Keep the old timer".to_string());
        assert_eq!(a.answer(&s), Some((yes(false, false), words)));
    }

    #[test]
    fn each_question_takes_an_option_or_the_persons_own_words() {
        let s = session(json!([{"id": 9, "child": null, "questions": [
            {"text": "Which?", "many": false, "options": [{"label": "A", "about": ""},
                                                          {"label": "B", "about": ""}]},
            {"text": "What else?", "many": true, "options": [{"label": "C", "about": ""},
                                                             {"label": "D", "about": ""}]}]}]));
        let mut a = Answering::of(&s).unwrap();
        a.choose(0, 0, false);
        a.choose(0, 1, false);
        assert_eq!(a.answer(&s), None, "the second is not answered");
        a.choose(1, 1, true);
        a.choose(1, 0, true);
        a.choose(1, 1, true);
        a.own[1].set_text("E");
        a.wrote(1, true);
        let picked = vec![vec!["B".to_string()], vec!["C".to_string(), "E".to_string()]];
        let verb = SessionVerb::Answer { ask: 9, allow: true, for_session: false, picked };
        assert_eq!(a.answer(&s), Some((verb, None)));
    }

    #[test]
    fn the_first_thing_that_stops_it_is_asked_first() {
        let mut s = command(true);
        assert_eq!(need(&s), Some(Need::Ask(4)));
        // Put away, what its app asks in its terminal must not hide a request.
        (s.hooks_to_review, s.servers_to_review) = (2, 1);
        assert_eq!(need(&s), Some(Need::Ask(4)));
        s.asks.clear();
        assert_eq!(need(&s), Some(Need::Hooks(2)));
        s.hooks_to_review = 0;
        assert_eq!(need(&s), Some(Need::Servers(1)));
        s.signed_out = true;
        assert_eq!(need(&s), Some(Need::SignedOut));
        s.runs = Runs::Untrusted;
        assert_eq!(need(&s), Some(Need::Trust));
        // Its app asks for itself in its own terminal.
        s.runs = Runs::Terminal;
        assert_eq!(need(&s), None);
    }
}
