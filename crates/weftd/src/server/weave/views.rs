//! A team as clients see it, and the cards that wait in front of the person.

use super::*;

/// Now, in milliseconds since the epoch: when a card, a step or an item was
/// issued.
pub(super) fn now_ms() -> i64 {
    let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    since.map_or(0, |d| d.as_millis() as i64)
}

pub(super) fn card_id(running: &mut Running) -> String {
    running.cards_made += 1;
    format!("{}/c-{}", running.name, running.cards_made)
}

/// A weave as clients show it: its state as `state.json` keeps it, whether
/// it runs, its folder as it last read, each trigger's next time, and each
/// agent's state now and the panes it has.
pub(super) fn view(
    name: &str,
    folder: Option<&serde_json::Value>,
    running: Option<&Running>,
    turns: &std::collections::HashMap<u32, Option<Turn>>,
) -> serde_json::Value {
    let mut view = state_value(name, running);
    view["running"] = running.is_some().into();
    if let Some(r) = running {
        for i in r.work.items.iter().filter(|i| r.work.resumes(i)) {
            view["items"][&i.id]["resumes"] = true.into();
        }
        // What waits on a stopped item asks for nothing until it goes on.
        let staged = view["staged"].take();
        let staged = staged.as_array().cloned().unwrap_or_default();
        let rests = |s: &serde_json::Value| s["item"].as_str().is_some_and(|i| r.work.rests(i));
        let (rest, staged): (Vec<_>, Vec<_>) = staged.into_iter().partition(rests);
        view["staged"] = staged.into();
        view["queued"].as_array_mut().into_iter().for_each(|q| q.extend(rest.clone()));
    }
    let read = serde_json::json!({"folder": format!(".fab7/weaves/{name}"), "files": [],
                                  "team": null, "agents": [], "problems": []});
    let folder = folder.unwrap_or(&read);
    for key in ["folder", "files", "problems"] {
        view[key] = folder[key].clone();
    }
    let mut team = folder["team"].clone();
    if let (Some(on), Some(r)) = (team["on"].as_array_mut(), running) {
        for (i, trigger) in on.iter_mut().enumerate() {
            trigger["next"] = r.next.get(i).copied().flatten().into();
        }
    }
    view["team"] = team;
    let mut agents = folder["agents"].clone();
    for agent in agents.as_array_mut().into_iter().flatten() {
        let (state, panes) = match running {
            Some(r) => agent_state(r, agent, turns),
            None => ("stopped", Vec::new()),
        };
        (agent["state"], agent["panes"]) = (state.into(), panes.into());
    }
    view["agents"] = agents;
    // Each step's pane, while it runs: where that copy of its agent stands.
    // A pane that is gone is not offered: its session is what opens.
    if let Some(r) = running {
        let items = view["items"].as_object_mut().into_iter().flat_map(|m| m.values_mut());
        for step in items.flat_map(|i| i["steps"].as_array_mut().into_iter().flatten()) {
            let Some(pane) = step["pane"].as_u64().and_then(|p| u32::try_from(p).ok()) else {
                continue;
            };
            if !turns.contains_key(&pane) {
                step["pane"] = serde_json::Value::Null;
                continue;
            }
            if let Some(mark) = pane_mark(r, pane, step["state"] == "reported", turns) {
                step["mark"] = mark.into();
            }
        }
    }
    view
}

/// Where one live pane of a team's agent stands, in the words of
/// [`agent_state`]: `stopped_twice`, `silent` or `waits_for_you`; `working`
/// while its turn runs or its step at work was heard from; `reported` once
/// its step reported; else `idle`. None once the pane no longer runs.
pub(super) fn pane_mark(
    r: &Running,
    pane: u32,
    reported: bool,
    turns: &std::collections::HashMap<u32, Option<Turn>>,
) -> Option<&'static str> {
    let turn = *turns.get(&pane)?;
    Some(if r.work.exited.contains(&pane) {
        "stopped_twice"
    } else if r.stalled.contains(&pane) {
        "silent"
    } else if turn == Some(Turn::Waiting) {
        "waits_for_you"
    } else if turn == Some(Turn::Working) || r.heard.iter().any(|(h, _)| *h == pane) {
        "working"
    } else if reported {
        "reported"
    } else {
        "idle"
    })
}

