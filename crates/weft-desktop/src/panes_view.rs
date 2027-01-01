//! The workspace: up to four panes split edge to edge, their flush tab
//! strips, the layout menu, the `Terminal | Conversation` switch and the
//! message row.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use weft_core::conversation::{Item, Kind};
use weft_core::session::{How, Mark, Session, Woken};
use weft_core::state::{SavedPaneTab, SavedPanesLayout, SavedTabGroup, SplitLayout};
use weft_core::steps::Stepped;
use weft_core::{eval_page, words};

use crate::action::{FileAct, Focus, PaneAct};
use crate::daemon::ProjectClient;
use crate::gpui::{Element, div, edge_bar, img_el, palette, span};
use crate::icons::{Icon, icon};
use crate::session_view::{render_request, render_stopped, terminal_button};
use crate::ui::{Size, Tone, button};

mod layout;
mod talk;

pub use layout::*;
pub use talk::*;

/// A tab being dragged: where it is, and how it shows under the pointer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TabDrag {
    pub group: usize,
    pub tab: usize,
    pub label: String,
    pub shape: Option<(&'static str, &'static str)>,
}

/// Props for rendering the multi-pane workspace (`panes_view`).
pub struct PanesProps<'a> {
    pub panes: &'a SavedPanesLayout,
    pub clients: &'a [ProjectClient],
    pub layout_menu_pane: Option<usize>,
    /// The pane whose terminal button says why it does not open.
    pub terminal_waits: Option<usize>,
    pub conversations: &'a HashMap<(PathBuf, u32), Vec<Item>>,
    pub unfolded_steps: &'a HashSet<(PathBuf, u32, usize)>,
    /// What the window holds of each agent that runs with no terminal.
    pub talks: &'a HashMap<(PathBuf, u32), crate::app::session::Talk>,
    /// The subagent whose conversation stands in place of its agent's: the
    /// number its conversation goes by, and its id.
    pub sub_agents: &'a HashMap<(PathBuf, u32), (u32, String)>,
    pub focus: Focus,
    /// What sits under the panes, for the agent in front.
    pub foot: Option<Element>,
    /// The file open in each agent's pane.
    pub files: &'a crate::files::Files,
    /// What each pane making or changing a team shows beside it.
    pub making: &'a HashMap<(PathBuf, u32), crate::team::Making>,
    /// How wide the panes are together, for whether a file fits beside its
    /// conversation.
    pub width: f32,
    /// Something is drawn over the panes, which a file's page would hide.
    pub covered: bool,
}

/// The empty workspace's hairline grid: a line every 32 px, enough for any
/// window, cut to the workspace.
fn hairline_grid() -> Element {
    let line = "#25355038";
    let mut grid = div()
        .layer("hairline grid")
        .style("position", "absolute")
        .style("inset", "0")
        .style("overflow", "hidden");
    for i in 0..100 {
        grid = grid
            .child(
                div()
                    .style("position", "absolute")
                    .style("left", format!("{}px", i * 32))
                    .style("top", "0")
                    .w(1)
                    .style("height", "100%")
                    .bg(line),
            )
            .child(
                div()
                    .style("position", "absolute")
                    .style("top", format!("{}px", i * 32))
                    .style("left", "0")
                    .h(1)
                    .style("width", "100%")
                    .bg(line),
            );
    }
    grid
}

/// With no project open, what to do: open one.
fn no_project() -> Element {
    let said = div().layer("woven said").font_size(13).color(palette::MUTED);
    let (open, go) = (words::word("desktop.menu.open"), crate::action::WindowAct::OpenProject);
    div()
        .flex_col()
        .items_center()
        .gap(34)
        .style("padding", "16px 0 0")
        .child(said.text(words::word("workspace.empty")))
        .child(button("btn Open project", open, go, Tone::Primary, Size::Sheet))
}

