//! The tree: one-line rows of projects, agents and their work, each agent
//! led by its status shape, built over `weft_core::tree` and `weft_core::words`.

use std::path::{Path, PathBuf};

use weft_core::harness::Harnesses;
use weft_core::session::Mark;
use weft_core::sessions::State;
use weft_core::tree::{self, Agent, Project};
use weft_core::words;
use weft_core::work::Status;

use crate::action::{Focus, TreeAct, WindowAct};
use crate::gpui::{Element, div, edge_bar, input_el, palette, span};

/// A project as the tree lists it, and the folder it is.
#[derive(Debug, Clone)]
pub struct Listed {
    pub root: PathBuf,
    pub project: Project,
    /// Where the project sends its acts, as `(act, harness)`; none when it
    /// sets none.
    pub routes: Vec<(&'static str, String)>,
}

/// Which row in the `Tree` is currently selected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TreeSelection {
    Project { project: PathBuf },
    Agent { project: PathBuf, session: String },
}

pub struct TreeProps<'a> {
    pub projects: &'a [Listed],
    pub selection: Option<&'a TreeSelection>,
    pub search_query: &'a str,
    /// The search field has the keyboard.
    pub searching: bool,
    pub harnesses: &'a Harnesses,
    pub turbo: bool,
    pub clients: &'a [crate::daemon::ProjectClient],
    /// The project whose row's ⋯ is open.
    pub project_menu: Option<&'a Path>,
    /// The team open, or New team.
    pub team: TeamShown<'a>,
    /// The tab in front: its project and pane. The team whose pane it is has
    /// its row highlighted.
    pub front: Option<(&'a Path, u32)>,
}

/// What TEAMS shows as open: a team of a project, or New team in it (no
/// team).
#[derive(Debug, Clone, Copy, Default)]
pub struct TeamShown<'a> {
    pub project: Option<&'a Path>,
    pub weave: Option<&'a str>,
}

/// The list beside the workspace: a column that scrolls.
pub(crate) fn side(layer: &str) -> Element {
    div()
        .layer(layer)
        .w(340)
        .shrink_0()
        .self_stretch()
        .flex_col()
        .items_start()
        .style("min-height", "0")
        .style("overflow-y", "auto")
        .style("overflow-x", "hidden")
        .border_right(palette::LINE)
}

/// The list of projects: each with its agents, teams and History, or, while
/// something is searched, what it finds in each.
pub fn render_tree(props: &TreeProps) -> Element {
    let tree_el = side("tree").child(search_box(
        props.search_query,
        props.searching,
        words::word("tree.search_placeholder"),
    ));
    let q = props.search_query.trim();
    if !q.is_empty() {
        return tree_el.children(search_rows(props, q));
    }
    tree_el.children(props.projects.iter().flat_map(|listed| project_rows(props, listed)))
}

/// A project's own agents and teams, and what its daemon says of it.
struct Within<'a> {
    client: Option<&'a crate::daemon::ProjectClient>,
    /// Its agents that are no team's.
    agents: Vec<&'a Agent>,
    teams: Vec<(&'a crate::team::TeamView, crate::team::Team)>,
    turbo: bool,
    zone: i64,
}

impl<'a> Within<'a> {
    fn of(props: &TreeProps<'a>, listed: &'a Listed) -> Self {
        let client = props.clients.iter().find(|c| c.root == listed.root);
        let views = client.map(|c| &c.weaves[..]).unwrap_or_default();
        let (turbo, zone) = client.map_or((props.turbo, 0), |c| (c.turbo, c.zone));
        let agents = listed.project.agents.rows.iter().filter(|a| !in_team(views, a)).collect();
        Within { client, agents, teams: teams_of(views, zone), turbo, zone }
    }

    fn agent_rows(&self, props: &TreeProps, root: &Path) -> Vec<Element> {
        let row = |a: &&Agent| agent_row(props, root, self.client, a, self.turbo, self.zone);
        self.agents.iter().map(row).collect()
    }

    /// The team alone: its lead, agents and coach, and how each stands, are on
    /// its page.
    fn team_rows(&self, props: &TreeProps, root: &Path) -> Vec<Element> {
        self.teams.iter().map(|(view, team)| team_row(props, root, view, team)).collect()
    }
}

