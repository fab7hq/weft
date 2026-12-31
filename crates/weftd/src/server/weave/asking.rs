//! A step the lead asks for: whether it can be asked, and whether it goes now,
//! waits for its turn or waits for the person.

use weft_core::weave::{Gate, Wait};

use super::*;

/// A step that can be asked: who takes it, on which item, and what holds it.
struct Asked {
    agent: String,
    worker: Option<u32>,
    item: Option<String>,
    gate: Gate,
    /// Why it is in the queue, where it is.
    holds: Waits,
    /// The steps it waits for.
    waits_for: Option<Vec<String>>,
    /// What the lead is told of one past the item's limit.
    refused: String,
}

/// Who takes a step the lead asks of `named`, on the item `after` or the one
/// the lead was woken for; or why it cannot be asked.
fn taker<'a>(
    work: &'a work::Work,
    team: &str,
    named: &str,
    (after, text): (Option<&str>, &str),
) -> Result<(&'a weft_core::weave::Agent, Option<u32>, Option<&'a Item>), Answer> {
    let Some((a, copy)) = work.folder.worker_named(named) else {
        let names: Vec<&str> = work.folder.takers().map(|a| a.name.as_str()).collect();
        let why = format!("no agent {named} in weave {team}: {}", names.join(", "));
        return Err(Answer::No("unknown_agent", why));
    };
    // The agent app would run it: how a step runs is its agent's file's to say.
    if let Some(command) = weft_core::inject::leading_command(text.as_bytes()) {
        let why = format!("a step says what to do: it cannot open with a command, {command}");
        return Err(Answer::No("opens_with_command", why));
    }
    let item = match after {
        Some(id) => Some(work.items.iter().find(|i| i.id == id).ok_or_else(|| unknown_item(id))?),
        None => None,
    };
    if item.is_some_and(|i| work.rests(&i.id)) {
        return Err(stopped_item(after.unwrap_or_default()));
    }
    // New work is what woke the lead, while no step of that is asked.
    let item = item.or_else(|| work.begun());
    let on = work.workers(item, &a.name);
    if copy.is_some() && !on.contains(&copy) {
        let on: Vec<String> = on.into_iter().map(|w| work::called(&a.name, w)).collect();
        let why = match on.is_empty() {
            true => format!("no {named} here: name the item it is on, --after <item>"),
            false => format!("no {named} on this item: it has {}", on.join(", ")),
        };
        return Err(Answer::No("unknown_agent", why));
    }
    Ok((a, copy.or_else(|| work.new_worker(item, &a.name)), item))
}

/// Why a Build of `plan` cannot be asked, if it cannot.
fn no_build(root: &Path, plan: &str, on_item: bool) -> Option<Answer> {
    if !on_item {
        let why = "a Build is a step on the item its plan is for: --after <item>";
        return Some(Answer::No("build_needs_item", why.into()));
    }
    let held = crate::ringframe::plans(root);
    (!held.iter().any(|p| p == plan)).then(|| {
        Answer::No(
            "unknown_plan",
            format!("no plan {plan}: the plans held are {}", held.join(", ")),
        )
    })
}