/// Render the workspace: the panes edge to edge with 1 px lines between
/// them, or the blueprint grid when no agent is open.
pub fn render_panes_workspace(props: &PanesProps) -> Element {
    let mut container =
        div().layer("workspace").flex_1().self_stretch().flex_col().style("min-height", "0");

    if props.panes.groups.is_empty() {
        return container.child(
            div()
                .layer("empty panes")
                .flex_1()
                .self_stretch()
                .style("position", "relative")
                .bg(palette::TERMINAL_BG)
                .child(hairline_grid())
                .child(
                    div()
                        .style("position", "absolute")
                        .style("inset", "0")
                        .flex_col()
                        .items_center()
                        .justify_center()
                        // Weft's banner, as the web draws it.
                        .child(img_el("weft-banner").layer("woven mark").w(189).h(60))
                        .children(props.clients.is_empty().then(no_project)),
                ),
        );
    }

    let split = props.panes.groups.len() > 1;
    let focused_idx = props.panes.focused_group.min(props.panes.groups.len().saturating_sub(1));
    if split && let Some(group) = props.panes.groups.get(focused_idx) {
        container = container.child(render_split_toolbar(props, focused_idx, group));
    }

    let group_els: Vec<Element> = props
        .panes
        .groups
        .iter()
        .enumerate()
        .map(|(at, group)| render_pane_group(&Pane { props, at, group, split }))
        .collect();

    let count = group_els.len();
    let mut groups = group_els.into_iter();
    let mut next = || groups.next().expect("a pane for each place in the grid");
    let grid =
        match (props.panes.layout, count) {
            (_, 0 | 1) => {
                div().flex_1().self_stretch().flex_col().style("min-height", "0").children(groups)
            }
            (SplitLayout::TwoRows, 2) => {
                let top = next().border_bottom(palette::LINE);
                let bot = next();
                div().flex_1().self_stretch().flex_col().child(top).child(bot)
            }
            (_, 2) => {
                let left = next().border_right(palette::LINE);
                let right = next();
                div().flex_1().self_stretch().flex_row().child(left).child(right)
            }
            (_, 3) => {
                let left = next().border_right(palette::LINE);
                let top_right = next().border_bottom(palette::LINE);
                let bot_right = next();
                div().flex_1().self_stretch().flex_row().child(left).child(
                    div().flex_1().self_stretch().flex_col().child(top_right).child(bot_right),
                )
            }
            _ => {
                let tl = next().border_right(palette::LINE);
                let tr = next();
                let bl = next().border_right(palette::LINE);
                let br = next();
                div()
                    .flex_1()
                    .self_stretch()
                    .flex_col()
                    .child(
                        div()
                            .flex_1()
                            .self_stretch()
                            .flex_row()
                            .border_bottom(palette::LINE)
                            .child(tl)
                            .child(tr),
                    )
                    .child(div().flex_1().self_stretch().flex_row().child(bl).child(br))
            }
        };

    container = container.child(grid).children(props.foot.clone());
    // Split, the controls stand in the bar over every pane.
    if split && let Some(group) = props.panes.groups.get(focused_idx) {
        let front = Pane { props, at: focused_idx, group, split };
        container = container.style("position", "relative").children(under_controls(&front));
    }
    container
}

/// The session of a tab's agent.
fn agent_of<'a>(
    props: &PanesProps<'a>,
    tab: &SavedPaneTab,
) -> Option<(&'a ProjectClient, &'a Session)> {
    let client = props.clients.iter().find(|c| c.root == tab.project)?;
    Some((client, client.agent(tab.pane)?))
}

/// An agent as the list names it: a team's by its team, any other by its
/// title, or by its app while it has none.
fn agent_name(client: Option<&ProjectClient>, pane: u32, app: &str) -> String {
    if let Some((team, agent)) = client.and_then(|c| crate::team::pane_of(&c.weaves, pane)) {
        return format!("{team} · {agent}");
    }
    let title = client.and_then(|c| c.row_of(pane)?.title.as_deref()?.lines().next());
    title.map(str::trim).filter(|t| !t.is_empty()).unwrap_or(app).to_string()
}

