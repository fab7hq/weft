//! The workspace: up to four panes split edge to edge, their flush tab
//! strips, the layout menu, the `Terminal | Conversation` switch and the
//! message row.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use weft_core::conversation::{Item, Kind};
use weft_core::session::Session;
use weft_core::sessions::State;
use weft_core::state::{PaneViewMode, SavedPaneTab, SavedPanesLayout, SavedTabGroup, SplitLayout};
use weft_core::turns::{self, Turn};
use weft_core::words;

use crate::action::{Focus, PaneAct};
use crate::daemon::ProjectClient;
use crate::gpui::{Element, div, edge_bar, img_el, input_el, palette, span, svg_el, terminal_el};
use crate::icons::{Icon, icon};
use crate::session_view::{Foot, render_foot, render_request, render_stopped, terminal_button};

/// Where a dragged tab is dropped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DropTarget {
    /// Into a pane's tabs, at `index` (past the end: last).
    TabBar { group: usize, index: usize },
    /// A new pane right of `group`, or into it from another.
    EdgeRight { group: usize },
    /// A new pane below `group`, or into it from another.
    EdgeDown { group: usize },
}

/// A tab being dragged: where it is, and how it shows under the pointer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TabDrag {
    pub group: usize,
    pub tab: usize,
    pub label: String,
    pub shape: Option<(&'static str, &'static str)>,
}

/// Split `group_idx` to the right, moving its active tab into the new pane.
pub fn split_pane_right(
    panes: &mut SavedPanesLayout,
    group_idx: usize,
) -> std::result::Result<(), &'static str> {
    split_pane(panes, group_idx, true)
}

/// Split `group_idx` downward, moving its active tab into the new pane.
pub fn split_pane_down(
    panes: &mut SavedPanesLayout,
    group_idx: usize,
) -> std::result::Result<(), &'static str> {
    split_pane(panes, group_idx, false)
}

fn split_pane(
    panes: &mut SavedPanesLayout,
    group_idx: usize,
    right: bool,
) -> std::result::Result<(), &'static str> {
    if panes.groups.len() >= 4 {
        return Err("web.why.four_panes");
    }
    let Some(group) = panes.groups.get_mut(group_idx) else {
        return Err("why.split_needs_two");
    };
    if group.tabs.len() < 2 {
        return Err("why.split_needs_two");
    }
    let take_idx = group.active_tab.min(group.tabs.len() - 1);
    let moved_tab = group.tabs.remove(take_idx);
    if group.active_tab >= group.tabs.len() {
        group.active_tab = group.tabs.len().saturating_sub(1);
    }

    let insert_at = (group_idx + 1).min(panes.groups.len());
    panes.groups.insert(insert_at, SavedTabGroup { active_tab: 0, tabs: vec![moved_tab] });
    panes.focused_group = insert_at;
    panes.layout = match (panes.groups.len(), right) {
        (1, _) => SplitLayout::Single,
        (2, true) => SplitLayout::TwoColumns,
        (2, false) => SplitLayout::TwoRows,
        (3, _) => SplitLayout::ThreeRight,
        _ => SplitLayout::FourGrid,
    };
    Ok(())
}

/// Move the active tab of `group_idx` to the next pane.
pub fn move_tab_to_next_pane(
    panes: &mut SavedPanesLayout,
    group_idx: usize,
) -> std::result::Result<(), &'static str> {
    if panes.groups.len() < 2 {
        return Err("why.split_needs_two");
    }
    let Some(group) = panes.groups.get_mut(group_idx) else {
        return Ok(());
    };
    if group.tabs.is_empty() {
        return Ok(());
    }
    let take_idx = group.active_tab.min(group.tabs.len() - 1);
    let tab = group.tabs.remove(take_idx);
    if group.active_tab >= group.tabs.len() {
        group.active_tab = group.tabs.len().saturating_sub(1);
    }
    let next_group = (group_idx + 1) % panes.groups.len();
    panes.groups[next_group].tabs.push(tab);
    panes.groups[next_group].active_tab = panes.groups[next_group].tabs.len() - 1;
    panes.focused_group = next_group;

    if panes.groups[group_idx].tabs.is_empty() {
        panes.groups.remove(group_idx);
        if panes.focused_group > group_idx {
            panes.focused_group -= 1;
        }
    }
    normalize_layout_for_group_count(panes);
    Ok(())
}

/// Join all panes into a single pane holding every tab.
pub fn join_all_panes(panes: &mut SavedPanesLayout) {
    if panes.groups.len() <= 1 {
        panes.layout = SplitLayout::Single;
        panes.focused_group = 0;
        return;
    }
    let mut all_tabs = Vec::new();
    for g in panes.groups.drain(..) {
        for t in g.tabs {
            if !all_tabs.iter().any(|e: &SavedPaneTab| e.project == t.project && e.pane == t.pane) {
                all_tabs.push(t);
            }
        }
    }
    let active = all_tabs.len().saturating_sub(1);
    panes.groups.push(SavedTabGroup { active_tab: active, tabs: all_tabs });
    panes.layout = SplitLayout::Single;
    panes.focused_group = 0;
}

