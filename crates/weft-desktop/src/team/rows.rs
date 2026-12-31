//! The team drawn as rows, with a line from each step to the next.

use super::*;

/// A team's rows and the lines between them, in `lanes` lanes.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Rows {
    pub lines: Vec<Line>,
    pub edges: Vec<Edge>,
    pub lanes: usize,
    /// Each pane the lead's agents work in, under the lead in the tree.
    pub panes: Vec<AgentPane>,
}

/// Each row put as a leaf of the work it is about, if that work is shown.
/// An agent's row with more than one unread says how many.
pub(super) fn placed(rows_of: Vec<(Owner, Row)>, rows: &mut Rows, work: &[Work]) -> Vec<Row> {
    for l in
        rows.lines.iter_mut().filter(|l| matches!(l.kind, Kind::Lead | Kind::Step | Kind::Coach))
    {
        let theirs = |(o, r): &&(Owner, Row)| {
            !r.read
                && (matches!(o, Owner::Agent(a) if *a == l.name)
                    || matches!(o, Owner::Lead) && l.kind == Kind::Lead)
        };
        let n = rows_of.iter().filter(theirs).count();
        if n > 1 {
            let said = fill("team.need_n", &[("n", &n.to_string())]);
            l.state = Some((format!("■ {said}"), Tone::Amber));
        }
    }
    rows_of
        .into_iter()
        .map(|(_, mut row)| {
            row.work = work.iter().position(|w| Some(&w.item) == row.item.as_ref());
            row
        })
        .collect()
}

/// The rows `weft_core` laid out, with the words each one says: an agent's
/// state in its own words when it needs the person, and what it is on.
pub(super) fn rows_of(seen: &Seen) -> Rows {
    let laid = &seen.view.rows;
    // A row of a kind this app does not know is not drawn, nor its lines.
    let known: Vec<usize> =
        (0..laid.rows.len()).filter(|i| laid.rows[*i].kind != RowKind::Unknown).collect();
    let at = |i: usize| known.iter().position(|k| *k == i);
    let edges = laid.edges.iter();
    let edges = edges.filter_map(|e| Some(Edge { from: at(e.from)?, to: at(e.to)?, back: e.back }));
    let panes = laid.panes.iter().filter_map(|p| {
        let state = match p.mark {
            Stands::Working => (format!("● {}", word("team.working")), Tone::Teal),
            Stands::Reported => (format!("✓ {}", word("team.reported")), Tone::Faint),
            Stands::Idle => (format!("○ {}", word("turn.ready")), Tone::Teal),
            Stands::Unknown => (format!("? {}", word("session.unknown")), Tone::Muted),
            needs => (format!("■ {}", needs_said(needs, &seen.silent)), Tone::Amber),
        };
        let agent = p.name.as_ref().unwrap_or(&p.agent).clone();
        Some(AgentPane { agent, pane: p.pane?, item: p.item.clone(), state })
    });
    Rows {
        lines: known.iter().map(|i| seen.line(&laid.rows[*i])).collect(),
        edges: edges.collect(),
        lanes: laid.lanes.max(1),
        panes: panes.collect(),
    }
}

