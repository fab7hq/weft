//! The tree: one-line rows of projects, agents and their work, each agent
//! led by its status shape, built over `weft_core::tree` and `weft_core::words`.

use std::path::{Path, PathBuf};

use weft_core::harness::Harnesses;
use weft_core::sessions::State;
use weft_core::tree::{self, Agent, Project, WorkRow};
use weft_core::turns;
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
    /// Every unit of work's row, folded away or not: what an act on one
    /// says when it cannot run.
    pub work: Vec<tree::WorkRow>,
}

impl Listed {
    /// A unit of work's row, by its root Ask, whatever the tree folds.
    pub fn work_row(&self, unit: &str) -> Option<&tree::WorkRow> {
        self.work.iter().find(|w| w.unit == unit)
    }
}

/// Which row in the `Tree` is currently selected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TreeSelection {
    Project {
        project: PathBuf,
    },
    Agent {
        project: PathBuf,
        session: String,
    },
    EarlierSessions {
        project: PathBuf,
    },
    /// A unit of work, by its root Ask.
    Work {
        project: PathBuf,
        unit: String,
    },
    SealedEarlier {
        project: PathBuf,
    },
}

pub struct TreeProps<'a> {
    pub projects: &'a [Listed],
    pub selection: Option<&'a TreeSelection>,
    pub search_query: &'a str,
    /// The search field has the keyboard.
    pub searching: bool,
    pub plus_popover_project: Option<&'a Path>,
    pub harnesses: &'a Harnesses,
    pub turbo: bool,
    pub unfolded_earlier: &'a std::collections::HashSet<PathBuf>,
    pub clients: &'a [crate::daemon::ProjectClient],
    /// The project whose row's ⋯ is open.
    pub project_menu: Option<&'a Path>,
    /// Done in the tree's place: its project and rows, when open.
    pub done: Option<(PathBuf, Vec<weft_core::done::Done>)>,
    /// The team open, or New team.
    pub team: TeamShown<'a>,
    /// The tab in front: its project and pane. A team's row of that pane is
    /// the one highlighted.
    pub front: Option<(&'a Path, u32)>,
}

/// What TEAMS shows as open: a team of a project, or New team in it (no
/// team).
#[derive(Debug, Clone, Copy, Default)]
pub struct TeamShown<'a> {
    pub project: Option<&'a Path>,
    pub weave: Option<&'a str>,
}