/// Drag a tab from `(from_group, from_tab)` and drop it at `target`.
pub fn drag_tab(
    panes: &mut SavedPanesLayout,
    from_group: usize,
    from_tab: usize,
    target: DropTarget,
) -> std::result::Result<(), &'static str> {
    let Some(g) = panes.groups.get_mut(from_group) else {
        return Ok(());
    };
    if from_tab >= g.tabs.len() {
        return Ok(());
    }
    g.active_tab = from_tab;
    match target {
        DropTarget::EdgeRight { group } => {
            if group == from_group {
                split_pane_right(panes, from_group)
            } else {
                move_tab_between_groups(panes, from_group, from_tab, group, usize::MAX);
                Ok(())
            }
        }
        DropTarget::EdgeDown { group } => {
            if group == from_group {
                split_pane_down(panes, from_group)
            } else {
                move_tab_between_groups(panes, from_group, from_tab, group, usize::MAX);
                Ok(())
            }
        }
        DropTarget::TabBar { group, index } => {
            move_tab_between_groups(panes, from_group, from_tab, group, index);
            Ok(())
        }
    }
}

fn move_tab_between_groups(
    panes: &mut SavedPanesLayout,
    from_group: usize,
    from_tab: usize,
    to_group: usize,
    to_index: usize,
) {
    if from_group == to_group {
        let g = &mut panes.groups[from_group];
        if from_tab < g.tabs.len() {
            let tab = g.tabs.remove(from_tab);
            let idx = to_index.min(g.tabs.len());
            g.tabs.insert(idx, tab);
            g.active_tab = idx;
        }
        return;
    }
    let tab = panes.groups[from_group].tabs.remove(from_tab);
    if panes.groups[from_group].active_tab >= panes.groups[from_group].tabs.len() {
        panes.groups[from_group].active_tab = panes.groups[from_group].tabs.len().saturating_sub(1);
    }
    let dest = &mut panes.groups[to_group];
    let idx = to_index.min(dest.tabs.len());
    dest.tabs.insert(idx, tab);
    dest.active_tab = idx;
    panes.focused_group = to_group;

    if panes.groups[from_group].tabs.is_empty() {
        panes.groups.remove(from_group);
        if panes.focused_group > from_group {
            panes.focused_group -= 1;
        }
    }
    normalize_layout_for_group_count(panes);
}

fn normalize_layout_for_group_count(panes: &mut SavedPanesLayout) {
    panes.layout = match panes.groups.len() {
        0 | 1 => SplitLayout::Single,
        2 => match panes.layout {
            SplitLayout::TwoRows => SplitLayout::TwoRows,
            _ => SplitLayout::TwoColumns,
        },
        3 => SplitLayout::ThreeRight,
        _ => SplitLayout::FourGrid,
    };
}