/// An agent's name as it is under the pointer: the line its title was cut
/// from, else its name.
fn whole_name(client: Option<&ProjectClient>, tab: &SavedPaneTab, name: &str) -> String {
    let client = client.filter(|c| crate::team::pane_of(&c.weaves, tab.pane).is_none());
    let whole = client.and_then(|c| c.row_of(tab.pane)?.whole.clone());
    whole.unwrap_or_else(|| name.to_string())
}

/// An agent's name, as its tab says it.
pub fn tab_name(clients: &[ProjectClient], tab: &SavedPaneTab) -> Option<String> {
    let i = resolve_tab_info(clients, tab)?;
    let client = clients.iter().find(|c| c.root == tab.project);
    Some(agent_name(client, tab.pane, &i.called))
}

/// What a tab shows: the agent's status shape when it is not plainly
/// running, its name (a team's agent by its team's and its own), and ⚡
/// in Turbo.
fn tab_label(
    props: &PanesProps,
    tab: &SavedPaneTab,
) -> (String, Option<(&'static str, &'static str)>, bool) {
    let client = props.clients.iter().find(|c| c.root == tab.project);
    match resolve_tab_info(props.clients, tab) {
        Some(i) => {
            let stands = client.and_then(|c| c.stands(tab.pane));
            let shape = crate::tree_view::shape(stands.map_or(Mark::Ended, |(mark, _)| mark));
            let name = agent_name(client, tab.pane, &i.called);
            (name, Some(shape), i.turbo && i.running)
        }
        // An agent no longer known here has ended, as far as Weft can tell.
        None => {
            let proj = ProjectClient::name_of(&tab.project);
            let shape = crate::tree_view::shape(Mark::Ended);
            (proj, Some(shape), false)
        }
    }
}

/// The active pane's own controls: its agent's terminal, the layout button,
/// then its side pane's.
fn render_view_controls(
    props: &PanesProps,
    g_idx: usize,
    tab: Option<&SavedPaneTab>,
) -> Vec<Element> {
    let layout_btn = div()
        .layer("layout button")
        .role("button")
        .aria_label(words::word("act.layout"))
        .on_click(PaneAct::ToggleLayoutMenu(g_idx))
        .h(34)
        .flex_row()
        .gap(6)
        .pad(0, 8)
        .items_center()
        .bg(palette::SURFACE)
        .border(palette::LINE)
        .child(icon(Icon::Layout, palette::TEXT))
        .child(span("▾").font_size(10).color(palette::MUTED));
    if let Some((client, s)) = tab.and_then(|t| agent_of(props, t)) {
        let side = props.panes.groups.get(g_idx).is_some_and(|g| g.side);
        let terminal = terminal_button(client, s, g_idx, props.terminal_waits == Some(g_idx));
        return vec![terminal, layout_btn, crate::side::button(g_idx, s, side)];
    }
    vec![layout_btn]
}

/// Split, one bar above the panes names the active one and has its controls.
fn render_split_toolbar(props: &PanesProps, g_idx: usize, group: &SavedTabGroup) -> Element {
    let active_idx = group.active_tab.min(group.tabs.len().saturating_sub(1));
    let tab = group.tabs.get(active_idx);
    let focused = tab
        .map(|t| tab_label(props, t))
        .map(|(label, _, turbo)| if turbo { format!("{label} ⚡") } else { label });
    // In a narrow window the name gives way: the controls stay in reach.
    let mut info =
        div().flex_1().flex_row().gap(6).font_mono().font_size(11).color(palette::MUTED).child(
            span(words::fill("panes.n", &[("n", &props.panes.groups.len().to_string())]))
                .shrink_0(),
        );
    if let Some(f) = focused {
        info = info.child(span(words::word("panes.active")).shrink_0()).child(
            crate::tree_view::line(f)
                .style("min-width", "0")
                .color(palette::BLUE_BORDER)
                .font_weight(600),
        );
    }
    div()
        .layer("split toolbar")
        .self_stretch()
        .h(36)
        .shrink_0()
        .flex_row()
        .pad(0, 12)
        .items_center()
        .justify_between()
        .bg(palette::SURFACE_ALT)
        .border_bottom(palette::LINE)
        .child(info)
        .child(
            div()
                .shrink_0()
                .flex_row()
                .gap(8)
                .items_center()
                .children(render_view_controls(props, g_idx, tab)),
        )
}

