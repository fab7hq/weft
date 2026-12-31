//! Which notifications go out, and to whom.

use super::*;

impl Remote {
    /// Send what is due (remote.md §10): to every device with pushes on.
    pub(super) fn push_due(&mut self) {
        let away = self.away();
        let in_front: HashSet<String> = self
            .conns
            .values()
            .filter_map(|c| match &c.seen {
                Some((true, Some(agent))) => Some(agent.clone()),
                _ => None,
            })
            .collect();
        let count = self.rules.count();
        for agent in self.rules.due(away, &in_front) {
            let Some((at, pane)) = self.find(&agent) else { continue };
            let Some(open) = self.projects[at].as_ref() else { continue };
            let (_, title) = open.agents.harness(pane).unwrap_or_default();
            let payload = crate::push::payload(&agent, title, &open.agents.name, count);
            self.push_to_devices(&agent, &payload);
        }
        self.push_finished(away, count);
        self.push_weaves(away, count);
    }

    /// Each weave's staged step and ready item, once: pushed while the person
    /// is away, and let go while they are here.
    pub(super) fn push_weaves(&mut self, away: bool, count: usize) {
        let due: Vec<(String, Value)> = self
            .projects
            .iter_mut()
            .flatten()
            .flat_map(|open| open.agents.weave_pushes(count))
            .collect();
        if away {
            for (tag, payload) in due {
                self.push_to_devices(&tag, &payload);
            }
        }
    }

    /// Each Eval that closed since, once: pushed while the person is away,
    /// and let go while they are here.
    pub(super) fn push_finished(&mut self, away: bool, count: usize) {
        let mut due = Vec::new();
        for open in self.projects.iter_mut().flatten() {
            for done in open.agents.finished() {
                due.push((
                    done.eval.clone(),
                    crate::push::eval_payload(&done, &open.agents.name, count),
                ));
            }
        }
        if away {
            for (eval, payload) in due {
                self.push_to_devices(&eval, &payload);
            }
        }
    }

    /// One push to every device with pushes on.
    pub(super) fn push_to_devices(&self, topic: &str, payload: &Value) {
        for d in self.devices.list.iter() {
            if let Some(subscription) = &d.push {
                let _ = self.pusher.send(crate::push::Job {
                    device: d.id.clone(),
                    subscription: subscription.clone(),
                    topic: topic.to_string(),
                    payload: payload.clone(),
                });
            }
        }
    }

    /// Nobody has typed on the Mac for a while (remote.md §9, §10).
    pub(super) fn away(&self) -> bool {
        self.last_presence.is_none_or(|t| t.elapsed() >= crate::push::AWAY)
    }
}