impl Seen<'_> {
    /// One row in words.
    fn line(&self, r: &team::Row) -> Line {
        let kind = match r.kind {
            RowKind::Lead => Kind::Lead,
            RowKind::Coach => Kind::Coach,
            _ => Kind::Step,
        };
        let on = self.on(kind, r);
        Line {
            kind,
            name: r.name.clone().unwrap_or_else(|| r.agent.clone()),
            agent: r.agent.clone(),
            app: self.app_of(kind, r),
            state: self.state(kind, r),
            note: self.note(kind, r),
            on: (!on.is_empty()).then(|| on.join(", ")),
            dot: match (kind, r.mark) {
                // The lead and the coach take no steps: they have no dot.
                (Kind::Lead | Kind::Coach, _) => Dot::None,
                (_, Some(Mark::Working)) => Dot::Working,
                (_, Some(Mark::Reported)) => Dot::Reported,
                (_, Some(Mark::NeedsYou)) => Dot::NeedsYou,
                _ => Dot::Ring,
            },
            pane: r.pane,
            lane: r.lane.unwrap_or(0),
            changed: r.changed,
            missing: r.missing,
        }
    }

    /// Where a row stands, when it says.
    fn state(&self, kind: Kind, r: &team::Row) -> Option<(String, Tone)> {
        let view = self.view;
        let said = |mark: &str, key: &str| format!("{mark} {}", word(key));
        let ready = || Some((said("○", "turn.ready"), Tone::Teal));
        if kind == Kind::Coach
            && let Some(coach) = coach_state(view)
        {
            return Some((format!("● {coach}"), Tone::Teal));
        }
        match (kind, r.mark) {
            (_, Some(Mark::Working)) if r.at_work > 1 => {
                let many = fill("team.n_working", &[("n", &r.at_work.to_string())]);
                Some((format!("● {many}"), Tone::Teal))
            }
            (Kind::Lead, Some(Mark::Working)) => Some((said("●", "team.deciding"), Tone::Teal)),
            // Between its turns, the lead of a running team is ready.
            (Kind::Lead, None) if view.running && !view.trial && view.making.is_none() => ready(),
            (_, Some(Mark::Working)) => Some((said("●", "team.working"), Tone::Teal)),
            (_, Some(Mark::NeedsYou)) => Some((format!("■ {}", self.row_needs(r)), Tone::Amber)),
            _ if !r.queued.is_empty() => Some((said("◌", "team.queued"), Tone::Muted)),
            (_, Some(Mark::Reported)) => Some((said("✓", "team.reported"), Tone::Plain)),
            // The coach takes no steps: it is never asked one.
            (Kind::Coach, Some(Mark::NotAsked)) => ready(),
            (_, Some(Mark::NotAsked)) => Some((said("○", "team.not_asked"), Tone::Faint)),
            (_, Some(Mark::Idle)) => ready(),
            (_, Some(Mark::Unknown)) => Some((said("?", "session.unknown"), Tone::Muted)),
            (_, None) => None,
        }
    }

    /// What a row that needs the person says.
    fn row_needs(&self, r: &team::Row) -> String {
        let stands = match r.needs {
            Some(Needs::Failed) => return word("team.failed").to_string(),
            Some(Needs::Unproven | Needs::Unknown) => {
                return word("team.may_not_have").to_string();
            }
            Some(Needs::WaitsForYou) => Stands::WaitsForYou,
            Some(Needs::StoppedTwice) => Stands::StoppedTwice,
            Some(Needs::Silent) => Stands::Silent,
            Some(Needs::Stopped) => Stands::Stopped,
            None => return self.agent_needs(&r.agent),
        };
        needs_said(stands, &self.silent)
    }

    /// What an agent that needs the person says of itself, by its cards.
    fn agent_needs(&self, name: &str) -> String {
        let carded = |kinds: &[CardKind]| {
            let cards = self.view.cards.iter().filter(|c| kinds.contains(&c.kind));
            cards.filter(|c| self.agent_of(c) == name).count()
        };
        let failed = carded(&[CardKind::Failed]);
        if failed > 0 {
            return fill("team.n_failed", &[("n", &failed.to_string())]);
        }
        if carded(&[CardKind::Unproven, CardKind::NotTheAsk]) > 0 {
            return word("team.may_not_have").to_string();
        }
        needs_said(self.view.agent(name).map(|a| a.state).unwrap_or_default(), &self.silent)
    }

    /// What a row is on: the work its steps are at, each with how long; else
    /// the work a step of its waits on, and after whom.
    fn on(&self, kind: Kind, r: &team::Row) -> Vec<String> {
        let after = |agents: &[String]| fill("team.after_agent", &[("agent", &agents.join(", "))]);
        let queued = r.queued.first();
        match kind {
            Kind::Lead => r.items.iter().map(|i| self.title_of(i)).collect(),
            // One of many: what it was asked itself, and for how long.
            Kind::Step if r.name.as_ref().is_some_and(|n| *n != r.agent) => {
                let parts = [
                    r.title.clone(),
                    r.on.as_ref().map(|i| self.title_of(i)),
                    r.sent_at.map(|sent| lasted(self.now - sent)),
                    queued.filter(|q| !q.after.is_empty()).map(|q| after(&q.after)),
                ];
                let said: Vec<String> = parts.into_iter().flatten().collect();
                (!said.is_empty()).then(|| said.join(" · ")).into_iter().collect()
            }
            Kind::Step if !r.items.is_empty() => r
                .items
                .iter()
                .map(|i| match at_work_since(self.view, i, Some(&r.agent)) {
                    Some(sent) => format!("{} · {}", self.title_of(i), lasted(self.now - sent)),
                    None => self.title_of(i),
                })
                .collect(),
            Kind::Step => queued
                .map(|q| {
                    let shown = self.title_of(q.item.as_deref().unwrap_or_default());
                    match q.after.is_empty() {
                        true => shown,
                        false => format!("{shown} · {}", after(&q.after)),
                    }
                })
                .into_iter()
                .collect(),
            Kind::Coach => {
                let made = self.view.coach.iter().flat_map(|c| &c.changes).filter_map(|c| c.at);
                let last = made.max().map(|at| day(at, self.now, self.zone));
                last.map(|when| fill("team.coach_last", &[("when", &when)])).into_iter().collect()
            }
        }
    }

    /// A row's agent app, and what it is run for.
    fn app_of(&self, kind: Kind, r: &team::Row) -> String {
        let app = r.app.clone().unwrap_or_default();
        match (kind, &r.for_each) {
            _ if r.missing => word("team.being_written").to_string(),
            (Kind::Coach, _) => with_effort(self.view, &r.agent, app),
            (_, Some(thing)) => format!("{app} · {}", fill("team.for_each", &[("thing", thing)])),
            _ => app,
        }
    }

    /// Who a row waits for and where its findings go, or what the lead does.
    fn note(&self, kind: Kind, r: &team::Row) -> Option<String> {
        let has_steps = self.view.team.as_ref().is_some_and(|t| !t.steps.is_empty());
        let mut notes: Vec<String> = Vec::new();
        if let Some(back) = &r.back {
            notes.push(fill("team.findings_back", &[("agent", back)]));
        }
        if r.after.len() > 1 {
            notes.push(fill("team.waits_for_all", &[("n", &r.after.len().to_string())]));
        }
        match kind {
            Kind::Lead if has_steps => notes.push(word("team.hands_out").to_string()),
            Kind::Lead => notes.push(word("team.picks").to_string()),
            _ => {}
        }
        (!notes.is_empty()).then(|| notes.join(" · "))
    }
}