/// One pane of the workspace: its place among them, and its tabs.
struct Pane<'p, 'a> {
    props: &'p PanesProps<'a>,
    at: usize,
    group: &'p SavedTabGroup,
    /// Others stand beside it.
    split: bool,
}

impl Pane<'_, '_> {
    fn active(&self) -> usize {
        self.group.active_tab.min(self.group.tabs.len().saturating_sub(1))
    }

    /// The tab in front.
    fn front(&self) -> Option<&SavedPaneTab> {
        self.group.tabs.get(self.active())
    }

    fn focused(&self) -> bool {
        self.props.panes.focused_group == self.at
    }
}

/// A pane: its tabs, its agent under them, and the menu open over it.
fn render_pane_group(pane: &Pane) -> Element {
    let at = pane.at;
    let mut pane_col = div()
        .layer(format!("pane group {at}"))
        .flex_1()
        .self_stretch()
        .flex_col()
        .style("min-height", "0")
        .style("position", "relative")
        .child(tab_strip(pane))
        .child(with_drop_zones(pane, with_making(pane, pane_body(pane))));
    if !pane.split {
        pane_col = pane_col.children(under_controls(pane));
    }
    pane_col
}

/// What is open under a pane's controls: the layout menu, and what its
/// terminal waits for.
fn under_controls(pane: &Pane) -> Vec<Element> {
    let (props, at) = (pane.props, pane.at);
    let mut open = Vec::new();
    if props.layout_menu_pane == Some(at) {
        open.push(render_layout_menu(at));
    }
    let waits = pane.front().filter(|_| props.terminal_waits == Some(at));
    if let Some((client, s)) = waits.and_then(|t| agent_of(props, t))
        && let Some(said) = crate::session_view::terminal_waits(s, client.zone)
    {
        // Under its button, which the two others stand after.
        let right = 12 + crate::side::button_width(s) + 8 + 45 + 8;
        open.push(crate::side::terminal_waits(at, said, right));
    }
    open
}

/// A pane's tabs, and its controls when it stands alone.
fn tab_strip(pane: &Pane) -> Element {
    // The tabs scroll sideways and never shrink below their label; the one
    // in front is kept in view, and the view controls stay at the right.
    let tabs = div()
        .layer("tabs")
        .self_stretch()
        .flex_1()
        .flex_row()
        .style("min-width", "0")
        .style("overflow-x", "auto")
        .shows(pane.active())
        .children(pane.group.tabs.iter().enumerate().map(|(i, tab)| tab_el(pane, i, tab)));
    let mut tab_strip = div()
        .layer("tab strip")
        .self_stretch()
        .h(if pane.split { 30 } else { 38 })
        .shrink_0()
        .flex_row()
        .bg(palette::SURFACE_ALT)
        .border_bottom(palette::LINE)
        .child(tabs);
    if !pane.split {
        tab_strip = tab_strip.child(
            div()
                .layer("view controls")
                .self_stretch()
                .shrink_0()
                .flex_row()
                .gap(8)
                .pad(0, 12)
                .items_center()
                .border_left(palette::LINE)
                .children(render_view_controls(pane.props, pane.at, pane.front())),
        );
    }
    tab_strip
}