/// Render the `380px` left `Tree` panel.
pub fn render_tree(props: &TreeProps) -> Element {
    if let Some((root, rows)) = &props.done {
        return render_done(root, rows, props);
    }
    let mut tree_el = div()
        .layer("tree")
        .w(340)
        .shrink_0()
        .self_stretch()
        .flex_col()
        .items_start()
        .style("min-height", "0")
        .style("overflow-y", "auto")
        .style("overflow-x", "hidden")
        .border_right(palette::LINE)
        .child(render_search_box(props.search_query, props.searching));

    let q = props.search_query.trim();
    if !q.is_empty() {
        let mut any_match = false;
        for Listed { root, project: proj, .. } in props.projects {
            let client = props.clients.iter().find(|c| c.root == *root);
            let views = client.map(|c| &c.weaves[..]).unwrap_or_default();
            let matching_agents: Vec<&Agent> = proj
                .agents
                .rows
                .iter()
                .filter(|a| tree::agent_matches(a, q) && !in_team(views, a))
                .collect();
            // The earlier sessions the daemon found, among them all.
            let found = client.and_then(|c| c.earlier_found.as_ref()).filter(|f| f.q == q);
            let found_total = found.map_or(0, |f| f.total);
            let matching_asks: Vec<&WorkRow> =
                proj.work.units.iter().filter(|w| tree::work_matches(w, q)).collect();
            let total = matching_agents.len() + found_total + matching_asks.len();
            if total == 0 {
                continue;
            }
            any_match = true;
            let turbo = client.map_or(props.turbo, |c| c.turbo);
            let zone = client.map_or(0, |c| c.zone);
            tree_el = tree_el.child(render_search_project_row(proj, total));
            if !matching_agents.is_empty() || found_total > 0 {
                tree_el = tree_el
                    .child(render_section_header("section AGENTS", words::word("tree.agents")));
                for a in matching_agents {
                    let selected = props.selection
                        == Some(&TreeSelection::Agent {
                            project: root.clone(),
                            session: a.session.clone(),
                        });
                    tree_el =
                        tree_el.child(render_agent_row(root, a, selected, turbo, zone, false));
                }
                if let Some(found) = found {
                    tree_el = render_earlier_pages(tree_el, root, found, props.selection, zone);
                }
            }
            if !matching_asks.is_empty() {
                tree_el =
                    tree_el.child(render_section_header("section WORK", words::word("tree.work")));
                for ask in matching_asks {
                    let selected = props.selection
                        == Some(&TreeSelection::Work {
                            project: root.clone(),
                            unit: ask.unit.clone(),
                        });
                    let doing = client.and_then(|c| c.row_doing(&ask.unit));
                    tree_el = tree_el.child(render_work_row(root, ask, selected, doing, None));
                }
            }
        }
        // The earlier sessions still searched: not "nothing matches" yet.
        let searching = props.clients.iter().any(|c| {
            c.earlier_found.as_ref().is_some_and(|f| f.q == q && f.asking() && f.rows.is_empty())
        });
        if searching {
            tree_el =
                tree_el.child(div().layer("search searching").self_stretch().pad(16, 16).child(
                    crate::waiting::busy_line(words::word("wait.searching"), palette::MUTED),
                ));
        } else if !any_match {
            tree_el = tree_el.child(
                div()
                    .layer("search empty")
                    .self_stretch()
                    .pad(16, 16)
                    .font_size(13)
                    .color(palette::MUTED)
                    .text(words::fill("tree.search_none", &[("q", q)])),
            );
        }
        return tree_el;
    }

    for Listed { root, project: proj, routes, .. } in props.projects {
        let proj_selected =
            props.selection == Some(&TreeSelection::Project { project: root.clone() });
        let mut head = render_project_row(root, proj, proj_selected);
        if props.project_menu == Some(root.as_path()) {
            // Over the rows below, under the row's ⋯.
            head = div()
                .self_stretch()
                .style("position", "relative")
                .child(head)
                .child(render_project_menu(root, &proj.name));
        }
        tree_el = tree_el.child(head);
        // Selected, a project says where it sends its acts, in plain words.
        if proj_selected && !routes.is_empty() {
            let said: Vec<String> = routes
                .iter()
                .map(|(act, h)| words::fill(&format!("desktop.routes.{act}"), &[("harness", h)]))
                .collect();
            tree_el = tree_el.child(
                div()
                    .layer("routing line")
                    .self_stretch()
                    .style("padding", "6px 16px 6px 32px")
                    .border_bottom(palette::LINE)
                    .font_size(12)
                    .color(palette::MUTED)
                    .text(format!("{}.", said.join("; "))),
            );
        }
        if proj.folded {
            continue;
        }
        let client = props.clients.iter().find(|c| c.root == *root);
        if client.is_some_and(|c| c.preparing().is_some()) {
            tree_el = tree_el.child(render_preparing());
        } else if let Some(needs) = &proj.setup {
            tree_el = tree_el.child(render_setup_checklist(needs));
        }

        let turbo = client.map_or(props.turbo, |c| c.turbo);
        let zone = client.map_or(0, |c| c.zone);
        tree_el = tree_el.child(render_section_header("section TEAMS", words::word("team.teams")));
        let here = props.team.project == Some(root.as_path());
        let views = client.map(|c| &c.weaves[..]).unwrap_or_default();
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as i64);
        let teams: Vec<crate::team::Team> =
            views.iter().map(|v| crate::team::Team::of(v, &|_| None, now, zone)).collect();
        for (view, team) in views.iter().zip(&teams) {
            let selected = here && props.team.weave == Some(team.name.as_str());
            tree_el = tree_el.child(render_team_row(root, view, team, selected));
            let front = props.front.filter(|(p, _)| *p == root.as_path()).map(|(_, pane)| pane);
            tree_el = tree_el.children(render_team_agent_rows(root, team, proj, front));
        }
        let new_selected = here && props.team.weave.is_none();
        tree_el = tree_el.child(
            row("row new team", 36, 32, new_selected)
                .on_click(crate::action::TeamAct::New(root.clone()))
                .child(
                    div().font_size(13).color(palette::BLUE_BORDER).text(words::word("team.new")),
                ),
        );
        tree_el =
            tree_el.child(render_section_header("section AGENTS", words::word("tree.agents")));
        for a in proj.agents.rows.iter().filter(|a| !in_team(views, a)) {
            let selected = props.selection
                == Some(&TreeSelection::Agent {
                    project: root.clone(),
                    session: a.session.clone(),
                });
            tree_el = tree_el.child(render_agent_row(root, a, selected, turbo, zone, false));
        }
        if proj.agents.earlier > 0 {
            let earlier_unfolded = props.unfolded_earlier.contains(root);
            if !earlier_unfolded {
                let earlier_label = if proj.agents.earlier == 1 {
                    format!("{} ›", words::word("tree.earlier_one"))
                } else {
                    format!(
                        "{} ›",
                        words::fill("tree.earlier", &[("n", &words::count(proj.agents.earlier))])
                    )
                };
                tree_el = tree_el.child(
                    div()
                        .layer("row earlier sessions")
                        .on_click(TreeAct::OpenEarlier(root.clone()))
                        .self_stretch()
                        .shrink_0()
                        .h(30)
                        .flex_row()
                        .style("padding", "0 16px 0 32px")
                        .items_center()
                        .border_bottom(palette::LINE)
                        .child(div().font_size(12).color(palette::BLUE_BORDER).text(earlier_label)),
                );
            } else {
                tree_el = tree_el.child(
                    div()
                        .layer("row earlier sessions")
                        .on_click(TreeAct::OpenEarlier(root.clone()))
                        .self_stretch()
                        .shrink_0()
                        .h(36)
                        .flex_row()
                        .gap(10)
                        .style("padding", "0 16px 0 32px")
                        .items_center()
                        .justify_between()
                        .border_bottom(palette::LINE)
                        .child(div().font_size(12).color(palette::BLUE_BORDER).text(format!(
                            "{} {}",
                            caret(false),
                            words::word("tree.earlier_title")
                        )))
                        .child(
                            div()
                                .shrink_0()
                                .font_mono()
                                .font_size(11)
                                .color(palette::DIM)
                                .text(words::count(proj.agents.earlier)),
                        ),
                );
                if let Some(client) = client {
                    tree_el = render_earlier_pages(
                        tree_el,
                        root,
                        &client.earlier_rows,
                        props.selection,
                        zone,
                    );
                }
            }
        }

        tree_el = tree_el.child(render_section_header("section WORK", words::word("tree.work")));

        for w in &proj.work.units {
            let selected = props.selection
                == Some(&TreeSelection::Work { project: root.clone(), unit: w.unit.clone() });
            let doing = client.and_then(|c| c.row_doing(&w.unit));
            let of_team = teams.iter().find_map(|t| {
                t.work.iter().find(|i| i.item == w.unit).map(|i| (t.title.as_str(), i))
            });
            tree_el = tree_el.child(render_work_row(root, w, selected, doing, of_team));
        }
        if proj.work.earlier > 0 {
            let selected =
                props.selection == Some(&TreeSelection::SealedEarlier { project: root.clone() });
            tree_el = tree_el.child(
                row("row sealed earlier", 36, 32, selected)
                    .on_click(TreeAct::OpenDone(root.to_path_buf()))
                    .child(div().font_size(12).color(palette::BLUE_BORDER).text(format!(
                        "{} ›",
                        words::fill(
                            "tree.sealed_earlier",
                            &[("n", &proj.work.earlier.to_string())]
                        )
                    ))),
            );
        }
    }

    tree_el
}

