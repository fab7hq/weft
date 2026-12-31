//! What a team puts in front of the person: its staged steps and its cards.

use super::*;

/// Whom a row is about: an agent, the lead, or its work alone.
pub(super) enum Owner {
    Agent(String),
    Lead,
    Work,
}

impl Seen<'_> {
    /// Each staged step and card that is the person's, newest first, with
    /// whom it is about.
    pub(super) fn needs_you(&self) -> Vec<(Owner, Row)> {
        // A change offered is the coach's screen's.
        let cards = self.view.cards.iter().filter(|c| c.kind != CardKind::Proposal);
        let staged = self.view.staged.iter().map(|st| self.staged_row(st));
        let mut rows: Vec<(Owner, Row)> = staged.chain(cards.map(|c| self.card_row(c))).collect();
        rows.sort_by_key(|(_, r)| std::cmp::Reverse(r.at));
        rows
    }

    /// A step that waits for the person to send it.
    fn staged_row(&self, st: &team::Staged) -> (Owner, Row) {
        let first = st.text.lines().next().unwrap_or_default().trim().to_string();
        let about = match (st.why, st.lost.is_empty()) {
            (Waits::NotStarted, _) => fill("team.staged_not_started", &[("agent", &st.agent)]),
            (_, true) => word("team.staged_about").to_string(),
            (_, false) => fill("team.staged_without", &[("agents", &st.lost.join(", "))]),
        };
        let at = st.at.unwrap_or(0);
        let row = Row {
            id: st.id.clone(),
            title: fill("team.staged_title", &[("step", &first)]),
            short: word("notice.team_step").to_string(),
            about,
            agent: Some(st.agent.clone()),
            item: st.item.clone(),
            pane: None,
            text: st.text.clone(),
            at,
            when: said_at(at, self.now, self.zone),
            button: Some(RowAct::Send),
            dismiss: false,
            read: st.read,
            notice: true,
            asks: false,
            click: Some(RowAct::Show),
            more: vec![RowAct::Edit, RowAct::Drop],
            work: None,
        };
        (Owner::Agent(st.agent.clone()), row)
    }

    /// A card of the team's.
    fn card_row(&self, c: &Card) -> (Owner, Row) {
        let item = self.item_of(c);
        let (title, about) = self.card_said(c, item.as_deref());
        let (button, click) = card_acts(c, item.is_some());
        let short = match c.kind {
            CardKind::AsksYou => word("team.app_asks").to_string(),
            CardKind::Failed => word("team.step_failed").to_string(),
            _ => title.clone(),
        };
        let owner = self.card_owner(c);
        let agent = match &owner {
            Owner::Agent(agent) if !agent.is_empty() => Some(agent.clone()),
            Owner::Lead => self.lead(),
            _ => None,
        };
        let at = c.at.unwrap_or(0);
        let row = Row {
            id: c.id.clone(),
            title,
            short,
            about,
            agent,
            item,
            pane: c.pane,
            text: String::new(),
            at,
            when: said_at(at, self.now, self.zone),
            button,
            // Every card may go unanswered: no fix needed.
            dismiss: !c.read,
            read: c.read,
            notice: c.kind != CardKind::AsksYou,
            asks: c.kind == CardKind::AsksYou,
            click,
            more: Vec::new(),
            work: None,
        };
        (owner, row)
    }

    /// What a card about the work `item` says: its title, and the line under
    /// it.
    fn card_said(&self, c: &Card, item: Option<&str>) -> (String, String) {
        use CardKind as K;
        let on_item = || {
            let shown = item.map(|i| self.title_of(i)).unwrap_or_default();
            fill("team.on_item", &[("title", &shown)])
        };
        let why = || c.why.clone().unwrap_or_default();
        match c.kind {
            K::CoachFailed => {
                (word("team.coach_failed").to_string(), c.text.clone().unwrap_or_default())
            }
            K::CoachHeld => {
                (word("team.coach_held").to_string(), c.text.clone().unwrap_or_default())
            }
            K::CoachOff => (word("team.coach_off").to_string(), String::new()),
            K::LeadGone => {
                (word("team.lead_gone").to_string(), word("team.lead_gone_about").to_string())
            }
            K::Exited => (word("team.stopped_twice").to_string(), on_item()),
            K::Stalled => (fill("team.silent", &[("n", &self.silent)]), on_item()),
            K::NotStarted => (word("team.not_started").to_string(), on_item()),
            K::WatchFailed => {
                let watch = c.watch.as_deref().unwrap_or_default();
                (fill("team.watch_failed", &[("watch", watch)]), why())
            }
            K::AsksYou => (
                fill("team.app_asks_of", &[("agent", c.agent.as_deref().unwrap_or_default())]),
                item.map(|_| on_item()).unwrap_or_default(),
            ),
            K::Failed => {
                let step = self.view.items.steps().find(|st| c.step.as_ref() == Some(&st.id));
                let agent = match step {
                    Some(st) => st.agent.clone(),
                    None => self.lead().unwrap_or_else(|| "lead".into()),
                };
                (
                    fill("team.step_failed_of", &[("agent", &agent)]),
                    step.and_then(|st| st.cause.clone()).unwrap_or_else(why),
                )
            }
            // A step that may not have reached its agent.
            K::Unproven | K::NotTheAsk | K::NotSent | K::Unconfirmed => {
                (word("team.unproven").to_string(), on_item())
            }
            K::Proposal | K::Unknown => (word("session.unknown").to_string(), on_item()),
        }
    }

    /// Whom a card is about.
    fn card_owner(&self, c: &Card) -> Owner {
        use CardKind as K;
        match c.kind {
            K::WatchFailed => Owner::Work,
            K::CoachFailed | K::CoachHeld | K::CoachOff => {
                let coach = self.view.coach_agent().map(|a| a.name.clone());
                Owner::Agent(coach.unwrap_or_default())
            }
            K::LeadGone => Owner::Lead,
            K::AsksYou => Owner::Agent(c.agent.clone().unwrap_or_default()),
            _ => Owner::Agent(self.agent_of(c)),
        }
    }
}

/// A card's button, and what a click on it does; `on_work` when it is about a
/// work.
fn card_acts(c: &Card, on_work: bool) -> (Option<RowAct>, Option<RowAct>) {
    use CardKind as K;
    let open = c.pane.map(|_| RowAct::Open);
    match c.kind {
        K::LeadGone => (Some(RowAct::Restart), open),
        K::Failed => (Some(RowAct::Resume), open),
        K::WatchFailed | K::CoachFailed | K::CoachHeld | K::CoachOff => (None, None),
        // It goes once its person has answered it, in its pane.
        K::AsksYou => (open, open),
        _ => (open, open.or(on_work.then_some(RowAct::Work))),
    }
}