/// Props for rendering the multi-pane workspace (`panes_view`).
pub struct PanesProps<'a> {
    pub panes: &'a SavedPanesLayout,
    pub clients: &'a [ProjectClient],
    pub layout_menu_pane: Option<usize>,
    pub conversations: &'a HashMap<(PathBuf, u32), Vec<Item>>,
    pub unfolded_steps: &'a HashSet<(PathBuf, u32, usize)>,
    /// What the window holds of each agent that runs with no terminal.
    pub talks: &'a HashMap<(PathBuf, u32), crate::app::session::Talk>,
    pub foot_menu: Option<crate::action::FootMenu>,
    pub focus: Focus,
    pub message_draft: &'a str,
    /// The message field has the keyboard.
    pub typing: bool,
    /// The files its `@` word lists, and the one picked.
    pub file_matches: Option<(Vec<&'a str>, usize)>,
    /// What sits under the panes: the docked Ask in place of the message row.
    pub dock: Option<Element>,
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

/// Render the workspace: the panes edge to edge with 1 px lines between
/// them, or the blueprint grid when no agent is open.
pub fn render_panes_workspace(props: &PanesProps) -> Element {
    let mut container =
        div().layer("workspace").flex_1().self_stretch().flex_col().style("min-height", "0");

    // With no pane open, the docked Ask still shows: it can start the agent
    // it goes to.
    if props.panes.groups.is_empty() {
        let dock = props.dock.clone();
        return container
            .child(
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
                            .gap(16)
                            .items_center()
                            .justify_center()
                            // Weft's banner, as the web draws it.
                            .child(img_el("weft-banner").layer("woven mark").w(189).h(60))
                            .child(
                                div()
                                    .layer("woven said")
                                    .font_size(13)
                                    .color(palette::MUTED)
                                    .text(words::word("workspace.empty")),
                            ),
                    ),
            )
            .children(dock);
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
        .map(|(g_idx, g)| render_pane_group(props, g_idx, g, split))
        .collect();

    let grid = match (props.panes.layout, group_els.len()) {
        (_, 1) => {
            div().flex_1().self_stretch().flex_col().style("min-height", "0").children(group_els)
        }
        (SplitLayout::TwoRows, 2) => {
            let mut it = group_els.into_iter();
            let top = it.next().unwrap().border_bottom(palette::LINE);
            let bot = it.next().unwrap();
            div().flex_1().self_stretch().flex_col().child(top).child(bot)
        }
        (_, 2) => {
            let mut it = group_els.into_iter();
            let left = it.next().unwrap().border_right(palette::LINE);
            let right = it.next().unwrap();
            div().flex_1().self_stretch().flex_row().child(left).child(right)
        }
        (_, 3) => {
            let mut it = group_els.into_iter();
            let left = it.next().unwrap().border_right(palette::LINE);
            let top_right = it.next().unwrap().border_bottom(palette::LINE);
            let bot_right = it.next().unwrap();
            div()
                .flex_1()
                .self_stretch()
                .flex_row()
                .child(left)
                .child(div().flex_1().self_stretch().flex_col().child(top_right).child(bot_right))
        }
        _ => {
            let mut it = group_els.into_iter();
            let tl = it.next().unwrap().border_right(palette::LINE);
            let tr = it.next().unwrap();
            let bl = it.next().unwrap().border_right(palette::LINE);
            let br = it.next().unwrap();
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

    container = container.child(grid);

    // The docked Ask, or the focused pane's message row while its agent runs.
    if let Some(dock) = &props.dock {
        container = container.child(dock.clone());
    } else if let Some((client, s)) = focused_agent(props, focused_idx) {
        let files = props.file_matches.as_ref().map(|(found, chosen)| file_list(found, *chosen));
        container = container.children(render_foot(Foot {
            project: &client.root,
            name: &client.name,
            session: s,
            connected: client.is_connected(),
            draft: props.message_draft,
            typing: props.typing,
            files,
            menu: props.foot_menu,
            width: props.width,
            split,
            now: crate::tree_view::now_millis(),
            zone: client.zone,
        }));
    } else if let Some(group) = props.panes.groups.get(focused_idx)
        && let Some(active_tab) =
            group.tabs.get(group.active_tab.min(group.tabs.len().saturating_sub(1)))
        && let Some(info) = resolve_tab_info(props.clients, active_tab).filter(|i| i.running)
    {
        container = container.child(render_message_row(
            &info.project,
            &info.harness,
            props.message_draft,
            props.typing,
            props.file_matches.as_ref().map(|(found, chosen)| file_list(found, *chosen)),
        ));
    }

    container
}

/// The session of a tab's agent, when it runs with no terminal.
fn agent_of<'a>(
    props: &PanesProps<'a>,
    tab: &SavedPaneTab,
) -> Option<(&'a ProjectClient, &'a Session)> {
    let client = props.clients.iter().find(|c| c.root == tab.project)?;
    Some((client, client.agent(tab.pane)?))
}

fn focused_agent<'a>(
    props: &PanesProps<'a>,
    group: usize,
) -> Option<(&'a ProjectClient, &'a Session)> {
    let group = props.panes.groups.get(group)?;
    agent_of(props, group.tabs.get(group.active_tab.min(group.tabs.len().saturating_sub(1)))?)
}

/// What a tab shows: the agent's status shape when it is not plainly
/// running, its name (a team's agent by its team's and its own), and ⚡
/// in Turbo.
fn tab_label(
    props: &PanesProps,
    tab: &SavedPaneTab,
) -> (String, Option<(&'static str, &'static str)>, bool) {
    let client = props.clients.iter().find(|c| c.root == tab.project);
    let team = client.and_then(|c| crate::team::pane_of(&c.weaves, tab.pane));
    match resolve_tab_info(props.clients, tab) {
        Some(i) => {
            let state = if i.running { State::Running } else { State::Ended };
            let shape = crate::tree_view::status_shape(state, turns::needs_you(i.turn, i.asked));
            let name = match team {
                Some((team, agent)) => format!("{team} · {agent}"),
                None => format!("{} · {}", i.project, i.harness),
            };
            (name, Some(shape), i.turbo && i.running)
        }
        // An agent no longer known here has ended, as far as Weft can tell.
        None => {
            let proj = ProjectClient::name_of(&tab.project);
            let shape = crate::tree_view::status_shape(State::Ended, false);
            (proj, Some(shape), false)
        }
    }
}

/// The focused pane's own controls: its agent's terminal, or for one in a
/// terminal of its own the view switch, then the layout button.
fn render_view_controls(
    props: &PanesProps,
    g_idx: usize,
    active_idx: usize,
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
        return vec![terminal_button(&client.root, s, client.is_connected()), layout_btn];
    }
    let view = tab.map(|t| t.view).unwrap_or(PaneViewMode::Terminal);
    let seg = |selected: bool, layer: &str, mode: PaneViewMode, word: &str| {
        let mut el = div()
            .layer(if selected { format!("{layer} selected") } else { layer.to_string() })
            .on_click(PaneAct::SetView { group: g_idx, tab: active_idx, view: mode })
            .pad(4, 12)
            .font_size(12)
            .text(word.to_string());
        if selected {
            el = el.bg(palette::SELECTED_BG).color(palette::BLUE_BORDER).font_weight(600)
        } else {
            el = el.bg(palette::SURFACE).color(palette::MUTED)
        }
        el
    };
    let term = view == PaneViewMode::Terminal;
    let mut first =
        seg(term, "seg Terminal", PaneViewMode::Terminal, words::word("web.view.terminal"));
    let second = seg(
        !term,
        "seg Conversation",
        PaneViewMode::Conversation,
        words::word("web.view.conversation"),
    );
    first = first.border_right(if term { palette::BLUE_BORDER } else { palette::LINE });
    let switch =
        div().layer("view switch").flex_row().border(palette::LINE).child(first).child(second);
    vec![switch, layout_btn]
}

/// Split, one bar above the panes carries the view switch and the layout
/// button once, for the focused pane.
fn render_split_toolbar(props: &PanesProps, g_idx: usize, group: &SavedTabGroup) -> Element {
    let active_idx = group.active_tab.min(group.tabs.len().saturating_sub(1));
    let tab = group.tabs.get(active_idx);
    let focused = tab
        .map(|t| tab_label(props, t))
        .map(|(label, _, turbo)| if turbo { format!("{label} ⚡") } else { label });
    let mut info = div()
        .flex_row()
        .gap(6)
        .font_mono()
        .font_size(11)
        .color(palette::MUTED)
        .child(span(words::fill("panes.n", &[("n", &props.panes.groups.len().to_string())])));
    if let Some(f) = focused {
        info = info
            .child(span(words::word("panes.focused")))
            .child(span(f).color(palette::BLUE_BORDER).font_weight(600));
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
                .flex_row()
                .gap(8)
                .items_center()
                .children(render_view_controls(props, g_idx, active_idx, tab)),
        )
}