/// The pane's tab at `t_idx`: its agent's status and name, what it is busy
/// with, and its ✕.
fn tab_el(pane: &Pane, t_idx: usize, tab: &SavedPaneTab) -> Element {
    let (at, is_active) = (pane.at, t_idx == pane.active());
    let (label, shape, turbo) = tab_label(pane.props, tab);
    let mut el = div()
        .layer(format!("tab {label}"))
        .on_click(PaneAct::SelectTab { group: at, tab: t_idx })
        .on_right_click(PaneAct::TabMenu { group: at, tab: t_idx })
        .drag(TabDrag { group: at, tab: t_idx, label: label.clone(), shape })
        .drop_on(DropTarget::TabBar { group: at, index: t_idx })
        .self_stretch()
        .shrink_0()
        .flex_row()
        .gap(6)
        .pad(0, if pane.split { 12 } else { 16 })
        .items_center()
        .border_right(palette::LINE)
        .font_size(if pane.split { 12 } else { 13 });
    let in_front = is_active && (pane.focused() || !pane.split);
    el = if in_front {
        el.style("position", "relative")
            .bg(palette::SELECTED_BG)
            .child(edge_bar("top", 2, palette::BLUE_BORDER))
            .color(palette::BLUE_BORDER)
            .font_weight(500)
    } else if is_active {
        el.bg(palette::SURFACE).color(palette::TEXT).font_weight(500)
    } else {
        el.color(palette::MUTED)
    };
    // Every tab leads with its agent's status.
    if let Some((glyph, colour)) = shape {
        el = el.child(span(glyph).font_mono().font_size(10).color(colour));
    }
    // A long name is cut, and whole under the pointer.
    let name = crate::tree_view::line(label.clone()).style("max-width", "180px");
    let client = pane.props.clients.iter().find(|c| c.root == tab.project);
    el = el.child(name.attr("title", whole_name(client, tab, &label)));
    // A job on its agent, such as a send, breathes beside its name.
    let busy = pane
        .props
        .clients
        .iter()
        .find(|c| c.root == tab.project)
        .and_then(|c| c.job(|j| j.on.pane == Some(tab.pane)));
    if busy.is_some() {
        el = el.child(crate::waiting::dot().layer("tab working"));
    }
    if turbo {
        el = el.child(span("⚡").font_size(11).color(palette::AMBER));
    }
    // Every tab's ✕ hides it; its agent runs on.
    el.child(
        span("✕")
            .layer(format!("close {label}"))
            .on_click(PaneAct::CloseTab { group: at, tab: t_idx })
            .font_size(11)
            .color(if in_front { palette::MUTED } else { palette::DIM }),
    )
}

/// What the tab in front shows: its agent's conversation, or the subagent
/// opened in its place, with the side or the file open beside it.
fn pane_body(pane: &Pane) -> Element {
    let props = pane.props;
    let Some(tab) = pane.front() else { return div().flex_1().self_stretch() };
    let Some(agent) = agent_of(props, tab) else {
        return render_no_agent(props, pane.at, tab, pane.split);
    };
    let width = pane_width(props.panes, props.width);
    let (head, said) = match sub_agent(props, tab, agent) {
        Some((head, said)) => (Some(head), said),
        None => (None, render_conversation_viewport(props, pane.at, tab, agent, None)),
    };
    let body = match pane.group.side {
        true => with_side(props, tab, said, agent, width),
        false => with_file(props, tab, said, width),
    };
    match head {
        Some(head) => div()
            .layer("pane with sub agent")
            .self_stretch()
            .flex_1()
            .flex_col()
            .style("min-height", "0")
            .child(head)
            .child(body),
        None => body,
    }
}

