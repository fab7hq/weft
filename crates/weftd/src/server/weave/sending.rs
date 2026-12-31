//! A step on its way: the pane that takes it, its words, and its place on its
//! item.

use super::*;

/// Who takes a step, where, and how it runs.
struct Taker {
    a: weft_core::weave::Agent,
    worker: Option<u32>,
    /// The agent as the item calls it, with its number where it has copies.
    who: String,
    /// The pane it is in now.
    live: Option<u32>,
    /// The session it had, closed since.
    session: Option<String>,
    route: Route,
}

impl Taker {
    /// It runs inside its lead, which spawns it.
    fn native(&self) -> bool {
        self.a.execution.native
    }

    /// It has nothing of the item yet.
    fn fresh(&self) -> bool {
        self.live.is_none() && self.session.is_none()
    }
}

/// What an item keeps of a step sent on it.
struct Sent {
    from: Option<String>,
    /// What the step says, where it says what the item is about.
    said: Option<String>,
    /// What the person changed of it.
    by_person: Option<String>,
    /// All the person said for the item.
    asked: Vec<work::Said>,
}

impl Session {
    /// Send a step to an agent, as [`Self::ask_agent`] says, as `by` sent it:
    /// kept with its item before it goes.
    pub(in crate::server) fn send_step(
        &mut self,
        (client, _): (u64, u64),
        (at, weave): (usize, usize),
        agent: &str,
        (from, after): (Option<String>, Option<String>),
        (text, build, said): (String, Option<String>, Vec<work::Said>),
        by: By,
    ) -> Answer {
        let to = match self.step_taker((at, weave), agent, after.as_deref(), build.is_some()) {
            Ok(to) => to,
            Err(no) => return no,
        };
        let running = &self.projects[at].teams.on[weave];
        let of = after.as_ref().and_then(|id| running.work.items.iter().find(|i| i.id == *id));
        let mut persons = of.map(|i| i.asked.clone()).unwrap_or_default();
        persons.extend(said.iter().filter(|s| !of.is_some_and(|i| i.has(s))).cloned());
        let words = self.words_of_step((at, weave), &to, of, &persons, (&text, build.as_deref()));
        let (Some(id), Some(item)) = (new_id(), after.clone().or_else(new_id)) else {
            return Answer::No("not_started", "the system gave no randomness for an id".into());
        };
        // A plan step's plans, as they were before it is sent.
        let root = &self.projects[at].root;
        let plans = (to.route == Route::Plan).then(|| crate::ringframe::plans(root));
        let Some(pane) = self.pane_of_step(at, &to) else {
            let why = format!("Weft could not start {}", to.a.execution.harness);
            return Answer::No("not_started", why);
        };
        self.own_of_step((at, weave), &to.a, &item, (&text, build.is_some()), &by);
        // A native agent is the lead's to spawn. Its step's words are kept in
        // a file the spawn names: they may be longer than its app lets a
        // command answer, and a spawn cut short starts nothing.
        let p = &mut self.projects[at];
        let running = &mut p.teams.on[weave];
        let spawn = to.native().then(|| {
            let file = step_file(&p.root, &running.name, &id);
            crate::kept::write_or_say(&file, words.clone());
            (spawn_line(&id, &file), file)
        });
        let who = &to.who;
        let mut send = typed_into(pane, running.team(), &words);
        (send.id, send.what) = (id.clone(), format!("weave {}: {who}", running.team()));
        persons.iter_mut().filter(|s| !s.to.contains(who)).for_each(|s| s.to.push(who.clone()));
        let lead_asked = matches!(by, By::Lead(_) | By::Trial) && client != NOBODY.0;
        let mut step = new_step(&id, &to, pane, &text);
        (step.plans, step.typed, step.known) = (plans, Some(send.payload.clone()), lead_asked);
        let says_it = matches!(by, By::Lead(_) | By::Person(..) | By::Trial);
        let by_person = match by {
            By::Person(changed, _) => changed,
            _ => None,
        };
        let said = says_it.then(|| said_of(&text));
        put_on(running, &item, step, Sent { from, said, by_person, asked: persons });
        // Kept before it goes: whatever ends Weft now, its step is on record.
        keep(&p.root, running);
        let Some((line, file)) = spawn else {
            self.send_waiting(at, send);
            return Answer::Ok(
                serde_json::json!({"item": item, "step": id, "agent": who, "state": "sent"}),
            );
        };
        // A native step sent on another's call (the person's Send, a queued
        // step starting) is still the lead's to spawn: it is told the line.
        if !lead_asked {
            let said = format!("step {id} to {who} is sent: spawn it with: {line}");
            tell(&p.root, running, serde_json::Value::Null, item.clone(), said);
            keep(&p.root, running);
            self.deliver(at, weave);
        }
        Answer::Ok(serde_json::json!({"item": item, "step": id, "state": "spawn",
            "agent": who, "prompt": line, "file": file}))
    }

