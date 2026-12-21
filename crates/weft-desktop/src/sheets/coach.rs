//! A team's coach: its pane, where the person asks it for any
//! change to the team; beside it what went wrong since its last round, the
//! change it proposed with Drop, Test and Save, and every change it made,
//! with Undo. Each opens on its own.

use std::path::Path;

use weft_core::words::{fill, word};

use super::SheetProps;
use super::team::{eyebrow, model, sign, small};
use crate::action::TeamAct;
use crate::gpui::{Element, div, edge_bar, palette, terminal_el};
use crate::icons::Icon;
use crate::team::{Change, Coach, Proposed, Wrong};
use crate::ui::{Size, Tone, button, icon_only};

/// A box of rows, a line between each.
fn boxed(layer: &str, rows: Vec<Element>) -> Element {
    super::team::boxed(layer, rows).style("overflow", "hidden")
}

/// One line of a box: its words over a small line, and what sits right.
fn ln(layer: String, title: Element, about: &str, right: Option<Element>) -> Element {
    let words = div()
        .flex_1()
        .style("min-width", "0px")
        .flex_col()
        .gap(1)
        .child(title)
        .children((!about.is_empty()).then(|| small(about.to_string(), palette::MUTED)));
    div()
        .layer(layer)
        .self_stretch()
        .flex_row()
        .items_center()
        .gap(10)
        .pad(7, 12)
        .font_size(13)
        .child(words)
        .children(right)
}

fn wrong_row(w: &Wrong, largest: bool) -> Element {
    let count = w.count.map(|n| {
        div().shrink_0().font_mono().font_size(12).color(palette::MUTED).text(n.to_string())
    });
    let mut row = ln(format!("wrong {}", w.title), div().text(w.title.clone()), &w.about, count);
    if let Some(kind) = &w.kind {
        row = row.on_click(TeamAct::Wrong(kind.clone()));
    }
    match largest {
        true => row.style("position", "relative").bg(palette::SURFACE_ALT).child(edge_bar(
            "left",
            2,
            palette::BLUE_BORDER,
        )),
        false => row,
    }
}

fn change_row(c: &Change) -> Element {
    let colour = if c.undone { palette::MUTED } else { palette::TEXT };
    let undo = (!c.undone)
        .then(|| sign("btn Undo", "team.undo", Icon::Undo, TeamAct::Undo(c.commit.clone())));
    ln(format!("change {}", c.line), div().color(colour).text(c.line.clone()), &c.about, undo)
        .on_click(TeamAct::Edits(c.commit.clone()))
}

/// What sits beside the coach's pane.
fn side(coach: &Coach) -> Element {
    let mut side = div()
        .layer("beside the coach")
        .w(400)
        .shrink_0()
        .self_stretch()
        .flex_col()
        .style("min-height", "0px")
        .style("overflow-y", "auto")
        .child(eyebrow(&coach.since, 4));
    let wrong: Vec<Element> = match coach.wrong.is_empty() {
        true => vec![ln(
            "wrong none".into(),
            div().color(palette::MUTED).text(word("team.nothing_wrong")),
            "",
            None,
        )],
        false => coach
            .wrong
            .iter()
            .enumerate()
            .map(|(i, w)| wrong_row(w, i == 0 && w.count.is_some()))
            .collect(),
    };
    side = side.child(boxed("went wrong", wrong));
    if let Some(p) = &coach.proposed {
        let files = div()
            .font_mono()
            .style("font-size", "11.5px")
            .color(palette::BLUE_BORDER)
            .text(p.edits.iter().map(|e| e.file.as_str()).collect::<Vec<_>>().join(" · "));
        let acts = div()
            .self_stretch()
            .flex_row()
            .gap(8)
            .justify_end()
            .children(proposal_acts(p, Size::Bar));
        let proposed = div()
            .layer("proposed")
            .self_stretch()
            .flex_col()
            .gap(6)
            .pad(10, 12)
            .font_size(13)
            .bg(palette::SURFACE)
            .border(palette::LINE)
            .child(div().text(p.line.clone()))
            .children((!p.edits.is_empty()).then_some(files))
            .child(acts)
            .on_click(TeamAct::Edits(p.id.clone()));
        side = side.child(eyebrow(word("team.proposed"), 12)).child(proposed);
    }
    if !coach.changes.is_empty() {
        let changes = coach.changes.iter().map(change_row).collect();
        side = side.child(eyebrow(word("team.changes"), 12)).child(boxed("changes", changes));
    }
    side
}