/// Look at a step the lead asks, or say why it cannot be asked.
fn asked(
    (root, running): (&Path, &Running),
    named: &str,
    after: Option<&str>,
    (text, build): (&str, Option<&str>),
) -> Result<Asked, Answer> {
    let work = &running.work;
    let (a, worker, item) = taker(work, running.team(), named, (after, text))?;
    if let Some(no) = build.and_then(|plan| no_build(root, plan, item.is_some())) {
        return Err(no);
    }
    // The team's steps: a step waits for those it comes after.
    let wait = work.after_steps(item, &a.name);
    if let Wait::Never(missing) = &wait {
        let missing = missing.join(" and ");
        let why = format!(
            "{} comes after {missing}, never asked on this item: ask {missing} first, \
             or decide otherwise",
            a.name
        );
        return Err(Answer::No("not_after", why));
    }
    let at_work = work.native_at_work(&a.name);
    let gate = match wait {
        _ if running.held || running.stopping || at_work => Gate::Queued,
        Wait::Held(_) => Gate::Queued,
        _ => {
            let steps = work.steps_so_far(item);
            let gate = weft_core::weave::gate(&work.folder.team, a, steps, work.working());
            let lost = || item.is_some_and(|i| !work.lost_before(i, &a.name).is_empty());
            match gate {
                Gate::Refused(_) => gate,
                _ if lost() => Gate::Staged(Waits::Lost),
                _ => gate,
            }
        }
    };
    let waits_for = match wait {
        Wait::Held(names) => Some(names),
        _ => None,
    };
    let holds = match (running.held, running.stopping, waits_for.is_some()) {
        (true, ..) => Waits::Held,
        (_, true, _) => Waits::Stopping,
        (.., true) => Waits::After,
        _ if at_work => Waits::AtWork,
        _ => Waits::AgentsAtOnce,
    };
    Ok(Asked {
        agent: a.name.clone(),
        worker,
        gate,
        holds,
        waits_for,
        refused: item.map(|i| work.over_limit(i)).unwrap_or_default(),
        item: item.map(|i| i.id.clone()),
    })
}

impl Session {
    /// A new work item, or the next step `after` one: the lead's words for
    /// `agent`, compiled by RingFrame as the lead's Ask, following the item's
    /// latest step. It is typed, once it may be, into the item's live pane of
    /// that agent, or a new one that is also given the item's earlier
    /// reports. Answered once RingFrame has recorded it. With `build`, it is
    /// the goal that builds a plan the project holds; an item past its limit
    /// is refused to the lead, which decides what next.
    pub(super) fn ask_agent(
        &mut self,
        by: (u64, u64),
        (at, weave): (usize, usize),
        agent: &str,
        (from, after): (Option<String>, Option<String>),
        (text, build): (String, Option<String>),
    ) -> Answer {
        let p = &self.projects[at];
        let running = &p.teams.on[weave];
        let words = (text.as_str(), build.as_deref());
        let asked = match asked((&p.root, running), agent, after.as_deref(), words) {
            Ok(asked) => asked,
            Err(no) => return no,
        };
        let trial = running.trial;
        let Asked { agent, worker, item, gate, holds, waits_for, refused } = asked;
        let who = work::called(&agent, worker);
        if matches!(gate, Gate::Refused(_)) {
            let p = &mut self.projects[at];
            let running = &mut p.teams.on[weave];
            running.work.cancel(item.as_deref(), &who, NotAsked::OverLimit);
            keep(&p.root, running);
            return Answer::No("over_limit", refused);
        }
        self.keep_the_persons(at, weave);
        let said = self.projects[at].teams.on[weave].work.asks(now_ms());
        let by_whom = match gate {
            Gate::Sent => Some(By::Lead(now_ms())),
            // In a test round, the person said yes to the round with Test.
            Gate::Staged(_) if trial => Some(By::Trial),
            _ => None,
        };
        if let Some(by_whom) = by_whom {
            let words = (text, build, said);
            return self.send_step(by, (at, weave), &who, (from, item), words, by_whom);
        }
        let held = Staged {
            id: String::new(),
            at: now_ms(),
            agent,
            worker,
            item,
            from,
            text,
            build,
            why: holds,
            edited: false,
            read: false,
            woke: None,
            said,
        };
        match gate {
            Gate::Staged(why) => self.stage_step(at, weave, Staged { why, ..held }),
            _ => self.queue_step((at, weave), held, waits_for),
        }
    }

    /// Keep a step in the queue: it starts once what holds it is over.
    fn queue_step(
        &mut self,
        (at, weave): (usize, usize),
        mut held: Staged,
        waits_for: Option<Vec<String>>,
    ) -> Answer {
        let p = &mut self.projects[at];
        let running = &mut p.teams.on[weave];
        running.next_staged += 1;
        held.id = format!("{}/q-{}", running.name, running.next_staged);
        let answer = serde_json::json!({"item": held.item, "step": null, "agent": held.who(),
                                        "id": held.id, "state": "queued", "why": held.why,
                                        "waits_for": waits_for});
        running.work.queued.push(held);
        keep(&p.root, running);
        Answer::Ok(answer)
    }
}