fn render_pane_group(
    props: &PanesProps,
    g_idx: usize,
    group: &SavedTabGroup,
    split: bool,
) -> Element {
    let active_idx = group.active_tab.min(group.tabs.len().saturating_sub(1));
    let active_tab = group.tabs.get(active_idx);
    let focused = props.panes.focused_group == g_idx;

    // The tabs scroll sideways and never shrink below their label; the one
    // in front is kept in view, and the view controls stay at the right.
    let mut tabs = div()
        .layer("tabs")
        .self_stretch()
        .flex_1()
        .flex_row()
        .style("min-width", "0")
        .style("overflow-x", "auto")
        .shows(active_idx);
    for (t_idx, tab) in group.tabs.iter().enumerate() {
        let is_active = t_idx == active_idx;
        let (label, shape, turbo) = tab_label(props, tab);
        let mut el = div()
            .layer(format!("tab {label}"))
            .on_click(PaneAct::SelectTab { group: g_idx, tab: t_idx })
            .on_right_click(PaneAct::TabMenu { group: g_idx, tab: t_idx })
            .drag(TabDrag { group: g_idx, tab: t_idx, label: label.clone(), shape })
            .drop_on(DropTarget::TabBar { group: g_idx, index: t_idx })
            .self_stretch()
            .shrink_0()
            .flex_row()
            .gap(6)
            .pad(0, if split { 12 } else { 16 })
            .items_center()
            .border_right(palette::LINE)
            .font_size(if split { 12 } else { 13 });
        let in_front = is_active && (focused || !split);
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
        el = el.child(div().style("white-space", "nowrap").text(label.clone()));
        // A job on its agent, such as a send, breathes beside its name.
        let busy = props
            .clients
            .iter()
            .find(|c| c.root == tab.project)
            .and_then(|c| c.job(|j| j.on.pane == Some(tab.pane)));
        if let Some(p) = busy {
            let said = p.now_step().map(crate::waiting::step_said).unwrap_or_default();
            el = el.child(crate::waiting::dot().layer("tab working").attr("title", said));
        }
        if turbo {
            el = el.child(span("⚡").font_size(11).color(palette::AMBER));
        }
        // Every tab's ✕ hides it; its agent runs on.
        el = el.child(
            span("✕")
                .layer(format!("close {label}"))
                .on_click(PaneAct::CloseTab { group: g_idx, tab: t_idx })
                .font_size(11)
                .color(if in_front { palette::MUTED } else { palette::DIM }),
        );
        tabs = tabs.child(el);
    }
    let mut tab_strip = div()
        .layer("tab strip")
        .self_stretch()
        .h(if split { 30 } else { 38 })
        .shrink_0()
        .flex_row()
        .bg(palette::SURFACE_ALT)
        .border_bottom(palette::LINE)
        .child(tabs);
    if !split {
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
                .children(render_view_controls(props, g_idx, active_idx, active_tab)),
        );
    }

    let body = if let Some(tab) = active_tab {
        match tab.view {
            PaneViewMode::Terminal if agent_of(props, tab).is_none() => {
                render_terminal_viewport(props, g_idx, tab, split)
            }
            _ => {
                let width = pane_width(props, props.panes.groups.len());
                with_file(props, tab, render_conversation_viewport(props, g_idx, tab), width)
            }
        }
    } else {
        div().flex_1().self_stretch()
    };
    // A pane Weft opens says what it waits for, on top, until it opened.
    let opening = active_tab
        .and_then(|t| props.clients.iter().find(|c| c.root == t.project)?.opening_of(t.pane));
    let body = match opening {
        Some(o) => div()
            .layer("pane with its opening")
            .flex_1()
            .self_stretch()
            .flex_col()
            .style("min-height", "0")
            .child(crate::waiting::pane_opening(o, std::time::Instant::now()))
            .child(body),
        None => body,
    };
    // A pane making a team has its panel beside it.
    let making =
        active_tab.and_then(|t| Some((t, props.making.get(&(t.project.clone(), t.pane))?)));
    let body = match making {
        Some((tab, m)) => div()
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
            .child(crate::sheets::render_making(&tab.project, tab.pane, m)),
        None => body,
    };

    // A dragged tab drops into this pane, or splits it right or down.
    let zone = |name: &str, target: DropTarget, [top, left, right, bottom]: [&str; 4]| {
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
    };
    let body = div()
        .flex_1()
        .self_stretch()
        .flex_col()
        .style("min-height", "0")
        .style("position", "relative")
        .child(body)
        .child(zone(
            "drop here",
            DropTarget::TabBar { group: g_idx, index: usize::MAX },
            ["0", "0", "50%", "50%"],
        ))
        .child(zone("drop right", DropTarget::EdgeRight { group: g_idx }, ["0", "50%", "0", "50%"]))
        .child(zone("drop down", DropTarget::EdgeDown { group: g_idx }, ["50%", "0", "0", "0"]));

    let mut pane_col = div()
        .layer(format!("pane group {g_idx}"))
        .flex_1()
        .self_stretch()
        .flex_col()
        .style("min-height", "0")
        .style("position", "relative")
        .child(tab_strip)
        .child(body);

    if props.layout_menu_pane == Some(g_idx) {
        pane_col = pane_col.child(render_layout_menu(g_idx));
    }

    pane_col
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