impl Rows {
    /// How `agent` stands: its row's word, and for one the team runs for each
    /// of many, one that needs the person before how many are at work.
    pub fn state_of(&self, agent: &str) -> Option<(String, Tone)> {
        let mine = || self.lines.iter().filter(|l| l.agent == agent);
        let is = |tone: Tone| mine().find(|l| l.state.as_ref().is_some_and(|s| s.1 == tone));
        let working = mine().filter(|l| l.dot == Dot::Working).count();
        if is(Tone::Amber).is_none() && working > 1 {
            let said = fill("team.n_working", &[("n", &working.to_string())]);
            return Some((format!("● {said}"), Tone::Teal));
        }
        is(Tone::Amber).or_else(|| is(Tone::Teal)).or_else(|| mine().next_back())?.state.clone()
    }
}

/// What an agent, or one of its panes, that needs the person says of itself,
/// by where it stands.
pub(super) fn needs_said(state: Stands, silent: &str) -> String {
    match state {
        Stands::WaitsForYou => word("team.waits").to_string(),
        Stands::StoppedTwice => word("team.stopped_twice_state").to_string(),
        Stands::Silent => fill("team.no_news", &[("n", silent)]),
        Stands::Stopped => word("team.stopped").to_string(),
        _ => word("team.may_not_have").to_string(),
    }
}

/// What FILES says of a file of a team being made.
pub fn file_said(state: FileState) -> &'static str {
    match state {
        FileState::New => word("team.file_new"),
        FileState::Changed => word("team.file_changed"),
        FileState::Gone => word("team.file_gone"),
        FileState::Same => "",
        FileState::Unknown => word("session.unknown"),
    }
}
