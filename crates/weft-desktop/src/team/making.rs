//! A team being made or changed.

use super::*;

/// What a pane making or changing a team shows beside it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Making {
    /// Its folder reads: Test and Save may go.
    pub ready: bool,
    /// A test round is at work: Test waits for it.
    pub testing: bool,
    /// A test round runs the team: its rows show it live.
    pub trial: bool,
    /// A new team no test round runs yet: its lines are a sketch.
    pub sketch: bool,
    /// Each of its files, and how it differs from when the pane opened: `team.md` first,
    /// then the agents in the team's order, the lead first.
    pub files: Vec<(String, FileState)>,
    /// Where those files are, in the project.
    pub folder: String,
    /// The team as its folder reads now; none before a view names the pane.
    pub team: Option<Team>,
}

impl Making {
    /// What the view naming `pane` as its making pane says, if one does,
    /// at `now` (milliseconds), `zone` the Mac's distance from UTC.
    pub fn of(views: &[TeamView], pane: u32, now: i64, zone: i64) -> Option<Making> {
        let makes = |v: &&TeamView| v.making.as_ref().is_some_and(|m| m.pane == Some(pane));
        let view = views.iter().find(makes)?;
        let m = view.making.as_ref()?;
        let mut files: Vec<(String, FileState)> =
            m.files.iter().map(|(file, state)| (file.clone(), *state)).collect();
        // team.md first, then the agents in the team's order, the lead
        // first; any other file after them.
        let lead = view.lead_agent();
        let others = view.agents.iter().filter(|a| a.role.as_deref() != Some("lead"));
        let named = lead.into_iter().chain(others).map(|a| &a.name);
        let order: Vec<&String> = view.rows.rows.iter().map(|r| &r.agent).chain(named).collect();
        let rank = |file: &str| match file {
            "team.md" => 0,
            _ => {
                let agent = file.strip_prefix("agents/").unwrap_or(file);
                let agent = agent.strip_suffix(".md").unwrap_or(agent);
                1 + order.iter().position(|a| *a == agent).unwrap_or(order.len())
            }
        };
        files.sort_by(|(a, _), (b, _)| rank(a).cmp(&rank(b)).then_with(|| a.cmp(b)));
        let trial = view.test.is_some();
        // Its round has a lead and agents of its own.
        let view = view.test.as_deref().unwrap_or(view);
        let mut team = Team::of(view, &|_| None, now, zone);
        if trial {
            // The round Test started, from when its lead did, and what the
            // lead last decided in it.
            if let Some(since) = view.lead.as_ref().and_then(|l| l.since) {
                let time = crate::tree_view::clock(since, zone);
                let said = fill("team.started_by_test", &[("time", &time)]);
                team.starts = vec![Start { said, failed: false, watch: None }];
            }
            let items = view.items.0.iter().rev();
            let mut said =
                items.filter_map(|(_, i)| i.said.as_deref()).filter(|s| !s.trim().is_empty());
            let lead = team.rows.lines.iter_mut().find(|l| l.kind == Kind::Lead);
            if let (Some(said), Some(lead)) = (said.next(), lead) {
                lead.note = Some(fill("team.decided", &[("said", said)]));
            }
        }
        Some(Making {
            ready: m.ready,
            testing: m.testing,
            trial,
            sketch: m.kind == MakingKind::New && !trial && !m.testing,
            files,
            folder: m.folder.clone(),
            team: Some(team),
        })
    }

    /// The file changed since the pane opened.
    pub fn changed(&self, file: &str) -> bool {
        self.files.iter().any(|(f, s)| f == file && *s == FileState::Changed)
    }
}