/// An agent's state now, from what weftd knows of its panes, and its live
/// panes. The lead: `working`, `waits_for_you`, `idle`, or `stopped` once it
/// was put to the person. Another agent: `stopped_twice` once its pane
/// exited a second time, `silent` once it said nothing for `silent_after`,
/// `waits_for_you` with a step staged for it or its harness asking,
/// `working` with a step at work, else `idle`.
pub(super) fn agent_state(
    r: &Running,
    agent: &serde_json::Value,
    turns: &std::collections::HashMap<u32, Option<Turn>>,
) -> (&'static str, Vec<u32>) {
    let name = agent["name"].as_str().unwrap_or_default();
    let turn = |pane: &u32| turns.get(pane).copied().flatten();
    if agent["role"] == "lead" {
        // No run going: it starts with the next. Put to the person: stopped.
        let gone = r.cards.iter().any(|c| c["kind"] == "lead_gone");
        let Some(pane) = r.lead else { return (if gone { "stopped" } else { "idle" }, Vec::new()) };
        let state = match turn(&pane) {
            Some(Turn::Working) => "working",
            Some(Turn::Waiting) => "waits_for_you",
            _ => "idle",
        };
        return (state, vec![pane]);
    }
    let steps: Vec<&Step> =
        r.work.items.iter().flat_map(|i| &i.steps).filter(|s| s.agent == name).collect();
    let mut panes: Vec<u32> =
        steps.iter().map(|s| s.pane).filter(|p| turns.contains_key(p)).collect();
    panes.sort_unstable();
    panes.dedup();
    let exited = steps.iter().any(|s| r.work.exited.contains(&s.pane) && !s.replaced);
    let state = if exited {
        "stopped_twice"
    } else if steps.iter().any(|s| r.stalled.contains(&s.pane)) {
        "silent"
    } else if r.work.staged.iter().any(|s| s.agent == name)
        || panes.iter().any(|p| turn(p) == Some(Turn::Waiting))
        || steps.iter().any(|s| s.asks && s.native_open())
    {
        "waits_for_you"
    } else if panes
        .iter()
        .any(|p| turn(p) == Some(Turn::Working) || r.heard.iter().any(|(h, _)| h == p))
        || r.work.native_at_work(name)
    {
        "working"
    } else {
        "idle"
    };
    (state, panes)
}

impl Session {
    /// Tell the project's clients each weave whose view changed, and each
    /// weave no longer there (its folder gone, not running): `gone`.
    pub(in crate::server) fn tell_weaves(&mut self, at: usize) {
        let views = self.weave_views(at);
        let told = &mut self.projects[at].teams.shown.told;
        let mut changed = Vec::new();
        let gone: Vec<String> = told
            .keys()
            .filter(|n| !views.iter().any(|v| v["weave"] == n.as_str()))
            .cloned()
            .collect();
        for name in gone {
            told.remove(&name);
            changed.push(serde_json::json!({"weave": name, "gone": true}));
        }
        for view in views {
            let name = view["weave"].as_str().unwrap_or_default().to_string();
            if told.get(&name) != Some(&view) {
                told.insert(name, view.clone());
                changed.push(view);
            }
        }
        for state in changed {
            self.clients.broadcast(at, &crate::server::Out::Weave { state });
        }
    }