/// The `+` popover: a new agent of each harness in this project, in one click.
/// A harness that is not ready (`not_ready` says why, as a words key) is
/// listed greyed, with why, and starts nothing.
pub fn render_plus_popover(
    root: &Path,
    harnesses: &Harnesses,
    turbo: bool,
    not_ready: &dyn Fn(&str) -> Option<&'static str>,
) -> Element {
    let project_name = crate::daemon::ProjectClient::name_of(root);
    let mut pop = div()
        .layer("plus popover")
        .style("position", "absolute")
        .style("top", "84px")
        .style("left", "190px")
        .w(210)
        .flex_col()
        .bg(palette::SURFACE_ALT)
        .border(palette::BLUE_BORDER)
        .panel_corners()
        .child(
            div()
                .pad(6, 12)
                .border_bottom(palette::LINE)
                .font_mono()
                .font_size(10)
                .font_weight(600)
                .color(palette::DIM)
                .text(
                    words::fill("desktop.plus.title", &[("project", &project_name)]).to_uppercase(),
                ),
        );

    // The first harness that can start is the one put forward.
    let first = harnesses.0.iter().position(|h| not_ready(h.name.as_str()).is_none());
    for (idx, h) in harnesses.0.iter().enumerate() {
        let mut row = div()
            .layer(format!("plus harness {}", h.name))
            .flex_row()
            .pad(8, 12)
            .items_center()
            .justify_between();
        if let Some(why) = not_ready(h.name.as_str()) {
            pop = pop.child(
                row.child(div().font_size(13).color(palette::DIM).text(h.title.clone())).child(
                    div()
                        .layer("plus harness not ready")
                        .font_size(11)
                        .color(palette::DIM)
                        .text(words::word(why)),
                ),
            );
            continue;
        }
        row = row
            .on_click(TreeAct::StartAgent { project: root.to_path_buf(), harness: h.name.clone() });
        if Some(idx) == first {
            row = row
                .style("position", "relative")
                .bg(palette::SELECTED_BG)
                .child(edge_bar("left", 2, palette::BLUE_BORDER))
                .child(
                    div()
                        .font_size(13)
                        .color(palette::BLUE_BORDER)
                        .font_weight(600)
                        .text(h.title.clone()),
                );
        } else {
            row = row.child(div().font_size(13).text(h.title.clone()));
        }
        if turbo {
            row = row.child(div().font_size(12).color(palette::AMBER).text("⚡"));
        }
        pop = pop.child(row);
    }

    pop
}

