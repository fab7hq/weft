//! The bell's Notifications: what they list, opening one, and putting them
//! away. What was put away is the daemon's to keep.

use std::path::Path;

use weft_core::notice::{self, Kind, State};
use weft_core::queue::State as Sent;
use weft_core::sessions::State as SessionState;
use weft_core::turns;
use weft_core::words::{fill, word};

use super::WeftDesktopApp;
use crate::action::{Notified, TeamAct, WindowAct};
use crate::daemon::ProjectClient;
use crate::notices::{Notice, said_at};
use crate::places::ActiveSheet;
use crate::team::Team;
use crate::tree_view::Listed;

/// Where one is: its project, its agent, its session, without the parts there
/// are not.
fn place<'a>(parts: impl IntoIterator<Item = Option<&'a str>>) -> String {
    let parts: Vec<&str> = parts.into_iter().flatten().filter(|p| !p.is_empty()).collect();
    parts.join(" · ")
}

/// A team's cards and staged steps the person did not close, but a change
/// offered and an agent app asking (its agent's), and its works that ended by
/// themselves with nothing decided. A card with nothing to press asks nothing.
fn of_team(root: &Path, team: &Team) -> Vec<Notice> {
    let cards = team.needs_you.iter().filter(|r| r.notice && !r.read).map(|r| {
        // Its agent's, else its work's.
        let work = r.work.and_then(|i| team.work.get(i)).map(|w| w.title.as_str());
        Notice {
            id: format!("card {} {}", r.id, r.at),
            kind: Kind::Team,
            state: if r.button.is_some() { State::Asks } else { State::Failed },
            place: place([Some(team.title.as_str()), r.agent.as_deref().or(work)]),
            title: r.short.clone(),
            at: r.at,
            when: String::new(),
            about: Notified::Team {
                project: root.to_path_buf(),
                weave: team.name.clone(),
                id: r.id.clone(),
            },
        }
    });
    let decided = |w: &crate::team::Work| w.read.now.as_ref().is_some_and(|e| e.seal.is_some());
    let ended = team.work.iter().filter(|w| !w.test && !w.resumes && !decided(w));
    let ended = ended.filter_map(|w| {
        let (state, title) = match (w.done, w.over) {
            (true, _) => (State::Done, "notice.work_done"),
            (_, true) => (State::Failed, "notice.work_not_done"),
            _ => return None,
        };
        let at = w.ready_at?;
        Some(Notice {
            id: format!("work {} {at}", w.item),
            kind: Kind::Team,
            state,
            place: place([Some(team.title.as_str()), Some(w.title.as_str())]),
            title: word(title).to_string(),
            at,
            when: String::new(),
            about: Notified::Work {
                project: root.to_path_buf(),
                weave: team.name.clone(),
                item: w.item.clone(),
            },
        })
    });
    cards.chain(ended).collect()
}

/// Each agent with a pane whose turn waits for the person.
fn of_agents(client: &ProjectClient, listed: &Listed) -> Vec<Notice> {
    let rows = listed.project.agents.rows.iter();
    let waiting = rows.filter(|a| a.state == SessionState::Running && turns::is_asking(a.turn));
    let notices = waiting.filter_map(|a| {
        let pane = a.pane?;
        let asks = client.agent(pane).and_then(|s| {
            let name = client.harnesses.find(&s.harness).map_or(&s.harness, |h| &h.title);
            s.question(name)
        });
        let (kind, place) = whose(client, &listed.project.name, pane);
        Some(Notice {
            id: format!("agent {pane}"),
            kind,
            state: State::Asks,
            place,
            title: asks.unwrap_or_else(|| word("notice.waits").to_string()),
            at: a.at,
            when: String::new(),
            about: Notified::Agent { project: listed.root.clone(), pane },
        })
    });
    notices.collect()
}

/// Whose an agent's notification is, and where: its team's, when it has one.
fn whose(client: &ProjectClient, project: &str, pane: u32) -> (Kind, String) {
    if let Some((weave, agent)) = crate::team::pane_of(&client.weaves, pane) {
        let team = crate::team::title_of(&weave);
        return (Kind::Team, place([Some(team.as_str()), Some(agent.as_str())]));
    }
    let row = client.row_of(pane);
    let harness = client.agent(pane).map(|s| s.harness.as_str());
    (Kind::Agent, place([Some(project), harness, row.and_then(|r| r.title.as_deref())]))
}