/// What `q` finds, by project; or that it finds nothing.
fn search_rows(props: &TreeProps, q: &str) -> Vec<Element> {
    let low = q.to_lowercase();
    let mut rows = Vec::new();
    for listed in props.projects {
        let mut found = Within::of(props, listed);
        found.agents.retain(|a| tree::agent_matches(a, q));
        found.teams.retain(|(_, t)| t.title.to_lowercase().contains(&low));
        let total = found.agents.len() + found.teams.len();
        if total == 0 {
            continue;
        }
        rows.push(render_search_project_row(&listed.project, total));
        if !found.agents.is_empty() {
            rows.push(section("section AGENTS", words::word("tree.agents")));
        }
        rows.extend(found.agent_rows(props, &listed.root));
        if !found.teams.is_empty() {
            rows.push(section("section TEAMS", words::word("team.teams")));
        }
        rows.extend(found.team_rows(props, &listed.root));
    }
    if rows.is_empty() {
        rows.push(
            div()
                .layer("search empty")
                .self_stretch()
                .pad(16, 16)
                .font_size(13)
                .color(palette::MUTED)
                .text(words::fill("tree.search_none", &[("q", q)])),
        );
    }
    rows
}

/// A project's rows: itself and, unfolded, its agents, its teams and its
/// History.
fn project_rows(props: &TreeProps, listed: &Listed) -> Vec<Element> {
    let (root, proj) = (&listed.root, &listed.project);
    let selected = props.selection == Some(&TreeSelection::Project { project: root.clone() });
    let mut rows = vec![project_head(props, listed, selected)];
    if selected && !listed.routes.is_empty() {
        rows.push(routing_line(&listed.routes));
    }
    if proj.folded {
        return rows;
    }
    let within = Within::of(props, listed);
    if within.client.is_some_and(|c| c.preparing().is_some()) {
        rows.push(render_preparing());
    } else if let Some(needs) = &proj.setup {
        rows.push(render_setup_checklist(needs));
    }
    rows.push(section("section AGENTS", words::word("tree.agents")));
    if within.agents.is_empty() {
        let none = div().font_size(12).color(palette::MUTED);
        rows.push(
            row("row no agents", 36, 32, false).child(none.text(words::word("tree.no_agents"))),
        );
    }
    rows.extend(within.agent_rows(props, root));
    rows.push(section("section TEAMS", words::word("team.teams")));
    rows.extend(within.team_rows(props, root));
    let new = props.team.project == Some(root.as_path()) && props.team.weave.is_none();
    rows.push(
        row("row new team", 40, 16, new)
            .on_click(crate::action::TeamAct::New(root.clone()))
            .child(div().font_size(13).color(palette::BLUE_BORDER).text(words::word("team.new"))),
    );
    rows.push(section("section HISTORY", words::word("past.section")));
    rows.push(
        row("row history", 36, 32, false)
            .on_click(TreeAct::History(root.clone()))
            .child(div().font_size(12).color(palette::BLUE_BORDER).text(words::word("past.open"))),
    );
    rows
}

/// A project's own row, its menu under its ⋯ while that is open.
fn project_head(props: &TreeProps, listed: &Listed, selected: bool) -> Element {
    let (root, proj) = (&listed.root, &listed.project);
    let head = render_project_row(root, proj, selected);
    if props.project_menu != Some(root.as_path()) {
        return head;
    }
    // Over the rows below, under the row's ⋯.
    div()
        .self_stretch()
        .style("position", "relative")
        .child(head)
        .child(render_project_menu(root, &proj.name))
}