/// Done (17.18): every sealed unit of a project in the tree's place, parked
/// first, narrowed by the search; a row opens its unit on the right.
fn render_done(root: &Path, rows: &[weft_core::done::Done], props: &TreeProps) -> Element {
    let name = crate::daemon::ProjectClient::name_of(root);
    let mut el = div()
        .layer("sidebar Done")
        .w(340)
        .shrink_0()
        .self_stretch()
        .flex_col()
        .items_start()
        .style("min-height", "0")
        .style("overflow-y", "auto")
        .style("overflow-x", "hidden")
        .border_right(palette::LINE)
        .child(
            row("done head", 40, 16, false)
                .child(
                    span(format!("‹ {name}"))
                        .layer("done back")
                        .on_click(TreeAct::LeaveDone)
                        .font_size(13)
                        .color(palette::BLUE_BORDER),
                )
                .child(span(words::word("done.title")).font_weight(600).color(palette::TEXT)),
        )
        .child(search_box(props.search_query, props.searching, words::word("done.search")));
    for (parked, key) in [(true, "done.parked"), (false, "done.sealed")] {
        let mine: Vec<&weft_core::done::Done> =
            rows.iter().filter(|d| d.parked == parked).collect();
        if mine.is_empty() {
            continue;
        }
        el = el.child(render_section_header(key, words::word(key)));
        for d in mine {
            let selected = props.selection
                == Some(&TreeSelection::Work { project: root.to_path_buf(), unit: d.unit.clone() });
            el = el.child(render_done_row(root, d, selected));
        }
    }
    el
}

fn render_done_row(root: &Path, d: &weft_core::done::Done, selected: bool) -> Element {
    let found = d.report.map(|r| r.plain());
    let said = [Some(d.decision.as_str()), d.reason.as_deref(), found.as_deref()]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · ");
    row(format!("row done {}", d.title), 44, 32, selected)
        .on_click(TreeAct::SelectWork { project: root.to_path_buf(), unit: d.unit.clone() })
        .child(
            div()
                .flex_1()
                .style("min-width", "0")
                .flex_col()
                .gap(2)
                .child(
                    line(format!("{} · {}", d.title, d.harness)).font_size(13).color(palette::TEXT),
                )
                .child(line(said).font_mono().font_size(11).color(if d.parked {
                    palette::AMBER
                } else {
                    palette::MUTED
                })),
        )
}

fn render_search_box(query: &str, searching: bool) -> Element {
    search_box(query, searching, words::word("tree.search_placeholder"))
}