/// A tab's right-click menu, as a browser's: close it, the others, or those
/// after it; one that would close nothing is left out. Each hides; the
/// agents run on.
pub fn render_tab_menu(m: &TabMenu, tabs: usize) -> Element {
    let (group, tab) = (m.group, m.tab);
    let item = |layer: &str, word: &str, act: Option<PaneAct>| {
        act.map(|act| {
            div().layer(layer).on_click(act).self_stretch().pad(7, 14).text(words::word(word))
        })
    };
    div()
        .layer("tab menu")
        .style("position", "absolute")
        .style("left", format!("{:.0}px", m.x))
        .style("top", format!("{:.0}px", m.y))
        .w(220)
        .pad(6, 0)
        .flex_col()
        .bg(palette::SURFACE)
        .border(palette::LINE)
        .panel_corners()
        .font_size(13)
        .children(item("tab menu Close", "tab.close", Some(PaneAct::CloseTab { group, tab })))
        .children(item(
            "tab menu Close other tabs",
            "tab.close_others",
            (tabs > 1).then_some(PaneAct::CloseOtherTabs { group, tab }),
        ))
        .children(item(
            "tab menu Close tabs to the right",
            "tab.close_right",
            (tab + 1 < tabs).then_some(PaneAct::CloseTabsRight { group, tab }),
        ))
}

