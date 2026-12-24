//! New team and Change (cards 20.4, 20.6): the agent that makes or changes
//! the team with the person, picked from the project's harnesses. It opens
//! in a pane of its own with the weave skill.

use std::path::Path;

use weft_core::words::{fill, word};

use super::SheetProps;
use super::team::btn;
use crate::action::{SheetAct, TeamAct};
use crate::gpui::{Element, div, palette};

/// The sheet's title and the line under it.
fn said(project: &str, change: Option<&str>) -> (String, &'static str) {
    match change {
        Some(team) => (
            fill("team.change_in", &[("team", &crate::team::title_of(team))]),
            word("team.pick_agent_change"),
        ),
        None => (fill("team.new_in", &[("project", project)]), word("team.pick_agent")),
    }
}

/// One harness to pick: its box, filled when picked. One not ready (the
/// words key says why) is greyed, says why, and cannot be picked.
fn option(name: &str, picked: bool, not_ready: Option<&'static str>) -> Element {
    if let Some(why) = not_ready {
        return div()
            .layer(format!("agent {name}"))
            .self_stretch()
            .h(43)
            .flex_row()
            .items_center()
            .gap(12)
            .pad(0, 14)
            .font_size(16)
            .color(palette::DIM)
            .child(
                div()
                    .w(12)
                    .h(12)
                    .shrink_0()
                    .style("border", format!("1px solid {}", palette::LINE))
                    .style("border-radius", "2px"),
            )
            .child(div().flex_1().text(name.to_string()))
            .child(div().layer("agent not ready").font_size(12).text(word(why)));
    }
    let mut mark = div()
        .w(12)
        .h(12)
        .shrink_0()
        .flex_row()
        .items_center()
        .justify_center()
        .style(
            "border",
            format!("1px solid {}", if picked { palette::BLUE_BORDER } else { palette::MUTED }),
        )
        .style("border-radius", "2px");
    if picked {
        mark = mark.child(div().w(6).h(6).bg(palette::BLUE_BORDER));
    }
    let row = div()
        .layer(format!("agent {name}"))
        .on_click(TeamAct::Pick(name.to_string()))
        .self_stretch()
        .h(43)
        .flex_row()
        .items_center()
        .gap(12)
        .pad(0, 14)
        .font_size(16)
        .child(mark)
        .child(div().text(name.to_string()));
    match picked {
        true => row.bg(palette::SELECTED_BG).color(palette::BLUE_BORDER),
        false => row,
    }
}

pub(super) fn render(props: &SheetProps, project: &Path, change: Option<&str>) -> Element {
    let name = crate::daemon::ProjectClient::name_of(project);
    let (title, caption) = said(&name, change);
    let harnesses = props.client(project).map(|c| &c.harnesses);
    let names: Vec<&str> =
        harnesses.into_iter().flat_map(|h| h.iter()).map(|h| h.name.as_str()).collect();
    let not_ready = props.not_ready;
    let ready: Vec<&str> = names.iter().copied().filter(|&h| not_ready(h).is_none()).collect();
    let picked =
        props.team.harness.as_deref().filter(|h| ready.contains(h)).or(ready.first().copied());
    let rows = names.iter().map(|&h| option(h, Some(h) == picked, not_ready(h))).collect();
    let head = div()
        .layer("head")
        .self_stretch()
        .shrink_0()
        .h(46)
        .flex_row()
        .items_center()
        .pad(0, 20)
        .border_bottom(palette::LINE)
        .font_size(16)
        .font_weight(600)
        .text(title);
    let body = div()
        .self_stretch()
        .flex_1()
        .flex_col()
        .gap(14)
        .pad(20, 20)
        .style("min-height", "0px")
        .style("overflow-y", "auto")
        .child(div().font_size(15).color(palette::MUTED).text(caption))
        .child(super::team::boxed("your agents", rows));
    let foot = div()
        .self_stretch()
        .shrink_0()
        .h(58)
        .flex_row()
        .items_center()
        .justify_end()
        .gap(10)
        .pad(0, 20)
        .border_top(palette::LINE)
        .child(btn("btn Cancel", word("act.cancel"), SheetAct::Back, false, true))
        .child(match picked {
            // No agent here can start a team yet: Start rests.
            None => crate::gpui::Element {
                action: None,
                ..btn("btn Start", word("act.start"), TeamAct::Make, true, true)
            }
            .style("opacity", "0.45"),
            Some(_) => btn("btn Start", word("act.start"), TeamAct::Make, true, true),
        });
    div()
        .layer("make team")
        .flex_1()
        .self_stretch()
        .flex_col()
        .style("min-width", "0px")
        .child(head)
        .child(body)
        .child(foot)
}