    /// Who takes a step asked of `agent`, or why no one can.
    fn step_taker(
        &self,
        (at, weave): (usize, usize),
        agent: &str,
        after: Option<&str>,
        build: bool,
    ) -> Result<Taker, Answer> {
        let running = &self.projects[at].teams.on[weave];
        let Some((a, copy)) = running.work.folder.worker_named(agent) else {
            let why = format!("no agent {agent} in weave {}", running.team());
            return Err(Answer::No("unknown_agent", why));
        };
        let item = after.and_then(|id| running.work.items.iter().find(|i| i.id == id));
        let native = a.execution.native;
        let worker = copy.or_else(|| running.work.new_worker(item, &a.name));
        let who = work::called(&a.name, worker);
        let live = item.filter(|_| !native).and_then(|i| self.live_pane(at, i, &who));
        let session = match live {
            None if !native => closed_session(&running.closed_idle, item, &who),
            _ => None,
        };
        let route = match build {
            _ if native => Route::Direct,
            true => Route::Goal,
            false => a.execution.route.unwrap_or(Route::Direct),
        };
        // A team's goal step reports at its goal's end, which only some
        // harnesses can tell.
        let harness = self.projects[at].known.harnesses.find(&a.execution.harness);
        let tells_goal =
            harness.and_then(|h| h.signal.as_ref()).is_some_and(|s| s.goal_going.is_some());
        if route == Route::Goal && !tells_goal || native && build {
            let why = format!(
                "{} cannot tell when a goal is over: ask {who} a step that is not a goal",
                a.execution.harness
            );
            return Err(Answer::No("goal_unsupported", why));
        }
        let session = session.map(|(_, _, session)| session.clone());
        Ok(Taker { a: a.clone(), worker, who, live, session, route })
    }

    /// The words a step is sent as: the lead's, with what the person said that
    /// this agent does not have yet; all of it, and the item's earlier reports,
    /// in a session of its own.
    fn words_of_step(
        &self,
        (at, weave): (usize, usize),
        to: &Taker,
        item: Option<&Item>,
        persons: &[work::Said],
        (text, build): (&str, Option<&str>),
    ) -> String {
        let p = &self.projects[at];
        let (root, running) = (&p.root, &p.teams.on[weave]);
        let earlier = match item.filter(|_| to.fresh()) {
            Some(item) => {
                // A native agent runs where its lead does.
                let runs_in = match to.native() {
                    true => running.work.folder.lead().map(|l| work_folder(root, l)),
                    false => Some(work_folder(root, &to.a)),
                };
                let at_home = runs_in.is_none_or(|f| same_folder(&f, root));
                earlier_reports(root, running, item, at_home)
            }
            None => String::new(),
        };
        let new = persons.iter().filter(|s| to.fresh() || !s.to.contains(&to.who));
        let new: Vec<&str> = new.map(|s| s.text.as_str()).collect();
        // An app may limit how long a goal is: there the words are in a file,
        // where the agent can read it.
        let kept = (to.route == Route::Goal && same_folder(&work_folder(root, &to.a), root))
            .then(|| persons_file(root, &running.name))
            .flatten();
        let told = format!("{text}{}", persons_words(&new, kept.as_deref()));
        let skills = p.known.harnesses.find(&to.a.execution.harness);
        let invoke = skills.and_then(|h| h.skills.as_ref().map(|s| s.invoke.clone()));
        let need = need_of(&running.work.folder);
        let new_pane = to.fresh().then_some(earlier.as_str());
        let words = step_words(&to.a, (need, new_pane), &told, invoke);
        let words = match build.filter(|plan| !words.contains(plan)) {
            Some(plan) => format!("{words}\nPlan: {plan}"),
            None => words,
        };
        sent_as(to.route, words)
    }