/// Each message that stays until the person acts: one its agent may have, and
/// one it was never sent. A team's own is told by the team.
fn of_messages(client: &ProjectClient, project: &str) -> Vec<Notice> {
    let sessions = client.panes.iter().filter_map(|p| p.session.as_ref());
    let sessions = sessions.filter(|s| s.judge.is_none());
    let all = sessions.flat_map(|s| s.inbox.iter().map(move |m| (s, m)));
    let notices = all.filter(|(_, m)| m.undelivered() && !m.team).map(|(s, m)| {
        let (state, title) = match m.state {
            Sent::Unconfirmed => (State::Asks, "notice.send_again"),
            _ => (State::Failed, "notice.not_sent"),
        };
        let (kind, place) = whose(client, project, s.pane);
        Notice {
            id: format!("message {}", m.id),
            kind,
            state,
            place,
            title: word(title).to_string(),
            at: m.at,
            when: String::new(),
            about: Notified::Agent { project: client.root.clone(), pane: s.pane },
        }
    });
    notices.collect()
}

/// Each Eval that ended by itself with nothing decided on it.
fn of_evals(client: &ProjectClient, project: &str, teams: &[Team]) -> Vec<Notice> {
    let evals = notice::evals(&client.work.record).into_iter().map(|e| {
        let place = match e.unit.split_once(':') {
            Some(("item", item)) => {
                let of =
                    teams.iter().find_map(|t| Some((t, t.work.iter().find(|w| w.item == item)?)));
                place([
                    Some(of.map_or(project, |(t, _)| &t.title)),
                    of.map(|(_, w)| w.title.as_str()),
                ])
            }
            Some((_, id)) => {
                let row = client.sessions.iter().find(|r| r.id == id);
                let title = row.and_then(|r| r.title.as_deref());
                let app = row.map(|r| r.called());
                place([Some(project), app.as_deref(), title])
            }
            None => project.to_string(),
        };
        Notice {
            id: format!("eval {}", e.eval),
            kind: Kind::Eval,
            state: e.state,
            place,
            title: e.title,
            at: e.at,
            when: String::new(),
            about: Notified::Eval { project: client.root.clone(), eval: e.eval },
        }
    });
    evals.collect()
}

impl WeftDesktopApp {
    /// Every notification, by type, each type's newest first: what asks until
    /// it is answered, and what happened until it is opened, cleared or over.
    pub fn notices(&self) -> Vec<Notice> {
        self.notices_of(&self.tree_projects())
    }

    /// The notifications, from the tree's rows of each project.
    pub(super) fn notices_of(&self, projects: &[Listed]) -> Vec<Notice> {
        let now = Self::now();
        let mut out = Vec::new();
        for listed in projects {
            let Some(client) = self.client(&listed.root) else { continue };
            out.extend(of_agents(client, listed));
            out.extend(of_messages(client, &listed.project.name));
            let teams: Vec<Team> = client
                .weaves
                .iter()
                .filter(|v| !v.trial)
                .map(|view| crate::team::shown(client, view, now))
                .collect();
            out.extend(teams.iter().flat_map(|t| of_team(&listed.root, t)));
            out.extend(of_evals(client, &listed.project.name, &teams));
        }
        out.extend(self.of_remote());
        out.extend(self.not_open());
        out.extend(self.behind());
        let none = notice::Away::default();
        let away = self.links().next().map_or(&none, |c| &c.away);
        out.retain(|n| n.state == State::Asks || !away.has(&n.id, n.at));
        out.sort_by_key(|n| (n.kind, std::cmp::Reverse(n.at)));
        let zone = self.links().next().map_or(0, |c| c.zone);
        for n in &mut out {
            n.when = said_at(n.at, now, zone);
        }
        out
    }

    /// A device asking to be allowed, and a tunnel whose address is late.
    fn of_remote(&self) -> Vec<Notice> {
        let Some(view) = self.remote_view() else { return Vec::new() };
        let of = |id: String, state, place: &str, title, at, about| Notice {
            id,
            kind: Kind::Remote,
            state,
            place: place.to_string(),
            title: word(title).to_string(),
            at,
            when: String::new(),
            about,
        };
        let asking = view["asking"]["name"].as_str().map(|name| {
            let at = view["asking"]["at"].as_i64().unwrap_or(0);
            of("device".into(), State::Asks, name, "notice.asks_device", at, Notified::Device)
        });
        let late = view["late_since"].as_i64().map(|at| {
            let tunnel = view["tunnel_title"].as_str().unwrap_or_default();
            let id = format!("remote late {at}");
            of(id, State::Waiting, tunnel, "notice.remote_late", at, Notified::Remote)
        });
        asking.into_iter().chain(late).collect()
    }