pub(super) fn render(props: &SheetProps, project: &Path, weave: &str) -> Element {
    let sheet = div()
        .layer("coach")
        .flex_1()
        .self_stretch()
        .flex_col()
        .style("min-width", "0px")
        .style("min-height", "0px");
    let page = div()
        .flex_1()
        .self_stretch()
        .flex_col()
        .gap(16)
        .style("min-width", "0px")
        .style("min-height", "0px")
        .style("padding", "16px 20px");
    let Some(team) = model(props, project, weave) else { return sheet };
    let Some(coach) = &team.coach else { return sheet };
    let back = TeamAct::Show { project: project.to_path_buf(), weave: weave.to_string() };
    let title = div()
        .font_size(18)
        .font_weight(600)
        .text(fill("team.coach_title", &[("team", &team.title)]));
    let about = [coach.name.as_str(), coach.app.as_str(), word("team.coach_about")];
    let about: Vec<&str> = about.into_iter().filter(|s| !s.is_empty()).collect();
    let head = div()
        .layer("coach head")
        .self_stretch()
        .flex_row()
        .items_center()
        .gap(12)
        .child(
            div()
                .flex_1()
                .style("min-width", "0px")
                .flex_col()
                .gap(2)
                .child(title)
                .child(small(about.join(" · "), palette::MUTED).font_size(12)),
        )
        .children(coach.state.as_ref().map(|s| {
            div().shrink_0().font_mono().font_size(12).color(palette::TEAL).text(format!("● {s}"))
        }))
        .child(icon_only("btn Close", Icon::Close, word("team.close")).on_click(back));
    let mut term = div()
        .layer("coach pane")
        .flex_1()
        .self_stretch()
        .flex_col()
        .style("min-width", "0px")
        .style("min-height", "0px")
        .style("overflow", "hidden")
        .bg(palette::TERMINAL_BG)
        .border(palette::LINE)
        .panel_corners();
    // An agent that runs in a terminal has no conversation here.
    term = match (&props.talk, coach.pane) {
        (Some(talk), _) => term.child(talk.clone()).children(props.foot.clone()),
        (None, Some(pane)) => term
            .style("position", "relative")
            .style("padding", "14px 16px")
            .child(terminal_el(project, pane).layer("terminal").self_stretch().flex_1()),
        (None, None) => term,
    };
    let cols = div()
        .self_stretch()
        .flex_1()
        .flex_row()
        .gap(16)
        .style("min-height", "0px")
        .child(term)
        .child(side(coach));
    sheet.child(page.child(head).child(cols))
}

/// What the person may do with a change that waits: let it go, try it, keep it.
pub(super) fn proposal_acts(p: &Proposed, size: Size) -> Vec<Element> {
    let save = TeamAct::SaveProposal(p.id.clone());
    vec![
        sign("btn Drop", "team.drop", Icon::Bin, TeamAct::DropProposal(p.id.clone())),
        test_button(p, size),
        button("btn Save", word("team.save"), save, Tone::Primary, size),
    ]
}

/// Test, or Testing while the team's test round runs with the change: then
/// faint, and it does nothing.
fn test_button(p: &Proposed, size: Size) -> Element {
    let label = if p.testing { word("team.testing_button") } else { word("team.test") };
    let act = TeamAct::TestProposal(p.id.clone());
    let el = button("btn Test", label, act, Tone::Plain, size);
    if !p.testing {
        return el;
    }
    let mut el = el.style("opacity", "0.45");
    el.action = None;
    el
}