/// A pane making a team has its panel beside it.
fn with_making(pane: &Pane, body: Element) -> Element {
    let made = |t: &SavedPaneTab| pane.props.making.get(&(t.project.clone(), t.pane));
    let Some((tab, m)) = pane.front().and_then(|t| Some((t, made(t)?))) else { return body };
    div()
        .layer("pane making")
        .flex_1()
        .self_stretch()
        .flex_row()
        .gap(16)
        .pad(16, 20)
        .style("min-height", "0")
        .bg(palette::CANVAS)
        .child(
            div()
                .flex_1()
                .self_stretch()
                .flex_col()
                .style("min-width", "0")
                .style("overflow", "hidden")
                .border(palette::LINE)
                .child(body),
        )
        .child(crate::sheets::render_making(&tab.project, tab.pane, m))
}

/// Where a dragged tab goes: into the pane, or beside it.
fn drop_zone(name: &str, target: DropTarget, [top, left, right, bottom]: [&str; 4]) -> Element {
    div()
        .layer(name)
        .drop_on(target)
        .style("position", "absolute")
        .style("top", top)
        .style("left", left)
        .style("right", right)
        .style("bottom", bottom)
        .pad(12, 12)
        .flex_col()
        .child(div().layer("drop zone").flex_1().self_stretch().drop_glow())
}

/// A dragged tab drops into this pane, or splits it right or down.
fn with_drop_zones(pane: &Pane, body: Element) -> Element {
    let at = pane.at;
    let mut area = div();
    // A press in a pane behind brings it to the front.
    if !pane.focused() {
        area = area.on_press_in(PaneAct::Focus(at));
    }
    area.layer(format!("pane body {at}"))
        .flex_1()
        .self_stretch()
        .flex_col()
        .style("min-height", "0")
        .style("position", "relative")
        .child(body)
        // Split, the focused pane is framed; alone, it needs no frame.
        .children((pane.split && pane.focused()).then(|| {
            div()
                .layer("focused pane")
                .style("position", "absolute")
                .style("inset", "0")
                .style("border", format!("2px solid {}", palette::BLUE_BORDER))
        }))
        .child(drop_zone(
            "drop here",
            DropTarget::TabBar { group: at, index: usize::MAX },
            ["0", "0", "50%", "50%"],
        ))
        .child(drop_zone(
            "drop right",
            DropTarget::EdgeRight { group: at },
            ["0", "50%", "0", "50%"],
        ))
        .child(drop_zone("drop down", DropTarget::EdgeDown { group: at }, ["50%", "0", "0", "0"]))
}

fn render_layout_menu(g_idx: usize) -> Element {
    div()
        .layer("layout menu")
        .style("position", "absolute")
        .style("top", "46px")
        .style("right", "12px")
        .w(240)
        .pad(6, 0)
        .bg(palette::SURFACE)
        .border(palette::LINE)
        .panel_corners()
        .font_size(14)
        .child(
            div()
                .layer("menu Split right")
                .on_click(PaneAct::SplitRight(g_idx))
                .pad(8, 14)
                .bg(palette::SELECTED_BG)
                .text(words::word("web.layout.split_right")),
        )
        .child(
            div()
                .layer("menu Split down")
                .on_click(PaneAct::SplitDown(g_idx))
                .pad(8, 14)
                .text(words::word("web.layout.split_down")),
        )
        .child(
            div()
                .layer("menu Move tab to the next pane")
                .on_click(PaneAct::MoveTabNext(g_idx))
                .pad(8, 14)
                .text(words::word("web.layout.next_pane")),
        )
        .child(
            div()
                .layer("menu Join all panes")
                .on_click(PaneAct::JoinAll)
                .pad(8, 14)
                .text(words::word("web.layout.join")),
        )
}

/// A tab's right-click menu: the pane, the tab, and the pointer where it opened.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TabMenu {
    pub group: usize,
    pub tab: usize,
    pub x: f32,
    pub y: f32,
}

