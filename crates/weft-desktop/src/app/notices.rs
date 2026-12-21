//! The bell's Notifications: what they list, Mark all as read, and opening
//! one. Reading is the daemon's to keep; this only asks.

use weft_core::sessions::State as SessionState;
use weft_core::turns;

use super::WeftDesktopApp;
use crate::action::{Notified, TeamAct};
use crate::notices::{Notice, said_at};

impl WeftDesktopApp {
    /// Every notification: each agent with a pane whose turn waits for the
    /// person, then each team's card and staged step the person did not
    /// close, but a change offered and an agent app asking (its agent's); a
    /// test round's none. Each goes when what it is about is over.
    pub fn notices(&self) -> Vec<Notice> {
        self.notices_of(&self.tree_projects())
    }

    /// The notifications, from the tree's rows of each project.
    pub(super) fn notices_of(&self, projects: &[crate::tree_view::Listed]) -> Vec<Notice> {
        let now = Self::now();
        let mut out = Vec::new();
        for listed in projects {
            let Some(client) = self.client(&listed.root) else { continue };
            let zone = client.zone;
            let waiting = listed
                .project
                .agents
                .rows
                .iter()
                .filter(|a| a.state == SessionState::Running && turns::is_asking(a.turn));
            for a in waiting {
                let Some(pane) = a.pane else { continue };
                // A team's agent is named by its team: its app asks its person.
                let asks = client.agent(pane).and_then(|s| s.asks_for());
                let place = match crate::team::pane_of(&client.weaves, pane) {
                    Some((weave, agent)) => {
                        format!("{} · {agent}", crate::team::title_of(&weave))
                    }
                    None => {
                        let parts = [
                            Some(listed.project.name.as_str()),
                            Some(&a.harness),
                            a.title.as_deref(),
                        ];
                        let place: Vec<&str> =
                            parts.into_iter().flatten().filter(|p| !p.is_empty()).collect();
                        place.join(" · ")
                    }
                };
                out.push(Notice {
                    place,
                    title: asks.map_or_else(
                        || weft_core::words::word("notice.waits").to_string(),
                        |asks| crate::team::capital(&asks),
                    ),
                    at: a.at,
                    when: said_at(a.at, now, zone),
                    about: Notified::Agent { project: listed.root.clone(), pane },
                });
            }
            for view in client.weaves.iter().filter(|v| v["trial"] != true) {
                let team = crate::team::shown(client, view, now);
                for r in team.needs_you.iter().filter(|r| r.notice && !r.read) {
                    // Its agent's, else its work's.
                    let of = r
                        .agent
                        .clone()
                        .or(r.work.and_then(|i| team.work.get(i).map(|w| w.title.clone())));
                    let place = match of {
                        Some(of) => format!("{} · {of}", team.title),
                        None => team.title.clone(),
                    };
                    let title = r.short.clone();
                    out.push(Notice {
                        place,
                        title,
                        at: r.at,
                        when: said_at(r.at, now, zone),
                        about: Notified::Team {
                            project: listed.root.clone(),
                            weave: team.name.clone(),
                            id: r.id.clone(),
                        },
                    });
                }
            }
        }
        out.sort_by_key(|n| std::cmp::Reverse(n.at));
        out
    }

    /// A notification opened: what it is about in front, an agent's pane with
    /// its request, or its team's page at the notice.
    pub(super) fn open_notice_of(&mut self, about: Notified) {
        match about {
            Notified::Agent { project, pane } => {
                self.active_sheet = None;
                self.show_request(&project, pane);
                self.bring_to_front(project, pane);
                self.settle();
            }
            Notified::Team { project, weave, id } => {
                self.team_act(TeamAct::Show { project, weave });
                self.team.notice = Some(id);
            }
        }
    }
}
