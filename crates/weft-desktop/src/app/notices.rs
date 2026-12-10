//! The bell's Notifications: what they list, Mark all as read, and opening
//! one. Reading is the daemon's to keep; this only asks.

use weft_core::sessions::State as SessionState;
use weft_core::turns;

use super::WeftDesktopApp;
use crate::action::{Notified, TeamAct};
use crate::notices::{Notice, said_at, sort};
use crate::team::Team;

impl WeftDesktopApp {
    /// Every notification: each agent with a pane whose turn waits for the
    /// person, then each team's card and staged step but a change offered
    /// and an agent app asking (its agent's); a test round's none.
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
            let waiting =
                listed.project.agents.rows.iter().filter(|a| {
                    a.state == SessionState::Running && turns::needs_you(a.turn, a.asked)
                });
            for a in waiting {
                let Some(pane) = a.pane else { continue };
                // A team's agent is named by its team: its app asks its person.
                let (place, title) = match crate::team::pane_of(&client.weaves, pane) {
                    Some((weave, agent)) => {
                        let place = format!("{} · {agent}", crate::team::title_of(&weave));
                        (place, weft_core::words::word("team.app_asks"))
                    }
                    None => {
                        let parts = [
                            Some(listed.project.name.as_str()),
                            Some(&a.harness),
                            a.title.as_deref(),
                        ];
                        let place: Vec<&str> =
                            parts.into_iter().flatten().filter(|p| !p.is_empty()).collect();
                        (place.join(" · "), weft_core::words::word("notice.waits"))
                    }
                };
                out.push(Notice {
                    place,
                    title: title.to_string(),
                    at: a.at,
                    when: said_at(a.at, now, zone),
                    read: client.view(pane).is_some_and(|p| p.read),
                    about: Notified::Agent { project: listed.root.clone(), pane },
                });
            }
            for view in client.weaves.iter().filter(|v| v["trial"] != true) {
                let title = |item: &str| self.item_title(&listed.root, item);
                let team = Team::of(view, &title, now, zone);
                for r in team.needs_you.iter().filter(|r| r.notice) {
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
                        read: r.read,
                        about: Notified::Team {
                            project: listed.root.clone(),
                            weave: team.name.clone(),
                            id: r.id.clone(),
                        },
                    });
                }
            }
        }
        sort(&mut out);
        out
    }

    /// Mark all as read: every open project's waits and team notices.
    pub(super) fn read_all_notices(&mut self) {
        for c in &mut self.clients {
            if let Err(e) = c.act("notice.read_all", None, None, None, None, None) {
                self.bottom_bar = super::BottomBarState::WhyNot { sentence: e.to_string() };
            }
        }
    }

    /// A notification opened: read, if it was not, and what it is about in
    /// front: an agent's pane, or its team's page at the notice.
    pub(super) fn open_notice_of(&mut self, about: Notified) {
        let unread = self.notices().iter().any(|n| n.about == about && !n.read);
        match about {
            Notified::Agent { project, pane } => {
                if unread && let Some(c) = self.client_mut(&project) {
                    let _ = c.act("notice.read", None, Some(pane), None, None, None);
                }
                self.active_sheet = None;
                self.bring_to_front(project, pane);
            }
            Notified::Team { project, weave, id } => {
                if unread && let Some(c) = self.client_mut(&project) {
                    let _ = c.act("weave.dismiss", Some(&id), None, None, None, None);
                }
                self.team_act(TeamAct::Show { project, weave });
                self.team.notice = Some(id);
            }
        }
    }
}
