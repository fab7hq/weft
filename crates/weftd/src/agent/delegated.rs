//! The subagents a tool of the app starts, where its protocol says no more of
//! one than the call. Its hooks say which subagent is which call's and how
//! each ended.

use serde_json::Value;

use weft_core::headless::Delegates as How;
use weft_core::signal::Sent;

use super::{Event, How as Ended, Kind, Running, text};

pub(super) struct Delegated {
    how: Option<How>,
    all: Vec<One>,
}

struct One {
    /// Under the id of the call that started it.
    is: Running,
    /// What names the subagent's own id, once that is certain.
    named: Option<String>,
    over: bool,
}

impl One {
    fn is(&self, child: &str) -> bool {
        self.named.as_ref().is_some_and(|n| n.contains(child))
    }

    fn ends(&mut self, how: Option<Ended>) -> Option<Event> {
        (!std::mem::replace(&mut self.over, true)).then(|| Event::Over(self.is.id.clone(), how))
    }
}

impl Delegated {
    pub(super) fn new(how: Option<How>) -> Self {
        Delegated { how, all: Vec::new() }
    }

    /// A call of this tool, when it is the one that starts them.
    pub(super) fn called(&mut self, tool: &str, call: &Value, now: i64) -> Vec<Event> {
        let Some(how) = self.how.as_ref().filter(|h| h.tool == tool) else { return Vec::new() };
        let (id, input) = (text(&call["toolCallId"]), &call["rawInput"]);
        let asked = Event::task(&id, text(&input[&how.task]));
        let is = Running::new(id, Kind::Agent, text(&input[&how.name]), now);
        self.all.push(One { is: is.clone(), named: None, over: false });
        vec![Event::Began(is), asked]
    }

    /// The call that started this subagent stands for it. Where no hook said
    /// which, it does once only one can have.
    pub(super) fn known(&mut self, child: String) -> String {
        if let Some(one) = self.all.iter().find(|o| o.is(&child)) {
            return one.is.id.clone();
        }
        let mut open = self.all.iter_mut().filter(|o| o.named.is_none() && !o.over);
        let (Some(one), None) = (open.next(), open.next()) else { return child };
        one.named = Some(child);
        one.is.id.clone()
    }

    pub(super) fn any(&self) -> bool {
        self.all.iter().any(|o| !o.over)
    }

    /// They are done with the turn: how each ended that no hook told of is not
    /// said.
    pub(super) fn turn_over(&mut self) -> Vec<Event> {
        self.all.iter_mut().filter_map(|o| o.ends(None)).collect()
    }

    /// A hook of the lead's about one of them, or of its own.
    pub(super) fn hooked(&mut self, sent: &Sent) -> Option<Event> {
        let child = sent.child.as_deref().filter(|c| !c.is_empty())?;
        if sent.started {
            let one = self.all.iter_mut().find(|o| Some(&o.is.id) == sent.call.as_ref())?;
            one.named = Some(child.into());
            return None;
        }
        let one = self.all.iter_mut().find(|o| o.is(child))?;
        match sent.forward.as_deref()? {
            // It goes on once what it waits for is done.
            "native_report" if sent.idle == Some(false) => None,
            "native_report" if sent.outcome.as_deref() == Some("failed") => {
                one.ends(Some(Ended::Failed))
            }
            "native_report" => one.ends(Some(Ended::Finished)),
            "native_stop" => one.ends(Some(Ended::Stopped)),
            "native_follow" if one.over => {
                one.over = false;
                Some(Event::Began(one.is.clone()))
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn two() -> Delegated {
        let how = json!({"tool": "start", "name": "Role", "task": "Prompt"});
        let mut d = Delegated::new(serde_json::from_value(how).unwrap());
        for (id, role) in [("call-1", "First"), ("call-2", "Second")] {
            let call = json!({"toolCallId": id, "rawInput": {"Role": role, "Prompt": "Go."}});
            assert_eq!(d.called("start", &call, 0).len(), 2);
        }
        d
    }

    fn starts(call: &str, child: &str) -> Sent {
        let child = Some(format!("Created: {{\"id\": \"{child}\"}}"));
        Sent { started: true, call: Some(call.into()), child, ..Sent::default() }
    }

    fn says(forward: &str, child: &str) -> Sent {
        Sent { forward: Some(forward.into()), child: Some(child.into()), ..Sent::default() }
    }

    #[test]
    fn each_of_several_is_known_by_the_hook_of_its_call() {
        let mut d = two();
        assert_eq!(d.known("bbb".into()), "bbb", "nothing says which");
        assert_eq!(d.hooked(&starts("call-2", "bbb")), None);
        assert_eq!(d.hooked(&starts("call-1", "aaa")), None);
        assert_eq!(d.hooked(&starts("call-9", "ccc")), None);
        assert_eq!(
            (d.known("aaa".into()), d.known("bbb".into())),
            ("call-1".into(), "call-2".into())
        );
    }

    #[test]
    fn each_ends_once_and_as_its_hook_says() {
        let mut d = two();
        d.hooked(&starts("call-1", "aaa"));
        d.hooked(&starts("call-2", "bbb"));
        let waits = Sent { idle: Some(false), ..says("native_report", "aaa") };
        assert_eq!(d.hooked(&waits), None, "it goes on");
        let failed = Sent { outcome: Some("failed".into()), ..says("native_report", "bbb") };
        assert_eq!(d.hooked(&failed), Some(Event::Over("call-2".into(), Some(Ended::Failed))));
        assert!(d.any());
        let done = says("native_report", "aaa");
        assert_eq!(d.hooked(&done), Some(Event::Over("call-1".into(), Some(Ended::Finished))));
        assert_eq!((d.hooked(&done), d.any(), d.turn_over()), (None, false, vec![]));
        // Its lead writes to it again, then stops it.
        assert!(matches!(d.hooked(&says("native_follow", "aaa")), Some(Event::Began(_))));
        let stopped = Event::Over("call-1".into(), Some(Ended::Stopped));
        assert_eq!(d.hooked(&says("native_stop", "aaa")), Some(stopped));
    }

    #[test]
    fn one_whose_end_no_hook_told_ends_with_the_turn() {
        let mut d = two();
        assert_eq!(d.turn_over().len(), 2);
        assert_eq!(d.turn_over(), []);
    }
}