/// The search field at the top of the sidebar, saying `placeholder` while empty.
fn search_box(query: &str, searching: bool, placeholder: &str) -> Element {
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
                .font_size(13)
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
fn row(layer: impl Into<String>, height: u32, indent: u32, selected: bool) -> Element {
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
fn line(t: impl Into<String>) -> Element {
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
            .aria_label(words::fill("desktop.project.menu_settings", &[("project", &proj.name)]))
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
            .on_click(TreeAct::TogglePlus(root.to_path_buf()))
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

/// A project row's ⋯: its own settings, and closing it.
fn render_project_menu(root: &Path, name: &str) -> Element {
    let item = |layer: &str, act: TreeAct, text: String| {
        div()
            .layer(layer)
            .on_click(act)
            .self_stretch()
            .pad(9, 14)
            .font_size(13)
            .border_bottom(palette::LINE)
            .text(text)
    };
    div()
        .layer("project menu")
        .style("position", "absolute")
        .style("top", "30px")
        .style("right", "-34px")
        .style("z-index", "1")
        .w(200)
        .flex_col()
        .bg(palette::SURFACE_ALT)
        .border(palette::LINE)
        .panel_corners()
        .child(item(
            "project menu Settings",
            TreeAct::OpenProjectSettings(root.to_path_buf()),
            words::fill("desktop.project.menu_settings", &[("project", name)]),
        ))
        .child(item(
            "project menu Close",
            TreeAct::CloseProject(root.to_path_buf()),
            words::fill("desktop.project.menu_close", &[("project", name)]),
        ))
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

fn render_section_header(layer: &str, title: &str) -> Element {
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

/// A team's row: ● working or testing, ■ waiting for the person (its lead
/// gone, or held), ◌ stopping, ○ stopped or a draft; then a draft or its
/// test round, how many runs wait for review, else how many things need the
/// person, or how it stands.
fn render_team_row(
    project: &Path,
    view: &serde_json::Value,
    team: &crate::team::Team,
    selected: bool,
) -> Element {
    use crate::team::Standing;
    let (shape, colour) = match team.standing {
        Standing::Working => ("●", palette::TEAL),
        Standing::WaitsForYou | Standing::Held => ("■", palette::AMBER),
        Standing::Stopping => ("◌", palette::MUTED),
        Standing::Stopped => ("○", palette::DIM),
    };
    let changing = view["making"]["kind"] == "change";
    let trial = view["trial"] == true;
    let coaching = view["coach"]["round"] == true;
    let (said, said_colour) = match (team.needs, team.running) {
        _ if team.draft && !trial => (words::word("team.draft").to_string(), palette::DIM),
        _ if trial => (words::word("team.testing").to_string(), palette::DIM),
        _ if team.review > 0 => (format!("■ {}", team.review), palette::AMBER),
        (n, _) if n > 0 => (format!("■ {n}"), palette::AMBER),
        _ if team.standing == Standing::Stopping => {
            (words::word("team.stopping").to_string(), palette::DIM)
        }
        _ if changing => (words::word("team.changing").to_string(), palette::DIM),
        _ if coaching => (words::word("team.coaching").to_string(), palette::DIM),
        (_, true) => (
            words::word("team.working").to_string(),
            if selected { palette::TEAL } else { palette::DIM },
        ),
        _ => (words::word("team.stopped").to_string(), palette::DIM),
    };
    row(format!("row team {}", team.name), 36, 32, selected)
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

/// Under a team's row, its lead while its pane runs, and under the lead each
/// pane its agents work in, two copies of one agent both (card 20.13): the
/// work it is on, then its agent and where it stands; then its coach while
/// its pane runs (card 20.6). A click puts its pane in front; the row of the
/// pane in front, `front`, is highlighted.
fn render_team_agent_rows(
    project: &Path,
    team: &crate::team::Team,
    proj: &Project,
    front: Option<u32>,
) -> Vec<Element> {
    use crate::team::{Kind, Tone};
    let colour = |t: Tone| match t {
        Tone::Teal => palette::TEAL,
        Tone::Amber => palette::AMBER,
        _ => palette::DIM,
    };
    // Its mark, and the words after it.
    let split = |said: &str| -> (String, String) {
        let mark = said.chars().next().filter(|c| matches!(c, '●' | '○' | '■' | '✓'));
        let rest = said.trim_start_matches(['●', '○', '■', '✓']).trim_start();
        (mark.map_or_else(|| "●".to_string(), String::from), rest.to_string())
    };
    let two_lines = |layer: String,
                     indent: u32,
                     mark: (String, &'static str),
                     name: String,
                     about: String,
                     pane: u32| {
        let selected = front == Some(pane);
        let name = line(name).style("font-size", "12.5px").color(palette::TEXT);
        let text = div()
            .flex_1()
            .style("min-width", "0")
            .flex_col()
            .gap(2)
            .child(name.font_weight(if selected { 600 } else { 400 }))
            .child(line(about).font_mono().font_size(11).color(palette::DIM));
        row(layer, 52, indent, selected)
            .style("align-items", "flex-start")
            .style("padding", format!("8px 16px 8px {indent}px"))
            .on_click(crate::action::TeamAct::OpenPane { project: project.to_path_buf(), pane })
            .child(div().shrink_0().w(10).font_mono().font_size(11).color(mark.1).text(mark.0))
            .child(text)
    };
    let harness = |pane: u32| {
        proj.agents.rows.iter().find(|a| a.pane == Some(pane)).map(|a| a.harness.clone())
    };
    let mut rows = Vec::new();
    let lead = team.rows.lines.iter().find(|l| l.kind == Kind::Lead);
    let lead = lead.and_then(|l| Some((l, l.pane?)));
    if let Some((l, pane)) = lead {
        let (mark, said) = l.state.as_ref().map_or_else(Default::default, |(s, _)| split(s));
        let tone = l.state.as_ref().map_or(Tone::Teal, |(_, t)| *t);
        let about = [harness(pane), Some(said).filter(|s| !s.is_empty())].into_iter().flatten();
        let about = about.collect::<Vec<_>>().join(" · ");
        let mark = (if mark.is_empty() { "●".into() } else { mark }, colour(tone));
        rows.push(two_lines(
            format!("team agent {} {}", team.name, l.name),
            52,
            mark,
            l.name.clone(),
            about,
            pane,
        ));
    }
    let indent = if lead.is_some() { 72 } else { 52 };
    for p in &team.rows.panes {
        let (mark, said) = split(&p.state.0);
        let title = proj.work.units.iter().find(|w| w.unit == p.item).map(|w| w.title.clone());
        let name = title.unwrap_or_else(|| p.agent.clone());
        let about = format!("{} · {said}", p.agent);
        let layer = format!("team agent {} {} {}", team.name, p.agent, p.pane);
        rows.push(two_lines(layer, indent, (mark, colour(p.state.1)), name, about, p.pane));
    }
    let coach = team.coach.as_ref().and_then(|c| Some((c, c.pane?)));
    if let Some((c, pane)) = coach {
        let shown = team.rows.lines.iter().find(|l| l.kind == Kind::Coach);
        let state = shown.and_then(|l| l.state.as_ref());
        let (mark, said) = state.map_or_else(Default::default, |(s, _)| split(s));
        let said = c.state.clone().unwrap_or(said);
        let mark = if mark.is_empty() { "●".to_string() } else { mark };
        let selected = front == Some(pane);
        rows.push(
            row(format!("team agent {} {}", team.name, c.name), 30, 52, selected)
                .style("font-size", "12.5px")
                .on_click(crate::action::TeamAct::OpenPane { project: project.to_path_buf(), pane })
                .child(div().shrink_0().font_mono().font_size(10).color(palette::TEAL).text(mark))
                .child(line(c.name.clone()).flex_1().color(palette::TEXT))
                .child(div().shrink_0().font_mono().font_size(11).color(palette::DIM).text(said)),
        );
    }
    rows
}

/// An agent in a team's pane: it is under its team's row, not in AGENTS.
fn in_team(views: &[serde_json::Value], a: &Agent) -> bool {
    a.pane.is_some_and(|p| crate::team::pane_of(views, p).is_some())
}

/// The status an agent's row leads with: a circle while it runs, a square
/// while it needs you, a hollow square once it has ended.
pub fn status_shape(state: State, needs_you: bool) -> (&'static str, &'static str) {
    match (state, needs_you) {
        (State::Running, true) => ("■", palette::AMBER),
        (State::Running, _) => ("●", palette::TEAL),
        _ => ("□", palette::DIM),
    }
}

/// An agent's row (card 11.12): its status shape and name, the latest Ask's
/// title or its first prompt, else its harness; then its harness, state and
/// time.
fn render_agent_row(
    project: &Path,
    a: &Agent,
    selected: bool,
    turbo: bool,
    zone: i64,
    earlier: bool,
) -> Element {
    let layer_name = match &a.title {
        Some(t) => format!("row agent {} {t}", a.harness),
        None => format!("row agent {}", a.harness),
    };
    let (shape, shape_color) = status_shape(a.state, turns::needs_you(a.turn, a.asked));
    let running = a.state == State::Running;

    let name_colour = match (&a.title, running) {
        (None, _) => palette::DIM,
        (Some(_), true) => palette::TEXT,
        (Some(_), false) => palette::MUTED,
    };
    let mut first = div().self_stretch().flex_row().gap(6).items_center().child(
        line(a.title.clone().unwrap_or_else(|| a.harness.clone()))
            .layer("agent name")
            .font_size(13)
            .font_weight(if selected { 600 } else { 400 })
            .color(name_colour),
    );
    if turbo && running {
        first = first.child(div().shrink_0().font_size(11).color(palette::AMBER).text("⚡"));
    }
    let about = line(if earlier { earlier_about(a, zone) } else { agent_about(a, zone) })
        .layer("agent about")
        .font_mono()
        .font_size(11)
        .color(palette::DIM);
    let text = div().flex_1().style("min-width", "0").flex_col().gap(2).child(first).child(about);

    let mark = div().shrink_0().w(10).font_mono().font_size(11).color(shape_color).text(shape);
    // A waiting agent's ■ says why it waits.
    let mark = if running && turns::is_asking(a.turn) {
        mark.layer(format!("why waiting {}", a.session)).on_click(TreeAct::WhyWaiting {
            project: project.to_path_buf(),
            session: a.session.clone(),
        })
    } else {
        mark
    };
    let indent = if earlier { 48 } else { 32 };
    row(layer_name, 52, indent, selected)
        .style("align-items", "flex-start")
        .style("padding", format!("8px 16px 8px {indent}px"))
        .on_click(TreeAct::SelectAgent {
            project: project.to_path_buf(),
            session: a.session.clone(),
            pane: a.pane,
        })
        .child(mark)
        .child(text)
}

/// The earlier sessions read, under their row, a page at a time: each
/// indented, newest first; then "Show N more" while some are not shown.
fn render_earlier_pages(
    mut el: Element,
    root: &Path,
    pages: &crate::earlier::Pages,
    selection: Option<&TreeSelection>,
    zone: i64,
) -> Element {
    for r in &pages.rows {
        let a = Agent {
            pane: r.pane,
            session: r.id.clone(),
            harness: r.harness.clone(),
            title: r.title.clone(),
            state: r.state,
            turn: None,
            asked: false,
            at: r.last,
            asks: r.asks,
            ask: None,
        };
        let selected = selection
            == Some(&TreeSelection::Agent { project: root.to_path_buf(), session: r.id.clone() });
        el = el.child(render_agent_row(root, &a, selected, false, zone, true));
    }
    // A read that failed says why, with Try again.
    if let Some(why) = &pages.failed {
        let again = TreeAct::EarlierAgain(root.to_path_buf());
        el = el.child(div().self_stretch().style("padding", "8px 16px 8px 48px").child(
            crate::waiting::failed(crate::waiting::could_not_read(why), Some(again.into())),
        ));
    }
    let more = pages.more_count();
    if more == 0 {
        // The first page still coming: a line breathes where it will be.
        if pages.asking() && pages.rows.is_empty() {
            el = el.child(
                div()
                    .layer("row earlier reading")
                    .self_stretch()
                    .h(32)
                    .flex_row()
                    .items_center()
                    .style("padding", "0 16px 0 48px")
                    .child(crate::waiting::dot()),
            );
        }
        return el;
    }
    let shown = words::fill(
        "tree.earlier_shown",
        &[("shown", &words::count(pages.rows.len())), ("total", &words::count(pages.total))],
    );
    el.child(
        div()
            .layer("row earlier more")
            .on_click(TreeAct::MoreEarlier(root.to_path_buf()))
            .self_stretch()
            .shrink_0()
            .h(32)
            .flex_row()
            .gap(10)
            .style("padding", "0 16px 0 48px")
            .items_center()
            .justify_between()
            .border_bottom(palette::LINE)
            .child(
                div()
                    .flex_row()
                    .gap(8)
                    .items_center()
                    .children(pages.asking().then(crate::waiting::dot))
                    .child(
                        div()
                            .font_size(12)
                            .color(palette::BLUE_BORDER)
                            .text(words::fill("tree.earlier_more", &[("n", &words::count(more))])),
                    ),
            )
            .child(div().shrink_0().font_mono().font_size(11).color(palette::DIM).text(shown)),
    )
}

/// What time it is, in milliseconds since the epoch.
fn now_millis() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

/// An earlier session's second line: its harness (when its name is not)
/// and its time, with its day.
fn earlier_about(a: &Agent, zone: i64) -> String {
    let mut parts = Vec::new();
    if a.title.is_some() {
        parts.push(a.harness.clone());
    }
    if a.at > 0 {
        parts.push(weft_core::sessions::day_time(a.at, now_millis(), zone));
    }
    parts.join(" · ")
}

/// An agent's second line: its harness (when its name is not), its state
/// and its time, with its day.
fn agent_about(a: &Agent, zone: i64) -> String {
    let now = now_millis();
    let time =
        if a.at > 0 { weft_core::sessions::day_time(a.at, now, zone) } else { String::new() };
    let state = match a.state {
        State::Running if turns::needs_you(a.turn, a.asked) => {
            words::word("turn.waiting").to_string()
        }
        State::Running => words::word("state.running").to_string(),
        State::Ended => words::word("state.ended").to_string(),
        _ => words::fill("state.last_active", &[("time", &time)]),
    };
    let mut parts: Vec<String> = Vec::new();
    if a.title.is_some() {
        parts.push(a.harness.clone());
    }
    parts.push(state);
    if matches!(a.state, State::Running | State::Ended) {
        parts.push(time);
    }
    parts.join(" · ")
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

/// A unit of work (card 11.10): its title, its harness, and its one status;
/// and, while it has Asks no Seal closed, a second line counting them. A
/// team's work (card 20.1) leads with how it stands, names its team, and
/// says when it started in its status's place.
fn render_work_row(
    project: &Path,
    w: &WorkRow,
    selected: bool,
    doing: Option<&str>,
    of_team: Option<(&str, &crate::team::Work)>,
) -> Element {
    // While its Eval opens or it is sealed, it says so in its status's place.
    let (colour, status) = match (doing, of_team) {
        (Some(said), _) => (palette::BLUE_BORDER, said.to_string()),
        (None, Some((_, work))) => (palette::DIM, work.when.clone()),
        (None, None) => (status_colour(&w.status), tree::status_word(&w.status)),
    };
    let mark = of_team.map(|(_, work)| match work.tone {
        crate::team::Tone::Amber => ("■", palette::AMBER),
        // It waits on its own until a set time.
        crate::team::Tone::Orange => ("◆", palette::ORANGE),
        // Its team stopped before it was ready, or the person read what it
        // waits for.
        crate::team::Tone::Faint => ("○", palette::DIM),
        _ => ("●", palette::TEAL),
    });
    let by = of_team.map_or(w.harness.as_str(), |(team, _)| team);
    let first = div()
        .self_stretch()
        .flex_row()
        .gap(10)
        .items_center()
        .children(mark.map(|(m, c)| div().shrink_0().font_mono().font_size(11).color(c).text(m)))
        .child(
            div()
                .flex_1()
                .style("min-width", "0")
                .flex_row()
                .gap(4)
                .items_baseline()
                // Its title first; what names its team or app gives way.
                .child(
                    line(w.title.clone())
                        .shrink_0()
                        .style("max-width", "180px")
                        .font_weight(500)
                        .font_size(13)
                        .color(palette::TEXT),
                )
                .child(
                    line(format!("· {by}"))
                        .style("min-width", "0px")
                        .font_size(13)
                        .color(palette::DIM),
                ),
        )
        .child(div().shrink_0().font_mono().font_size(11).color(colour).text(status));
    let click = TreeAct::SelectWork { project: project.to_path_buf(), unit: w.unit.clone() };
    let layer = format!("row unit {}", w.title);
    if w.open == 0 || matches!(w.status, Status::Sealed { .. }) {
        return row(layer, 36, 32, selected).on_click(click).child(first);
    }
    let since = match w.open {
        1 => words::word("work.since_seal_one").to_string(),
        n => words::fill("work.since_seal", &[("n", &n.to_string())]),
    };
    row(layer, 52, 32, selected)
        .style("align-items", "flex-start")
        .style("padding", "8px 16px 8px 32px")
        .on_click(click)
        .child(
            div().flex_1().style("min-width", "0").flex_col().gap(2).child(first).child(
                line(since)
                    .layer("Asks since your last Seal")
                    .font_mono()
                    .font_size(11)
                    .color(palette::DIM),
            ),
        )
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