/// Selected, a project says where it sends its acts, in plain words.
fn routing_line(routes: &[(&'static str, String)]) -> Element {
    let said: Vec<String> = routes
        .iter()
        .map(|(act, h)| words::fill(&format!("desktop.routes.{act}"), &[("harness", h)]))
        .collect();
    div()
        .layer("routing line")
        .self_stretch()
        .style("padding", "6px 16px 6px 32px")
        .border_bottom(palette::LINE)
        .font_size(12)
        .color(palette::MUTED)
        .text(format!("{}.", said.join("; ")))
}

/// The search field at the top of the sidebar, saying `placeholder` while empty.
pub(crate) fn search_box(query: &str, searching: bool, placeholder: &str) -> Element {
    let active = !query.trim().is_empty() || searching;
    let mut box_el = div()
        .layer("search")
        .self_stretch()
        .h(38)
        .shrink_0()
        .flex_row()
        .gap(8)
        .items_center()
        .pad(0, 16)
        .bg(palette::SURFACE_ALT)
        .border_bottom(if active { palette::BLUE_BORDER } else { palette::LINE })
        .on_click(WindowAct::Focus(Focus::Search))
        .font_size(13)
        .color(if active { palette::TEXT } else { palette::DIM })
        .child(span("⌕").shrink_0().font_mono().color(palette::MUTED))
        .child(
            input_el(Focus::Search)
                .flex_1()
                .style("white-space", "nowrap")
                .style("overflow", "hidden")
                .placeholder(placeholder)
                .text(query.to_string())
                .font_size(16)
                .color(palette::TEXT),
        );

    if !query.trim().is_empty() {
        box_el = box_el.child(
            span("✕")
                .layer("clear search")
                .on_click(TreeAct::ClearSearch)
                .shrink_0()
                .color(palette::MUTED),
        );
    }
    box_el
}

/// A tree row: one line, `indent` from the left, a line below it, and the
/// selection's fill and bar when it is selected.
pub(crate) fn row(layer: impl Into<String>, height: u32, indent: u32, selected: bool) -> Element {
    let mut el = div()
        .layer(layer)
        .self_stretch()
        .shrink_0()
        .h(height)
        .flex_row()
        .gap(10)
        .items_center()
        .style("overflow", "hidden")
        .border_bottom(palette::LINE);
    el = el.style("padding", format!("0 16px 0 {indent}px"));
    if selected {
        el = el.style("position", "relative").bg(palette::SELECTED_BG).child(edge_bar(
            "left",
            3,
            palette::BLUE_BORDER,
        ));
    }
    el
}

/// One line of text that ends in an ellipsis when it does not fit.
pub(crate) fn line(t: impl Into<String>) -> Element {
    div()
        .style("white-space", "nowrap")
        .style("overflow", "hidden")
        .style("text-overflow", "ellipsis")
        .text(t)
}

fn caret(folded: bool) -> &'static str {
    if folded { "▸" } else { "▾" }
}

fn render_search_project_row(proj: &Project, matches: usize) -> Element {
    div()
        .layer(format!("row {}", proj.name))
        .self_stretch()
        .shrink_0()
        .h(46)
        .flex_row()
        .gap(10)
        .pad(0, 16)
        .items_center()
        .child(div().font_size(13).color(palette::MUTED).text("▾"))
        .child(div().flex_1().font_weight(600).font_size(15).text(proj.name.clone()))
        .child(
            div()
                .font_size(12)
                .color(palette::MUTED)
                .text(words::fill("tree.match", &[("n", &matches.to_string())])),
        )
}

fn render_project_row(root: &Path, proj: &Project, selected: bool) -> Element {
    let mut el = row(format!("row {}", proj.name), 40, 16, selected)
        .on_click(TreeAct::SelectProject(root.to_path_buf()))
        .child(
            div()
                .on_click(TreeAct::ToggleProject(root.to_path_buf()))
                .font_size(12)
                .color(palette::MUTED)
                .text(caret(proj.folded)),
        )
        .child(div().flex_1().font_weight(600).font_size(14).text(proj.name.clone()));
    // Folded, a project still says what waits in it.
    if proj.folded && proj.needs > 0 {
        el = el.child(
            div().font_mono().font_size(11).color(palette::AMBER).text(format!("■ {}", proj.needs)),
        );
    }
    el = el.child(
        div()
            .layer(format!("more {}", proj.name))
            .role("button")
            .aria_label(words::fill("desktop.project.menu", &[("project", &proj.name)]))
            .on_click(TreeAct::ToggleProjectMenu(root.to_path_buf()))
            .flex_row()
            .pad(2, 7)
            .bg(palette::SURFACE)
            .border(palette::LINE)
            .font_mono()
            .font_size(13)
            .color(palette::MUTED)
            .text("⋯"),
    );
    el = el.child(
        div()
            .layer(format!("plus {}", proj.name))
            .role("button")
            .aria_label(words::fill("web.start.in", &[("project", &proj.name)]))
            .on_click(TreeAct::NewAgent(root.to_path_buf()))
            .flex_row()
            .pad(2, 7)
            .bg(palette::SURFACE)
            .border(palette::LINE)
            .font_mono()
            .font_size(13)
            .color(palette::MUTED)
            .text("+"),
    );
    if selected {
        el = el.child(
            div()
                .layer(format!("close {}", proj.name))
                .role("button")
                .aria_label(words::word("act.close"))
                .on_click(TreeAct::CloseProject(root.to_path_buf()))
                .font_size(13)
                .color(palette::DIM)
                .text("⌫"),
        );
    }
    el
}

/// A project row's ⋯: closing it.
fn render_project_menu(root: &Path, name: &str) -> Element {
    let close = div()
        .layer("project menu Close")
        .on_click(TreeAct::CloseProject(root.to_path_buf()))
        .self_stretch()
        .pad(9, 14)
        .font_size(13)
        .text(words::fill("desktop.project.menu_close", &[("project", name)]));
    div()
        .layer("project menu")
        .style("position", "absolute")
        .style("top", "30px")
        .style("right", "16px")
        .style("z-index", "1")
        .w(200)
        .flex_col()
        .bg(palette::SURFACE_ALT)
        .border(palette::LINE)
        .panel_corners()
        .child(close)
}

/// The folder being made ready, in the checklist's place.
fn render_preparing() -> Element {
    div()
        .layer("preparing")
        .self_stretch()
        .style("padding", "8px 16px 8px 32px")
        .child(crate::waiting::busy_line(words::word("tree.preparing"), palette::BLUE_BORDER))
}

fn render_setup_checklist(needs: &weft_core::workspace::Needs) -> Element {
    let mut el = div()
        .layer("setup checklist")
        .self_stretch()
        .flex_col()
        .gap(4)
        .pad(8, 32)
        .font_size(12)
        .color(palette::MUTED)
        .child(div().font_weight(600).color(palette::AMBER).text(words::word("tree.not_set_up")));
    for line in needs.lines() {
        let text = match line.how() {
            Some(how) => format!("{} {} ({how})", line.mark, line.say()),
            None => format!("{} {}", line.mark, line.say()),
        };
        el = el.child(div().text(text));
    }
    el
}

pub(crate) fn section(layer: &str, title: &str) -> Element {
    div()
        .layer(layer)
        .self_stretch()
        .shrink_0()
        .h(22)
        .flex_row()
        .items_center()
        .style("padding", "0 16px 0 32px")
        .bg(palette::SURFACE_ALT)
        .border_bottom(palette::LINE)
        .child(div().font_mono().font_weight(600).font_size(10).color(palette::DIM).text(title))
}

/// A project's teams, each with the daemon's view of it.
pub(crate) fn teams_of(
    views: &[crate::team::TeamView],
    zone: i64,
) -> Vec<(&crate::team::TeamView, crate::team::Team)> {
    let now = now_millis();
    views.iter().map(|v| (v, crate::team::Team::of(v, &|_| None, now, zone))).collect()
}

/// Selected while its page is open, or a pane of one of its agents is.
fn team_row(
    props: &TreeProps,
    root: &Path,
    view: &crate::team::TeamView,
    team: &crate::team::Team,
) -> Element {
    let front =
        props.front.filter(|(p, _)| *p == root).is_some_and(|(_, p)| of_team(view, team, p));
    let open = props.team.project == Some(root) && props.team.weave == Some(team.name.as_str());
    let lost = props.clients.iter().any(|c| c.root == root && c.lost.is_some());
    let zone = props.clients.iter().find(|c| c.root == root).map_or(0, |c| c.zone);
    render_team_row(root, view, team, (front || open, lost), zone)
}

/// A team's row: ● working or testing, ■ waiting for the person (its lead
/// gone, or held), ◌ stopping, □ stopped, ○ a draft; then a draft or its
/// test round, how many things wait for the person, or how it stands.
fn render_team_row(
    project: &Path,
    view: &crate::team::TeamView,
    team: &crate::team::Team,
    (selected, lost): (bool, bool),
    zone: i64,
) -> Element {
    use crate::team::Standing;
    use weft_core::weave::state::{CardKind, MakingKind};
    // A team not on yet, its test round running.
    let trial = view.test.is_some() && !team.running;
    let stopped = team.draft || team.standing == Standing::Stopped;
    let (shape, colour) = match team.standing {
        _ if lost && !stopped => shape(Mark::Unknown),
        _ if trial => ("●", palette::TEAL),
        Standing::Working => ("●", palette::TEAL),
        Standing::Ready => ("○", palette::TEAL),
        Standing::WaitsForYou | Standing::Held => ("■", palette::AMBER),
        Standing::Stopping => ("◌", palette::MUTED),
        Standing::Stopped if team.draft => ("○", palette::DIM),
        Standing::Stopped => shape(Mark::Ended),
    };
    let changing = view.making.as_ref().is_some_and(|m| m.kind == MakingKind::Change);
    let coaching = view.coach.as_ref().is_some_and(|c| c.round);
    // An agent of it that asks, until the person has read it.
    let asks = view.cards.iter().filter(|c| c.kind == CardKind::AsksYou && !c.read).count();
    let (said, said_colour) = match (team.needs, team.running) {
        _ if lost && !stopped => (words::word("session.unknown").to_string(), palette::DIM),
        _ if team.draft && !trial => (words::word("team.draft").to_string(), palette::DIM),
        _ if trial => (words::word("team.testing").to_string(), palette::DIM),
        (n, _) if n + asks > 0 => (format!("■ {}", n + asks), palette::AMBER),
        _ if team.standing == Standing::Stopping => {
            (words::word("team.stopping").to_string(), palette::DIM)
        }
        _ if changing => (words::word("team.changing").to_string(), palette::DIM),
        _ if coaching => (words::word("team.coaching").to_string(), palette::DIM),
        // Ready: when it runs next, if a trigger runs it.
        _ if team.standing == Standing::Ready => (
            team.next.map(|n| clock(n, zone)).unwrap_or_default(),
            if selected { palette::TEAL } else { palette::DIM },
        ),
        (_, true) => (
            words::word("team.working").to_string(),
            if selected { palette::TEAL } else { palette::DIM },
        ),
        _ => (words::word("team.stopped").to_string(), palette::DIM),
    };
    row(format!("row team {}", team.name), 40, 16, selected)
        .on_click(crate::action::TeamAct::Show {
            project: project.to_path_buf(),
            weave: team.name.clone(),
        })
        .child(div().shrink_0().font_mono().font_size(11).color(colour).text(shape))
        .child(
            line(team.title.clone())
                .flex_1()
                .font_size(13)
                .font_weight(if selected { 600 } else { 400 })
                .color(palette::TEXT),
        )
        .child(div().shrink_0().font_mono().font_size(11).color(said_colour).text(said))
}

/// Whether `pane` is one of a team's: its lead's, an agent's or its coach's.
fn of_team(view: &crate::team::TeamView, team: &crate::team::Team, pane: u32) -> bool {
    team.rows.lines.iter().any(|l| l.pane == Some(pane))
        || team.rows.panes.iter().any(|p| p.pane == pane)
        || team.coach.as_ref().is_some_and(|c| c.pane == Some(pane))
        || crate::team::pane_of(std::slice::from_ref(view), pane).is_some()
}

/// An agent in a team's pane: its team's, shown on the team's page, not in
/// AGENTS.
pub(crate) fn in_team(views: &[crate::team::TeamView], a: &Agent) -> bool {
    a.pane.is_some_and(|p| crate::team::pane_of(views, p).is_some())
}

/// The shape a session's state is shown by, and its colour.
pub fn shape(mark: Mark) -> (&'static str, &'static str) {
    match mark {
        Mark::Works => ("●", palette::TEAL),
        Mark::Needs => ("■", palette::AMBER),
        Mark::Idle => ("○", palette::TEAL),
        Mark::Ended => ("□", palette::DIM),
        Mark::Unknown => ("?", palette::DIM),
    }
}

/// An agent's row: its shape and name, the latest message's words, else its
/// harness; then its harness, how it stands and when.
fn agent_row(
    props: &TreeProps,
    project: &Path,
    client: Option<&crate::daemon::ProjectClient>,
    a: &Agent,
    turbo: bool,
    zone: i64,
) -> Element {
    let selected = match props.front {
        Some((root, pane)) => root == project && a.pane == Some(pane),
        // A team's page is open: its own row is the one selected.
        None if props.team.weave.is_some() => false,
        None => {
            props.selection
                == Some(&TreeSelection::Agent {
                    project: project.to_path_buf(),
                    session: a.session.clone(),
                })
        }
    };
    let layer_name = match &a.title {
        Some(t) => format!("row agent {} {t}", a.harness),
        None => format!("row agent {}", a.harness),
    };
    let held = client.and_then(|c| {
        let pane = a.pane.filter(|p| a.state == State::Running || c.agent(*p).is_some())?;
        c.stands(pane)
    });
    let time = match a.at {
        at if at > 0 => weft_core::sessions::day_time(at, now_millis(), zone),
        _ => String::new(),
    };
    let lost = client.is_some_and(|c| c.lost.is_some());
    let (mark, stands) = held.unwrap_or_else(|| {
        let (mark, key) = match a.state {
            State::Ended => (Mark::Ended, "state.ended"),
            State::Running if lost => (Mark::Unknown, "session.unknown"),
            State::Running if weft_core::turns::is_asking(a.turn) => (Mark::Needs, "turn.waiting"),
            State::Running => (Mark::Works, "state.running"),
            _ => (Mark::Unknown, "session.unknown"),
        };
        (mark, words::word(key).to_string())
    });
    let (mark, colour) = shape(mark);
    let running = a.state == State::Running;
    let name_colour = match (&a.title, running) {
        (_, true) => palette::TEXT,
        (Some(_), false) => palette::MUTED,
        (None, false) => palette::DIM,
    };
    let name = line(a.title.clone().unwrap_or_else(|| a.called.clone()))
        .layer("agent name")
        .font_size(13)
        .style("line-height", "18px")
        .font_weight(if selected { 600 } else { 400 })
        .color(name_colour);
    let first = div().self_stretch().flex_row().gap(6).items_center().child(name).children(
        (turbo && running).then(|| div().shrink_0().font_size(11).color(palette::AMBER).text("⚡")),
    );
    let app = a.title.is_some().then(|| a.called.clone());
    let about: Vec<String> =
        app.into_iter().chain([stands, time]).filter(|t| !t.is_empty()).collect();
    let about =
        line(about.join(" · ")).layer("agent about").font_mono().font_size(11).color(palette::DIM);
    row(layer_name, 52, 32, selected)
        .style("align-items", "flex-start")
        .style("padding", "8px 16px 8px 32px")
        .gap(8)
        .on_click(TreeAct::SelectAgent {
            project: project.to_path_buf(),
            session: a.session.clone(),
            pane: a.pane,
        })
        .child(
            div()
                .shrink_0()
                .w(10)
                .font_mono()
                .font_size(11)
                .style("line-height", "20px")
                .color(colour)
                .text(mark),
        )
        .child(div().flex_1().style("min-width", "0").flex_col().gap(3).child(first).child(about))
}

/// What ends the earlier sessions read a page at a time: why a read failed,
/// or "Show N more" while some are not shown.
pub(crate) fn earlier_more(root: &Path, pages: &crate::earlier::Pages) -> Vec<Element> {
    let mut out = Vec::new();
    if let Some(why) = &pages.failed {
        let again = TreeAct::EarlierAgain(root.to_path_buf());
        out.push(div().self_stretch().style("padding", "8px 16px 8px 32px").child(
            crate::waiting::failed(crate::waiting::could_not_read(why), Some(again.into())),
        ));
    }
    let more = pages.more_count();
    if more == 0 {
        // The first page still coming: a dot breathes where it will be.
        if pages.asking() && pages.rows.is_empty() {
            out.push(row("row earlier reading", 32, 32, false).child(crate::waiting::dot()));
        }
        return out;
    }
    let shown = words::fill(
        "tree.earlier_shown",
        &[("shown", &words::count(pages.rows.len())), ("total", &words::count(pages.total))],
    );
    let busy = pages.asking().then(crate::waiting::dot);
    let said = words::fill("tree.earlier_more", &[("n", &words::count(more))]);
    out.push(
        row("row earlier more", 32, 32, false)
            .on_click(TreeAct::MoreEarlier(root.to_path_buf()))
            .children(busy)
            .child(div().flex_1().font_size(12).color(palette::BLUE_BORDER).text(said))
            .child(div().shrink_0().font_mono().font_size(11).color(palette::DIM).text(shown)),
    );
    out
}

/// What time it is, in milliseconds since the epoch.
pub(crate) fn now_millis() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

/// The colour a unit's status is said in.
pub fn status_colour(s: &Status) -> &'static str {
    match s {
        Status::Asking | Status::Asked => palette::MUTED,
        Status::Judging => palette::BLUE_BORDER,
        Status::Evaluated { .. } => palette::AMBER,
        Status::Sealed { .. } => palette::DIM,
    }
}

/// A time of day, `HH:MM`, at the Mac's distance from UTC; nothing when no
/// time was given.
pub fn clock(ms: i64, zone: i64) -> String {
    if ms <= 0 {
        return String::new();
    }
    let total_mins = ((ms + zone) / 60_000).rem_euclid(24 * 60);
    format!("{:02}:{:02}", total_mins / 60, total_mins % 60)
}