    /// Each done item's `files`: how many files it changed, as an Eval
    /// of it would read them. Counted once, off the run loop: what an item
    /// changed is fixed once it is ready.
    pub(super) fn item_files(&mut self, at: usize, v: &mut serde_json::Value) {
        let items = v["items"].as_object_mut().into_iter().flatten();
        for (id, item) in items.filter(|(_, i)| i["state"] == "done" && i["ready_at"].is_i64()) {
            match self.projects[at].teams.shown.files.get(id) {
                Some(Some(n)) => item["files"] = (*n).into(),
                Some(None) => {}
                None => {
                    self.projects[at].teams.shown.files.insert(id.clone(), None);
                    let (watch, tx) = (self.own.watch.clone(), self.tx.clone());
                    let (unit, transcripts) = (id.clone(), self.reads(at).files());
                    let item = id.clone();
                    std::thread::spawn(move || {
                        let files = watch.ask(move |units| {
                            crate::review::of(units, &unit, &transcripts).map(|u| u.files.len())
                        });
                        let files = files.flatten();
                        let _ = tx.send(super::Wake::ItemFiles { project: at, item, files });
                    });
                }
            }
        }
    }

    /// An item's files counted: told with its team.
    pub(in crate::server) fn item_files_counted(
        &mut self,
        at: usize,
        item: String,
        files: Option<usize>,
    ) {
        let Some(n) = files else { return };
        self.projects[at].teams.shown.files.insert(item, Some(n));
        self.tell_weaves(at);
    }

    /// Every weave of the project, running or not, as clients are shown it,
    /// by name.
    pub(in crate::server) fn weave_views(&mut self, at: usize) -> Vec<serde_json::Value> {
        self.steps_keep_sessions(at);
        let agents = self.projects[at].roster.agents.iter().filter(|a| a.here());
        let turns: std::collections::HashMap<u32, Option<Turn>> =
            agents.map(|a| (a.pane, a.now())).collect();
        let p = &self.projects[at];
        let mut names: Vec<&String> = p.teams.shown.folders.keys().collect();
        names.extend(p.teams.on.iter().filter(|w| !w.trial).map(|w| &w.name));
        names.sort();
        names.dedup();
        let views: Vec<serde_json::Value> = names
            .into_iter()
            .map(|name| {
                let running = p.teams.on.iter().find(|w| &w.name == name);
                let mut v = view(name, p.teams.shown.folders.get(name), running, &turns);
                // Stopped, its runs and cards are as it kept them.
                if running.is_none() {
                    let mut kept = kept_state(&p.root, name);
                    without_panes(&mut kept);
                    for key in ["items", "cards", "friction", "coach"] {
                        if !kept[key].is_null() {
                            v[key] = kept[key].clone();
                        }
                    }
                }
                // Work still going stopped with its team.
                let items = v["items"].as_object_mut().into_iter().flatten();
                for (_, item) in items.filter(|_| running.is_none()) {
                    if matches!(item["state"].as_str(), Some("open" | "working")) {
                        item["state"] = "stopped".into();
                    }
                }
                v["draft"] = crate::server::weave_make::is_draft(&p.root, name).into();
                // Its test round, as a team of its own beside it.
                let round = p.teams.on.iter().find(|w| w.name == test_of(name));
                v["test"] = round.map_or(serde_json::Value::Null, |round| {
                    view(name, p.teams.shown.folders.get(name), Some(round), &turns)
                });
                for card in v["cards"].as_array_mut().into_iter().flatten() {
                    let tests =
                        |r: &Running| !r.tested && r.proposal.as_deref() == card["id"].as_str();
                    let testing = round.is_some_and(tests);
                    if testing {
                        card["testing"] = true.into();
                    }
                }
                v
            })
            .collect();
        let views = views.into_iter();
        let views: Vec<_> = views
            .map(|mut v| {
                let name = v["weave"].as_str().unwrap_or_default().to_string();
                self.item_files(at, &mut v);
                v["making"] = self.making_view(at, &name, &v).into();
                v["rows"] = weft_core::weave::rows::of(&v);
                v["work"] = weft_core::weave::rows::work(&v).into();
                let mut test = v["test"].take();
                if test.is_object() {
                    // The pane that makes the team shows its round.
                    test["making"] = v["making"].clone();
                    test["rows"] = weft_core::weave::rows::of(&test);
                    test["work"] = weft_core::weave::rows::work(&test).into();
                    // Its runs stand with the team's, first.
                    let mut work = test["work"].as_array().cloned().unwrap_or_default();
                    work.extend(v["work"].as_array().cloned().unwrap_or_default());
                    v["work"] = work.into();
                    for (id, item) in test["items"].as_object().into_iter().flatten() {
                        v["items"][id] = item.clone();
                    }
                    test["folder"] = serde_json::json!("");
                    test["files"] = serde_json::json!([]);
                }
                v["test"] = test;
                // What went wrong since the coach's last round; while one
                // runs, what it reads.
                let c = &v["coach"];
                let since = match c["round"] == true {
                    true => c["reads_from"].as_i64(),
                    false => c["at"].as_i64(),
                };
                v["went_wrong"] = weft_core::weave::rows::friction(&v, since.unwrap_or(0));
                if v["coach"].is_object() {
                    let mut changes = weft_core::weave::rows::changes(&v);
                    for change in &mut changes {
                        change["edits"] = self.changed_by(at, &name, &change["commit"]);
                    }
                    v["coach"]["changes"] = changes.into();
                }
                for card in v["cards"].as_array_mut().into_iter().flatten() {
                    if let Some(diff) = card["diff"].as_str() {
                        card["edits"] = weft_core::weave::edits(diff, &name);
                        card["diff"] = serde_json::Value::Null;
                    }
                }
                v
            })
            .collect();
        // What the daemon says and what the apps read are one shape.
        #[cfg(test)]
        for v in &views {
            let unlike = weft_proto::team::TeamView::read(v).unlike(v);
            assert!(unlike.is_empty(), "no app reads {unlike:?} of {v}");
        }
        views
    }