/// A tab's right-click menu: a new session of its app, the app's own review,
/// its tabs, and its end. What would do nothing is left out. A tab closed
/// hides; its agent runs on.
pub fn render_tab_menu(m: &TabMenu, tabs: usize, client: &ProjectClient, pane: u32) -> Element {
    let (group, tab) = (m.group, m.tab);
    let agent = client.agent(pane);
    let name = match (agent, client.view(pane)) {
        (Some(s), _) => s.harness.clone(),
        (_, Some(p)) => p.harness.clone(),
        _ => String::new(),
    };
    let app = client.harnesses.find(&name);
    let item = |layer: &str, said: String, act: Option<crate::action::Action>| {
        act.map(|act| div().layer(layer).on_click(act).self_stretch().pad(7, 14).text(said))
    };
    let called = |key: &str, name: &str| words::fill(key, &[("harness", name)]);
    let project = || client.root.clone();

    let new = crate::action::TreeAct::StartAgent {
        project: project(),
        harness: name.clone(),
        account: agent.and_then(|s| Some(s.account.as_ref()?.id.clone())),
    };
    let runs = agent.filter(|s| s.here() && client.is_connected());
    let first =
        [item("tab menu New session", called("tab.new_session", &name), app.map(|_| new.into()))];
    let word = |key: &str| words::word(key).to_string();
    let layout = [
        item("tab menu Close", word("tab.close"), Some(PaneAct::CloseTab { group, tab }.into())),
        item(
            "tab menu Close other tabs",
            word("tab.close_others"),
            (tabs > 1).then(|| PaneAct::CloseOtherTabs { group, tab }.into()),
        ),
        item(
            "tab menu Close tabs to the right",
            word("tab.close_right"),
            (tab + 1 < tabs).then(|| PaneAct::CloseTabsRight { group, tab }.into()),
        ),
    ];
    let end = item(
        "tab menu End",
        called("tab.end", &name),
        runs.map(|_| PaneAct::AskEnd { project: project(), pane }.into()),
    );
    let mut menu = div()
        .layer("tab menu")
        .style("position", "absolute")
        .style("left", format!("{:.0}px", m.x))
        .style("top", format!("{:.0}px", m.y))
        .w(240)
        .pad(6, 0)
        .flex_col()
        .bg(palette::SURFACE)
        .border(palette::LINE)
        .panel_corners()
        .font_size(15)
        .style("line-height", "19px");
    let groups = [first.into_iter().flatten().collect(), layout.into_iter().flatten().collect()];
    for rows in groups.into_iter().chain([end.into_iter().collect::<Vec<_>>()]) {
        if rows.is_empty() {
            continue;
        }
        if !menu.children.is_empty() {
            menu = menu.child(
                div()
                    .self_stretch()
                    .flex_col()
                    .pad(4, 4)
                    .child(div().self_stretch().h(1).bg(palette::LINE)),
            );
        }
        menu = menu.children(rows);
    }
    menu
}

/// Whether the side pane lies over the conversation of `tab` in a pane `pane`
/// wide. A file's page would be drawn over it, so beside a file it has its
/// own room.
pub(crate) fn side_covers(files: &crate::files::Files, tab: &SavedPaneTab, pane: f32) -> bool {
    pane < crate::side::FITS && files.of(&tab.project, tab.pane).is_none()
}

/// How wide each pane is in `width`: those side by side share it evenly.
pub(crate) fn pane_width(panes: &SavedPanesLayout, width: f32) -> f32 {
    let across = match (panes.layout, panes.groups.len()) {
        (_, 1) | (SplitLayout::TwoRows, 2) => 1.0,
        _ => 2.0,
    };
    width / across
}