    fn not_open(&self) -> Vec<Notice> {
        let all = self.store.not_opened.iter().map(|(root, (why, at))| {
            let gone = !root.exists();
            let why = if gone { word("notice.folder_gone") } else { why.as_str() };
            Notice {
                id: format!("project {} {at}", root.display()),
                kind: Kind::Project,
                state: State::Failed,
                place: ProjectClient::name_of(root),
                title: fill("notice.not_opened", &[("why", why)]),
                at: *at,
                when: String::new(),
                about: Notified::Project(root.clone()),
            }
        });
        all.collect()
    }

    fn behind(&self) -> Vec<Notice> {
        let seen = |id: &str| self.links().find_map(|c| c.away.seen.get(id).copied());
        let all = self.setup_view().map(notice::updates).unwrap_or_default().into_iter();
        all.filter_map(|u| {
            Some(Notice {
                at: seen(&u.id)?,
                id: u.id,
                kind: Kind::Update,
                state: State::Available,
                place: u.name.to_string(),
                title: u.title,
                when: String::new(),
                about: Notified::Updates,
            })
        })
        .collect()
    }

    /// Put away on every device, and here at once.
    fn put_notices_away(&mut self, notices: Vec<(String, i64)>) {
        if notices.is_empty() {
            return;
        }
        let links = self.store.clients.iter_mut().chain(&mut self.store.own_link);
        for c in links {
            c.away.put(notices.clone());
        }
        if let Some(c) = self.machine_link_mut() {
            let _ = c.put_away(notices);
        }
    }

    pub(super) fn clear_notices(&mut self) {
        let all = self.notices().into_iter().filter(|n| n.state != State::Asks);
        let all = all.map(|n| (n.id, n.at)).collect();
        self.put_notices_away(all);
    }

    /// The page just opened shows what a notification is about: it is seen. One
    /// that ends while its page is open is told: nobody may be looking.
    pub(super) fn page_seen(&mut self) {
        let shown: fn(&Notified, &ActiveSheet) -> bool = |about, page| match (about, page) {
            (Notified::Eval { eval, .. }, ActiveSheet::EvalView { eval: shown, .. }) => {
                eval == shown
            }
            (Notified::Work { item, .. }, ActiveSheet::TeamWork { item: shown, .. }) => {
                item == shown
            }
            (Notified::Remote, ActiveSheet::Remote) => true,
            (Notified::Updates, ActiveSheet::Updates) => true,
            _ => false,
        };
        let Some(page) = self.places.page() else { return };
        if !matches!(
            page,
            ActiveSheet::EvalView { .. }
                | ActiveSheet::TeamWork { .. }
                | ActiveSheet::Remote
                | ActiveSheet::Updates
        ) {
            return;
        }
        let seen = self.notices().into_iter().filter(|n| shown(&n.about, page));
        let seen = seen.map(|n| (n.id, n.at)).collect();
        self.put_notices_away(seen);
    }

    /// A notification opened: what it is about in front, and, when it asks
    /// nothing, it is gone.
    pub(super) fn open_notice_of(&mut self, about: Notified) {
        let of = self.notices().into_iter().filter(|n| n.about == about && n.state != State::Asks);
        let of = of.map(|n| (n.id, n.at)).collect();
        self.put_notices_away(of);
        match about {
            Notified::Remote => self.dispatch(WindowAct::OpenRemote),
            Notified::Updates => self.dispatch(WindowAct::OpenUpdates),
            // Its question is under the window; what it says of a project is
            // all there is to see.
            Notified::Device | Notified::Project(_) => {}
            Notified::Eval { project, eval } => self.show_eval(project, eval, Vec::new()),
            Notified::Agent { project, pane } => {
                self.places.close();
                self.bring_to_front(project, pane);
                self.settle();
            }
            Notified::Work { project, weave, item } => {
                self.team_act(TeamAct::Show { project, weave });
                self.team_act(TeamAct::Work(item));
            }
            Notified::Team { project, weave, id } => {
                self.team_act(TeamAct::Show { project, weave });
                self.team.notice = Some(id);
            }
        }
    }
}