    /// The person read a card or a staged step, whatever it says: they may
    /// not want an Eval, or a fix. It stays, with its action, and no longer
    /// counts. A proposal is answered with its own Drop. A stopped team's
    /// cards are read where it keeps them.
    pub(super) fn dismiss_card(&mut self, at: usize, id: Option<&str>) -> Answer {
        let Some(id) = id else { return Answer::No("gone", "no card named".into()) };
        let Some(name) = id.split_once('/').map(|(w, _)| w.to_string()) else {
            return Answer::No("gone", "that card is no longer there".into());
        };
        let found = self.read_notices(at, &name, Some(id));
        self.tell_weaves(at);
        match found {
            0 => Answer::No("gone", "that card is no longer there".into()),
            _ => Answer::nothing(),
        }
    }

    /// Dismiss all: every card and staged step of the weave `name` is read,
    /// but a proposal.
    pub(super) fn dismiss_all(&mut self, at: usize, name: Option<&str>) -> Answer {
        let Some(name) = name else { return Answer::No("unknown_weave", "no weave named".into()) };
        self.read_notices(at, name, None);
        Answer::nothing()
    }

    /// Mark the weave's card or staged step `id` read, or all of them with
    /// none, but a proposal, in its running state or, stopped, in what it
    /// keeps: how many there were.
    pub(super) fn read_notices(&mut self, at: usize, name: &str, id: Option<&str>) -> usize {
        let which =
            |c: &serde_json::Value| c["kind"] != "proposal" && id.is_none_or(|id| c["id"] == id);
        let root = self.projects[at].root.clone();
        if let Some(running) = self.projects[at].teams.on.iter_mut().find(|w| w.name == name) {
            let mut found = 0;
            for c in running.cards.iter_mut().filter(|c| which(c)) {
                c["read"] = true.into();
                found += 1;
            }
            for s in running.work.staged.iter_mut().filter(|s| id.is_none_or(|id| s.id == id)) {
                s.read = true;
                found += 1;
            }
            keep(&root, running);
            return found;
        }
        let mut kept = kept_state(&root, name);
        let Some(cards) = kept["cards"].as_array_mut() else { return 0 };
        let mut found = 0;
        for c in cards.iter_mut().filter(|c| which(c)) {
            c["read"] = true.into();
            found += 1;
        }
        if found > 0 {
            keep_state(&root, name, &kept);
        }
        found
    }
}