/// How wide a pane is: the panes side by side share the width evenly.
fn pane_width(props: &PanesProps, groups: usize) -> f32 {
    let across = match (props.panes.layout, groups) {
        (_, 1) | (SplitLayout::TwoRows, 2) => 1.0,
        _ => 2.0,
    };
    props.width / across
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

fn render_terminal_viewport(
    props: &PanesProps,
    g_idx: usize,
    tab: &SavedPaneTab,
    split: bool,
) -> Element {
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
    // Split, the focused pane is framed; alone, it needs no frame.
    if split && is_focused {
        pane = pane.style("border", format!("2px solid {}", palette::BLUE_BORDER));
    }
    // An agent that ended says so where its terminal was.
    if let Some(info) = resolve_tab_info(props.clients, tab).filter(|i| !i.running) {
        return pane.child(
            div()
                .layer("agent ended")
                .font_size(14)
                .color(palette::MUTED)
                .text(words::say("agent.ended", &info.harness)),
        );
    }
    // The window paints the pane's own terminal here.
    let back = props
        .clients
        .iter()
        .find(|c| c.root == tab.project)
        .and_then(|c| c.view(tab.pane))
        .is_some_and(|v| v.scroll_offset() > 0);
    let pane = pane
        .style("position", "relative")
        .child(terminal_el(&tab.project, tab.pane).layer("terminal").self_stretch().flex_1());
    if back { pane.child(to_end(&tab.project, tab.pane)) } else { pane }
}

/// The id a pane's conversation scroll is kept under.
pub(crate) fn conversation_id(project: &std::path::Path, pane: u32) -> String {
    format!("{} {}", project.display(), pane)
}

/// Over a pane scrolled away from its newest line, bottom right: the way back to it.
fn to_end(project: &std::path::Path, pane: u32) -> Element {
    div()
        .layer("scroll to end")
        .aria_label(words::word("panes.to_end"))
        .on_click(PaneAct::ToEnd { project: project.to_path_buf(), pane })
        .style("position", "absolute")
        .style("right", "20px")
        .style("bottom", "20px")
        .style("width", "32px")
        .style("height", "32px")
        .flex_row()
        .items_center()
        .justify_center()
        .bg(palette::SURFACE)
        .border(palette::LINE_HOVER)
        .font_size(16)
        .color(palette::TEXT)
        .text("↓")
}

/// What stands in an agent's conversation besides what was said: each
/// request answered, and each Eval of it, which opens.
fn kept_of(props: &PanesProps, client: &ProjectClient, s: &Session) -> Vec<(i64, Element)> {
    let talk = props.talks.get(&(client.root.clone(), s.pane));
    let answered = talk.into_iter().flat_map(|t| &t.answered).map(|(at, said)| {
        let note = div()
            .layer("answered")
            .self_stretch()
            .flex_row()
            .justify_center()
            .font_mono()
            .font_size(11)
            .color(palette::DIM)
            .text(said.clone());
        (*at, note)
    });
    let evals =
        client.work.record.evals.iter().filter(|e| {
            e.of.as_ref().is_some_and(|of| s.unit.as_deref() == Some(of.unit.as_str()))
        });
    let evals = evals.enumerate().filter_map(|(n, e)| {
        let (at, r) = (turns::millis(e.completed_at.as_deref()?)?, e.report?);
        let found = weft_core::eval_line::found(
            r.faults + r.against_decisions + r.earlier_open,
            r.cannot_settle,
        );
        let clock = crate::tree_view::clock(at, client.zone);
        let said = format!("{} {} · {clock} · {found} ›", words::word("evline.eval"), n + 1);
        let open =
            crate::action::SheetAct::EvalView { project: client.root.clone(), eval: e.id.clone() };
        let link = div()
            .layer(format!("eval {}", n + 1))
            .on_click(open)
            .self_stretch()
            .font_size(13)
            .color(palette::BLUE_BORDER)
            .text(said);
        Some((at, link))
    });
    let mut all: Vec<_> = answered.chain(evals).collect();
    all.sort_by_key(|(at, _)| *at);
    all
}

/// A message of the person's.
fn person(text: &str, beside: &str) -> Element {
    div()
        .layer("msg you")
        .self_stretch()
        .style("position", "relative")
        .flex_col()
        .gap(4)
        .style("padding", "12px 16px 12px 19px")
        .bg(palette::SURFACE)
        .border(palette::LINE)
        .child(edge_bar("left", 3, palette::BLUE_BORDER))
        .child(
            div()
                .self_stretch()
                .flex_row()
                .justify_between()
                .font_mono()
                .font_size(11)
                .child(span("YOU").font_weight(600).color(palette::BLUE_BORDER))
                .child(span(beside).color(palette::DIM)),
        )
        .child(div().font_size(14).style("line-height", "21px").text(text))
}

fn render_conversation_viewport(props: &PanesProps, g_idx: usize, tab: &SavedPaneTab) -> Element {
    let info = resolve_tab_info(props.clients, tab);
    let harness = info.as_ref().map(|i| i.harness.clone()).unwrap_or_default();
    let agent = agent_of(props, tab);
    // An agent with no terminal asks in its conversation, not in a line of it.
    let needs_you =
        agent.is_none() && info.as_ref().is_some_and(|i| turns::needs_you(i.turn, i.asked));
    let zone = props.clients.iter().find(|c| c.root == tab.project).map_or(0, |c| c.zone);

    let has_items = props.conversations.contains_key(&(tab.project.clone(), tab.pane));
    let supports_conversation = has_items
        || props
            .clients
            .iter()
            .find(|c| c.root == tab.project)
            .and_then(|c| c.harnesses.find(&harness))
            .map(|h| h.conversation.is_some())
            .unwrap_or(true);

    // The blocks are the scroll's own children, so one that was at the top
    // stays there when an older page goes in above it.
    let mut chat_col = Vec::new();

    if !supports_conversation {
        chat_col.push(
            div()
                .layer("conversation unreadable")
                .self_stretch()
                .font_size(14)
                .color(palette::MUTED)
                .text(words::say("web.conversation.unreadable", &harness)),
        );
    } else if let Some(items) = props.conversations.get(&(tab.project.clone(), tab.pane)) {
        // The page before, while it is read or when it could not be.
        if let Some(el) =
            reading(props, &tab.project, crate::daemon::Then::Older { pane: tab.pane })
        {
            chat_col.push(el);
        }
        chat_col.extend(conversation_blocks(
            items,
            &harness,
            (&tab.project, tab.pane),
            props.files,
            props.unfolded_steps,
            (needs_you, zone),
            agent.map(|(client, s)| kept_of(props, client, s)).unwrap_or_default(),
        ));
    }
    if let Some((client, s)) = agent {
        let view = client.view(tab.pane);
        let landed = view.into_iter().flat_map(|v| &v.landed);
        chat_col.extend(landed.map(|m| person(&m.text, &crate::tree_view::clock(m.at, zone))));
        let sending = words::word("session.sending");
        chat_col.extend(s.sending.iter().map(|m| person(&m.text, sending)));
        chat_col.extend(render_stopped(s, zone));
        let answering =
            props.talks.get(&(tab.project.clone(), tab.pane)).and_then(|t| t.answering.as_ref());
        chat_col.extend(answering.and_then(|a| {
            let focus =
                if props.panes.focused_group == g_idx { props.focus } else { Focus::Terminal };
            render_request(&tab.project, &client.name, s, a, focus)
        }));
    }

    // Nothing read yet: lines that breathe while it comes, or why it could not be.
    if supports_conversation && !has_items {
        let then = crate::daemon::Then::Conversation { pane: tab.pane };
        chat_col.extend(reading(props, &tab.project, then));
    }

    if needs_you {
        chat_col.push(
            div()
                .layer("waiting line")
                .self_stretch()
                .pad(8, 14)
                .bg(palette::AMBER_BG)
                .border(palette::AMBER_BORDER)
                .font_size(12)
                .color(palette::AMBER)
                .text(words::word("web.waiting.for_you")),
        );
    }

    let id = conversation_id(&tab.project, tab.pane);
    let scroll = div()
        .layer("pane conversation")
        .id(id.clone())
        .self_stretch()
        .flex_1()
        .flex_col()
        .pad(24, 20)
        .items_center()
        .bg(palette::TERMINAL_BG)
        .gap(16)
        .style("min-height", "0")
        .style("overflow-y", "auto")
        .style("overflow-x", "hidden")
        .at_top(PaneAct::Older { project: tab.project.clone(), pane: tab.pane })
        .children(chat_col.into_iter().map(|block| block.style("max-width", "740px")));
    div()
        .layer("pane conversation box")
        .self_stretch()
        .flex_1()
        .flex_col()
        .style("min-height", "0")
        .style("position", "relative")
        .child(scroll)
        .child(to_end(&tab.project, tab.pane).ends("pane conversation", &id))
}

/// A conversation's read while it comes, or why it could not be read.
fn reading(
    props: &PanesProps,
    project: &std::path::Path,
    then: crate::daemon::Then,
) -> Option<Element> {
    let c = props.clients.iter().find(|c| c.root == project)?;
    if c.owes(&then) {
        return Some(crate::waiting::loading(&[520, 640, 380]).style("width", "100%"));
    }
    let why = c.refused.get(&then)?;
    let again = crate::action::SheetAct::TryAgain { project: project.to_path_buf(), then };
    Some(crate::waiting::failed(crate::waiting::could_not_read(why), Some(again.into())))
}

/// The conversation's blocks, in order.
fn conversation_blocks(
    items: &[Item],
    harness: &str,
    (project, pane): (&std::path::Path, u32),
    files: &crate::files::Files,
    unfolded_steps: &HashSet<(PathBuf, u32, usize)>,
    (waiting, zone): (bool, i64),
    kept: Vec<(i64, Element)>,
) -> Vec<Element> {
    let mut kept = kept.into_iter().peekable();
    // The last thing the agent said leads with its state: the square while it
    // waits for you, the circle otherwise.
    let mut chat_col = Vec::new();
    let last_agent = items.iter().rposition(|it| it.kind == Kind::Agent);
    // Map call IDs to settled outcomes
    let mut outcomes: HashMap<&str, Option<bool>> = HashMap::new();
    for item in items {
        if item.kind == Kind::Outcome
            && let Some(call) = item.call.as_deref()
        {
            outcomes.insert(call, item.failed);
        }
    }

    let mut i = 0;
    let mut block_idx = 0usize;
    let mut agent_msg_count = 0usize;

    while i < items.len() {
        // What Weft keeps of it stands where it happened.
        while let Some(at) = items[i].at
            && let Some((_, el)) = kept.next_if(|(kept, _)| *kept <= at)
        {
            chat_col.push(el);
        }
        match items[i].kind {
            Kind::Person => {
                let text = items[i].text.as_deref().unwrap_or("");
                let clock =
                    items[i].at.map_or_else(String::new, |at| crate::tree_view::clock(at, zone));
                chat_col.push(person(text, &clock).id(items[i].id.clone()));
                i += 1;
            }
            Kind::Agent => {
                agent_msg_count += 1;
                let layer = if agent_msg_count == 1 {
                    format!("msg {harness}")
                } else {
                    format!("msg {harness} {agent_msg_count}")
                };
                let text = items[i].text.as_deref().unwrap_or("");
                let clock =
                    items[i].at.map_or_else(String::new, |at| crate::tree_view::clock(at, zone));
                let (shape, colour) = if waiting && last_agent == Some(i) {
                    ("■", palette::AMBER)
                } else {
                    ("●", palette::TEAL)
                };
                chat_col.push(
                    div()
                        .layer(layer)
                        .id(items[i].id.clone())
                        .self_stretch()
                        .style("position", "relative")
                        .flex_col()
                        .gap(4)
                        .style("padding", "4px 0 4px 16px")
                        .child(edge_bar("left", 2, palette::LINE))
                        .child(
                            div()
                                .flex_row()
                                .gap(8)
                                .items_baseline()
                                .font_mono()
                                .font_size(11)
                                .child(
                                    span(format!("{shape} {harness}"))
                                        .font_weight(600)
                                        .color(colour),
                                )
                                .child(span(clock).color(palette::DIM)),
                        )
                        .child(crate::markdown_view::message(text))
                        .children(files_named(
                            &items[i],
                            (project, pane),
                            files.unfolded.contains(&(
                                project.to_path_buf(),
                                pane,
                                items[i].id.clone(),
                            )),
                            files.of(project, pane).map(|v| v.file.path.as_str()),
                        )),
                );
                i += 1;
            }
            Kind::Step => {
                let mut steps_group = Vec::new();
                while i < items.len() {
                    if items[i].kind == Kind::Step {
                        steps_group.push(&items[i]);
                        i += 1;
                    } else if items[i].kind == Kind::Outcome {
                        i += 1;
                    } else {
                        break;
                    }
                }
                let is_open = unfolded_steps.contains(&(project.to_path_buf(), pane, block_idx));
                // Named by its last step: steps an older page adds go in before it.
                let last = steps_group.last().map(|s| s.id.clone()).unwrap_or_default();
                let block =
                    render_step_block(&steps_group, &outcomes, project, pane, block_idx, is_open);
                chat_col.push(block.id(last));
                block_idx += 1;
            }
            Kind::Outcome => {
                i += 1;
            }
        }
    }
    chat_col.extend(kept.map(|(_, el)| el));
    chat_col
}

/// The chips for the files an agent's message named, under its words.
fn files_named(
    item: &Item,
    at: (&std::path::Path, u32),
    unfolded: bool,
    open: Option<&str>,
) -> Option<Element> {
    let refs: Vec<_> = item.refs.iter().collect();
    (!refs.is_empty()).then(|| {
        crate::files::chips(&refs, at, &item.id, unfolded, open).style("padding-top", "6px")
    })
}

fn render_step_block(
    steps: &[&Item],
    outcomes: &HashMap<&str, Option<bool>>,
    project: &std::path::Path,
    pane: u32,
    block_idx: usize,
    is_open: bool,
) -> Element {
    let n = steps.len();
    let count_label = if n == 1 {
        words::word("web.steps.one").to_string()
    } else {
        words::fill("web.steps.many", &[("n", &n.to_string())])
    };
    let caret = if is_open { "▾" } else { "▸" };
    let toggle_act =
        PaneAct::ToggleSteps { project: project.to_path_buf(), pane, block: block_idx };

    let mut box_el = div()
        .layer(if is_open { "tool steps open" } else { "tool steps folded" })
        .on_click(toggle_act)
        .self_stretch()
        .style("position", "relative")
        .flex_col()
        .gap(4)
        .style("padding", "8px 14px 8px 16px")
        .bg(palette::SURFACE_ALT)
        .border(palette::LINE)
        .child(edge_bar("left", 2, palette::TEAL))
        .font_mono()
        .font_size(12)
        .style("line-height", "18px");
    let mut head = div()
        .color(palette::MUTED)
        .style("white-space", "nowrap")
        .text(format!("{caret} {count_label}"));
    if is_open {
        head = head.style("padding", "0 0 4px 0").border_bottom(palette::LINE);
    }
    box_el = box_el.child(head);

    if is_open {
        for s in steps {
            let tool = s.tool.as_deref().unwrap_or("Tool");
            let arg = s.arg.as_deref().unwrap_or("");
            let failed =
                s.call.as_deref().and_then(|c| outcomes.get(c).copied().flatten()).or(s.failed);
            let (badge, badge_color) = match failed {
                Some(true) => ("✗", palette::RED),
                Some(false) => ("✓", palette::TEAL),
                None => (words::word("web.step.running"), palette::MUTED),
            };
            box_el = box_el.child(
                div()
                    .layer(format!("step {tool}"))
                    .flex_row()
                    .gap(12)
                    .items_baseline()
                    .child(div().shrink_0().color(badge_color).text(badge))
                    .child(div().w(64).shrink_0().color(palette::TEXT).text(tool))
                    .child(
                        div()
                            .flex_1()
                            .color(palette::MUTED)
                            .style("white-space", "nowrap")
                            .style("overflow", "hidden")
                            .style("text-overflow", "ellipsis")
                            .text(arg),
                    ),
            );
        }
    }

    box_el
}

/// A paperclip, drawn in the muted ink.
const PAPERCLIP: &str = concat!(
    r##"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 24 24" fill="none" "##,
    r##"stroke="#a2adbd" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">"##,
    r##"<path d="M21.44 11.05l-9.19 9.19a6 6 0 0 1-8.49-8.49l9.19-9.19a4 4 0 0 1 5.66 5.66l-9.2 9.19a2 2 0 0 1-2.83-2.83l8.49-8.48"/></svg>"##
);

/// The message row: the paperclip for any file, the field with the files its
/// `@` word lists over it, and send.
fn render_message_row(
    project: &str,
    harness: &str,
    draft: &str,
    typing: bool,
    files: Option<Element>,
) -> Element {
    let placeholder =
        words::fill("desktop.message.placeholder", &[("project", project), ("harness", harness)]);
    div()
        .layer("the message row")
        .self_stretch()
        .flex_row()
        .gap(8)
        .pad(10, 16)
        .items_center()
        .bg(palette::SURFACE_ALT)
        .border_top(palette::LINE)
        .child(
            div()
                .layer("attach a file")
                .aria_label(words::word("desktop.attach"))
                .on_click(PaneAct::AttachFile)
                .w(40)
                .h(40)
                .flex_row()
                .items_center()
                .justify_center()
                .bg(palette::SURFACE)
                .border(palette::LINE)
                .child(svg_el(PAPERCLIP.to_string()).w(16).h(16)),
        )
        .child(
            div()
                .layer("message field")
                .style("position", "relative")
                .flex_1()
                .flex_col()
                .child(
                    input_el(Focus::Message)
                        .self_stretch()
                        .pad(9, 12)
                        .bg(palette::SURFACE)
                        .border(if typing { palette::BLUE_BORDER } else { palette::LINE })
                        .placeholder(placeholder)
                        .font_size(13)
                        .color(palette::TEXT)
                        .text(draft.to_string()),
                )
                .children(files),
        )
        .child(
            div()
                .layer("send message button")
                .on_click(PaneAct::SendMessage)
                .flex_row()
                .pad(9, 14)
                .items_center()
                .bg(palette::BLUE)
                .border(palette::BLUE_BORDER)
                .child(div().font_size(13).font_weight(700).color(palette::CANVAS).text("▶")),
        )
}

/// The files the message field's `@` word lists, over the field and as wide
/// as it: each its name and its folder, the picked one marked.
fn file_list(found: &[&str], chosen: usize) -> Element {
    let list = div()
        .layer("file list")
        .flex_col()
        .pad(6, 0)
        .bg(palette::SURFACE)
        .border(palette::LINE)
        .panel_corners()
        .children(found.iter().enumerate().map(|(i, path)| {
            let (folder, name) = path.rsplit_once('/').unwrap_or(("", path));
            let on = i == chosen;
            let row = div()
                .layer(format!("file {path}"))
                .on_click(PaneAct::PickFile(path.to_string()))
                .style("position", "relative")
                .flex_row()
                .items_baseline()
                .gap(10)
                .pad(6, 14)
                .style("white-space", "nowrap")
                .child(
                    div()
                        .font_size(13)
                        .font_weight(if on { 600 } else { 400 })
                        .color(palette::TEXT)
                        .text(name.to_string()),
                )
                .child(
                    div()
                        .flex_1()
                        .font_mono()
                        .font_size(11)
                        .color(palette::DIM)
                        .style("overflow", "hidden")
                        .style("text-overflow", "ellipsis")
                        .text(folder.to_string()),
                );
            if on {
                row.bg(palette::SELECTED_BG).child(edge_bar("left", 3, palette::BLUE_BORDER))
            } else {
                row
            }
        }));
    // Over the field, 6 px above it.
    div()
        .style("position", "absolute")
        .style("bottom", "100%")
        .style("left", "0px")
        .style("right", "0px")
        .style("padding-bottom", "6px")
        .child(list)
}

/// What a tab's agent is, as its project last said.
struct TabInfo {
    project: String,
    harness: String,
    turn: Option<Turn>,
    /// Its turn ended with a reply asking the person.
    asked: bool,
    turbo: bool,
    running: bool,
}

fn resolve_tab_info(clients: &[ProjectClient], tab: &SavedPaneTab) -> Option<TabInfo> {
    let client = clients.iter().find(|c| c.root == tab.project)?;
    let asked = client.sessions.iter().any(|s| s.pane == Some(tab.pane) && s.asked);
    if let Some(p) = client.view(tab.pane) {
        return Some(TabInfo {
            project: client.name.clone(),
            harness: p.harness.clone(),
            turn: p.turn,
            asked,
            turbo: p.turbo,
            running: p.running,
        });
    }
    let s = client.sessions.iter().find(|s| s.pane == Some(tab.pane))?;
    Some(TabInfo {
        project: client.name.clone(),
        harness: s.harness.clone(),
        turn: s.turn,
        asked,
        turbo: client.turbo,
        running: s.state == weft_core::sessions::State::Running,
    })
}
