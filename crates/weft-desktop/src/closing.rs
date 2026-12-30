//! What stops when a project closes, as its confirmation lists it: the Evals
//! being read, the agents that run and the teams that work or start on their
//! own.

use weft_core::session::Mark;
use weft_core::sessions::State;
use weft_core::words;

use crate::daemon::ProjectClient;
use crate::gpui::palette;
use crate::session_view::still;
use crate::team::Standing;
use crate::tree_view::{in_team, now_millis, shape, teams_of};

#[derive(Debug, Clone, PartialEq)]
pub struct Stop {
    pub shape: &'static str,
    pub colour: &'static str,
    pub name: String,
    pub said: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Stops {
    pub rows: Vec<Stop>,
    /// What is said under the list.
    pub after: &'static str,
}

/// What closing this project stops, or none when nothing runs in it.
pub fn stops(client: &ProjectClient, project: &weft_core::tree::Project) -> Option<Stops> {
    let runs = project.agents.rows.iter().filter(|a| a.state == State::Running);
    let mut rows: Vec<Stop> = runs
        .filter(|a| !in_team(&client.weaves, a))
        .filter_map(|a| {
            let (mark, said) = client.stands(a.pane?)?;
            // What it left running stops with it.
            let still = client.agent(a.pane?).and_then(|s| still(s, client.zone));
            let said = match still.filter(|_| matches!(mark, Mark::Works | Mark::Idle)) {
                Some((still, _)) => still,
                None => said,
            };
            let (shape, colour) = shape(mark);
            let name = a.title.clone().unwrap_or_else(|| a.harness.clone());
            Some(Stop { shape, colour, name, said })
        })
        .collect();
    let teams = teams_of(&client.weaves, client.zone);
    let of_work = |work: &str| {
        let id = work.split_once(':').map_or(work, |(_, id)| id);
        let item = teams.iter().find(|(_, t)| t.work.iter().any(|w| w.item == id));
        let session = client.panes.iter().filter_map(|p| p.session.as_ref());
        let of =
            session.filter(|s| s.unit.as_deref() == Some(work)).find_map(|s| s.session.clone());
        let row = of.and_then(|of| client.session(&of));
        item.map(|(_, t)| t.title.clone()).or_else(|| row.and_then(|r| r.title.clone()))
    };
    rows.extend(client.jobs.iter().filter(|p| p.job.kind == "readers" && p.job.end.is_none()).map(
        |p| {
            let title = p.job.on.work.as_deref().and_then(of_work);
            let name = match &title {
                Some(t) => words::fill("desktop.close.eval", &[("title", t)]),
                None => words::word("evline.eval").to_string(),
            };
            let said = words::word("eval.reading").to_string();
            Stop { shape: "●", colour: palette::TEAL, name, said }
        },
    ));
    let mut some_on = false;
    for (view, team) in &teams {
        let tests = view.test.is_some();
        let works = tests || !matches!(team.standing, Standing::Ready | Standing::Stopped);
        if !works && (team.next.is_none() || !team.running) {
            continue;
        }
        some_on |= team.running;
        let said = match team.next {
            _ if tests && team.standing != Standing::Working => words::word("team.testing").into(),
            Some(next) if !works => crate::team::next_time(next, now_millis(), client.zone),
            _ => words::word("team.working").to_string(),
        };
        let shape = if works { "●" } else { "○" };
        rows.push(Stop { shape, colour: palette::TEAL, name: team.title.clone(), said });
    }
    let after = if some_on { "desktop.close.after_teams" } else { "desktop.close.after" };
    (!rows.is_empty()).then(|| Stops { rows, after: words::word(after) })
}