    /// The pane a step goes to: the one its agent is in, or a new one.
    fn pane_of_step(&mut self, at: usize, to: &Taker) -> Option<u32> {
        if to.native() {
            return Some(NATIVE);
        }
        to.live.or_else(|| {
            let folder = work_folder(&self.projects[at].root, &to.a);
            self.start_member(at, &to.a, to.session.clone(), &folder)
        })
    }

    /// Say in the project's own record who asked what of the item.
    fn own_of_step(
        &mut self,
        (at, weave): (usize, usize),
        a: &weft_core::weave::Agent,
        item: &str,
        (text, build): (&str, bool),
        by: &By,
    ) {
        // A lead's step is a plan; a trigger's words, or the person's own, are
        // what the item is for.
        let (says, asked) = match by {
            By::Person(Some(_), _) | By::Trial => ("person", true),
            By::Trigger => ("team", !build),
            // Outside text is never what was asked.
            By::Watch => ("team", false),
            By::Lead(_) | By::Person(None, _) => ("lead", false),
        };
        let led = match by {
            By::Lead(when) | By::Person(_, when) => Some(*when),
            _ => None,
        };
        let p = &self.projects[at];
        let running = &p.teams.on[weave];
        let folder = &running.work.folder;
        let harness = folder.lead().unwrap_or(a).execution.harness.clone();
        let team = (work_folder(&p.root, a), harness, folder.team.body.clone());
        let led = running.lead.zip(led);
        self.own_step(at, item, team, (led, Says { by: says, text, asked }));
    }
}

/// A step just sent.
fn new_step(id: &str, to: &Taker, pane: u32, text: &str) -> Step {
    Step {
        id: id.to_string(),
        tried: Vec::new(),
        ask: None,
        title: said_of(text),
        failed_at: Vec::new(),
        told: Vec::new(),
        agent: to.a.name.clone(),
        worker: to.worker,
        pane,
        plans: None,
        state: StepState::Sending,
        reply: None,
        cause: None,
        typed: None,
        retried: false,
        sent_at: Some(now_ms()),
        reported_at: None,
        answers: Vec::new(),
        goal: to.route == Route::Goal,
        child: None,
        asks: false,
        known: false,
        missed: 0,
        heard_at: None,
        stalled: false,
        replaced: false,
        session: None,
    }
}

/// Put a step on its item, a new one where there is none. A pane has one open
/// step: this one supersedes those it had.
fn put_on(running: &mut Running, item: &str, mut step: Step, sent: Sent) {
    let pane = step.pane;
    running.idle.retain(|(p, _)| *p != pane);
    if pane != NATIVE {
        running.heard.retain(|(p, _)| *p != pane);
        running.heard.push((pane, std::time::Instant::now()));
        for own in running.own.iter_mut().filter(|o| o.pane == pane) {
            own.over = false;
        }
        for open in running.work.items.iter_mut().flat_map(|i| &mut i.steps) {
            if open.pane == pane && !open.ended() {
                open.state = StepState::Superseded;
                step.answers.push(open.id.clone());
            }
        }
    }
    match running.work.items.iter_mut().find(|i| i.id == item) {
        Some(found) => {
            // One that exited and is asked again needs the person no more.
            if let Some(gone) = found.replace(&step.who()) {
                running.cards.retain(|c| c["kind"] != "exited" || c["pane"] != gone);
            }
            found.steps.push(step);
            if !found.state.open() {
                found.state = ItemState::Open;
            }
            found.without.clear();
            found.by_person.extend(sent.by_person);
            found.said = sent.said.or(found.said.take());
            found.asked = sent.asked;
        }
        None => running.work.items.push(Item {
            id: item.to_string(),
            at: now_ms(),
            learned: None,
            ready_at: None,
            from: sent.from,
            steps: vec![step],
            state: ItemState::Open,
            cancelled: Vec::new(),
            without: Vec::new(),
            by_person: sent.by_person.into_iter().collect(),
            stalls: 0,
            said: sent.said,
            trial: running.trial,
            began: None,
            stopped_at: None,
            asked: sent.asked,
        }),
    }
    running.work.hold_staged();
}
