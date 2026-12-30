//! What Weft hands an agent on the person's yes, or on a team's behalf: into
//! the agent's queue, proven by what the agent reports it received.

use super::*;

/// Whether the prompt an agent's hook gave holds the words of this send
/// whole, its command aside: an app may report a command's words without
/// it, and wrap a long paste in marks of its own.
pub(super) fn received_whole(sent: &weft_core::signal::Sent, typed: &[u8]) -> bool {
    let typed = String::from_utf8_lossy(typed);
    let command = weft_core::inject::leading_command(typed.as_bytes()).unwrap_or_default();
    let words = typed.trim().strip_prefix(&command).unwrap_or(&typed).trim();
    let said = sent.prompt.iter().chain(sent.also.iter().map(|r| &r.text));
    said.into_iter().any(|p| p.contains(words))
}

impl Session {
    /// Hand a send to its agent: its queue takes it whatever the agent is at.
    pub(super) fn send_waiting(&mut self, project: usize, w: Waiting) {
        let text = String::from_utf8_lossy(&w.payload).into_owned();
        if let Err(e) = self.send_to(project, w.pane, (w.id.clone(), text.into()), true) {
            let why = format!("not sent, as it cannot be kept: {e}");
            eprintln!("weft: a message to an agent is {why}");
            self.weave_step_received(project, &w.id, Err(why));
        }
    }

    /// A harness's title as people read it, or its name when no harness file
    /// has it.
    pub(super) fn harness_title(&self, at: usize, name: &str) -> String {
        self.projects[at].known.harnesses.find(name).map_or(name, |h| h.title.as_str()).to_string()
    }

    /// Put a built prompt in front of everyone watching, and answer with its id.
    pub(super) fn stage(&mut self, at: usize, pane: u32, built: crate::acts::Built) -> Answer {
        let id = format!("pnd_{}", self.next_pending);
        self.next_pending += 1;
        let (what, why) = (built.asking.what, built.asking.why.join("\n"));
        let shown = if built.hidden { Vec::new() } else { built.payload.clone() };
        let message = Out::Pending {
            id: id.clone(),
            pane,
            what: what.clone(),
            why: why.clone(),
            payload: shown,
            go: built.go.clone(),
        };
        self.projects[at].waiting.push(Waiting {
            id: id.clone(),
            pane,
            what,
            why,
            payload: built.payload,
            stop: built.stop,
            go: built.go,
            hidden: built.hidden,
        });
        self.clients.broadcast(at, &message);
        Answer::Ok(serde_json::json!({"pending": id}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A send arrived when the words the agent's app reports hold it whole:
    /// with its command, without it, or inside a paste's marks.
    #[test]
    fn a_prompt_is_the_send_when_it_holds_its_words_whole() {
        let sent = |prompt: &str| weft_core::signal::Sent {
            prompt: Some(prompt.into()),
            ..Default::default()
        };
        let words = b"/goal Fix it.\n\nHand back: OK\n";
        assert!(received_whole(&sent("/goal Fix it.\n\nHand back: OK"), words));
        assert!(received_whole(&sent("Fix it.\n\nHand back: OK"), words));
        assert!(received_whole(&sent("<pasted>\nFix it.\n\nHand back: OK\n</pasted>"), words));
        assert!(!received_whole(&sent("Fix it."), words), "cut short");
        assert!(!received_whole(&sent("trust"), words));
        assert!(!received_whole(&weft_core::signal::Sent::default(), words));
    }
}