/// The conversation with the file its agent has open beside it, the divider
/// between them; in a pane too narrow for both, the file covers it.
fn with_file(props: &PanesProps, tab: &SavedPaneTab, conversation: Element, pane: f32) -> Element {
    let Some(file) = props.files.of(&tab.project, tab.pane) else { return conversation };
    let page = crate::gpui::viewer_el(file.id, props.covered)
        .layer("file page")
        .self_stretch()
        .flex_1()
        .style("min-width", "0");
    let row =
        div().layer("pane with file").self_stretch().flex_1().flex_row().style("min-height", "0");
    match props.files.beside(pane) {
        Some(width) => row
            .child(
                div()
                    .layer("conversation beside")
                    .self_stretch()
                    .shrink_0()
                    .flex_col()
                    .style("width", format!("{width:.0}px"))
                    .child(conversation),
            )
            .child(
                crate::gpui::divider_el(width)
                    .layer("divider")
                    .self_stretch()
                    .shrink_0()
                    .w(5)
                    .bg(palette::LINE),
            )
            .child(page),
        None => row.child(page),
    }
}

/// The conversation, the file open beside it, and what its agent has running
/// at their right: over the conversation in a pane too narrow for both.
fn with_side(
    props: &PanesProps,
    tab: &SavedPaneTab,
    conversation: Element,
    (client, s): (&ProjectClient, &Session),
    pane: f32,
) -> Element {
    use crate::side::WIDTH;
    let over = side_covers(props.files, tab, pane);
    let room = if over { pane } else { pane - WIDTH as f32 };
    let open = props.sub_agents.get(&(tab.project.clone(), tab.pane)).map(|(_, id)| id.as_str());
    let side = crate::side::render(client, s, open);
    let side = match over {
        true => side
            .style("position", "absolute")
            .style("top", "0")
            .style("right", "0")
            .style("bottom", "0"),
        false => side,
    };
    div()
        .layer("pane with side")
        .self_stretch()
        .flex_1()
        .flex_row()
        .style("min-height", "0")
        .style("position", "relative")
        .child(div().flex_1().self_stretch().flex_col().style("min-width", "0").child(with_file(
            props,
            tab,
            conversation,
            room,
        )))
        .child(side)
}

/// A tab whose agent this window holds no session of: ended, or not told yet.
fn render_no_agent(props: &PanesProps, g_idx: usize, tab: &SavedPaneTab, split: bool) -> Element {
    let is_focused = props.panes.focused_group == g_idx;

    let mut pane = div()
        .layer(if is_focused { "pane" } else { "pane inactive" })
        .on_click(PaneAct::Focus(g_idx))
        .self_stretch()
        .flex_1()
        .flex_col()
        .items_start()
        .style("min-height", "0")
        .style("overflow", "hidden")
        .bg(palette::TERMINAL_BG);
    pane = if split { pane.pad(12, 14) } else { pane.pad(16, 20) };
    // An agent that ended says so where it was.
    match resolve_tab_info(props.clients, tab).filter(|i| !i.running) {
        Some(info) => pane.child(
            div()
                .layer("agent ended")
                .font_size(14)
                .color(palette::MUTED)
                .text(words::say("agent.ended", &info.harness)),
        ),
        None => pane,
    }
}

/// What a tab's agent is, as its project last said.
struct TabInfo {
    harness: String,
    /// Its app, and its account when that has several.
    called: String,
    turbo: bool,
    running: bool,
}

fn resolve_tab_info(clients: &[ProjectClient], tab: &SavedPaneTab) -> Option<TabInfo> {
    let client = clients.iter().find(|c| c.root == tab.project)?;
    if let Some(p) = client.view(tab.pane) {
        let agent = client.agent(tab.pane);
        return Some(TabInfo {
            harness: p.harness.clone(),
            called: agent.map_or_else(|| p.harness.clone(), |s| s.called()),
            turbo: false,
            running: p.running,
        });
    }
    let s = client.sessions.iter().find(|s| s.pane == Some(tab.pane))?;
    Some(TabInfo {
        harness: s.harness.clone(),
        called: s.called(),
        turbo: client.turbo,
        running: s.state == weft_core::sessions::State::Running,
    })
}
