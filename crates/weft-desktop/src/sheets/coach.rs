//! A team's coach (card 20.6): its pane, where the person asks it for any
//! change to the team; beside it what went wrong since its last round, the
//! change it proposed with Drop and Save, and every change it made, with
//! Undo.

use std::path::Path;

use weft_core::words::{fill, word};

use super::SheetProps;
use super::team::{eyebrow, model, small};
use crate::action::TeamAct;
use crate::gpui::{Element, div, edge_bar, palette, terminal_el};
use crate::team::{Change, Coach, Proposed, Wrong};
use crate::ui::{Size, Tone, button};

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
    let row = ln(format!("wrong {}", w.title), div().text(w.title.clone()), &w.about, count);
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
    let undo = (!c.undone).then(|| {
        let label = word("team.undo");
        button(
            format!("btn {label}"),
            label,
            TeamAct::Undo(c.commit.clone()),
            Tone::Plain,
            Size::Row,
        )
    });
    ln(format!("change {}", c.line), div().color(colour).text(c.line.clone()), &c.about, undo)
}

/// What sits beside the coach's pane.
fn side(coach: &Coach) -> Element {
    let mut side = div()
        .layer("beside the coach")
        .w(400)
        .shrink_0()
        .self_stretch()
        .flex_col()
        .gap(8)
        .style("min-height", "0px")
        .style("overflow-y", "auto")
        .child(eyebrow(&coach.since, 0));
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
            .text(p.files.join(" · "));
        let acts = div()
            .self_stretch()
            .flex_row()
            .gap(8)
            .justify_end()
            .child(button(
                "btn Drop",
                word("team.drop"),
                TeamAct::DropProposal(p.id.clone()),
                Tone::Plain,
                Size::Row,
            ))
            .child(test_button(p))
            .child(button(
                "btn Save",
                word("team.save"),
                TeamAct::SaveProposal(p.id.clone()),
                Tone::Primary,
                Size::Row,
            ));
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
            .children((!p.files.is_empty()).then_some(files))
            .child(acts);
        side = side.child(eyebrow(word("team.proposed"), 4)).child(proposed);
    }
    if !coach.changes.is_empty() {
        let changes = coach.changes.iter().map(change_row).collect();
        side = side.child(eyebrow(word("team.changes"), 4)).child(boxed("changes", changes));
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
        .gap(12)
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
        }));
    let mut term = div()
        .layer("coach pane")
        .flex_1()
        .self_stretch()
        .flex_col()
        .style("min-width", "0px")
        .style("overflow", "hidden")
        .style("padding", "14px 16px")
        .bg(palette::TERMINAL_BG)
        .border(palette::LINE);
    if let Some(pane) = coach.pane {
        term = term
            .style("position", "relative")
            .child(terminal_el(project, pane).layer("terminal").self_stretch().flex_1());
    }
    let cols = div()
        .self_stretch()
        .flex_1()
        .flex_row()
        .gap(16)
        .style("min-height", "0px")
        .child(term)
        .child(side(coach));
    // Close, as every sheet, back to the team's page.
    let close = button("btn Close", word("team.close"), back, Tone::Plain, Size::Sheet);
    sheet.child(page.child(head).child(cols)).child(crate::ui::sheet_foot(Vec::new(), vec![close]))
}

/// Test, or Testing while the team's test round runs with the change: then
/// faint, and it does nothing.
fn test_button(p: &Proposed) -> Element {
    let label = if p.testing { word("team.testing_button") } else { word("team.test") };
    let act = TeamAct::TestProposal(p.id.clone());
    let el = button("btn Test", label, act, Tone::Plain, Size::Row);
    if !p.testing {
        return el;
    }
    let mut el = el.style("opacity", "0.45");
    el.action = None;
    el
}
