//! To review (card 20.14), in the tree's place: every run of a team that
//! waits for the person, oldest first; beside them the one picked: the
//! lead's ready note, what it changed in each repository, and what its
//! Eval found. Seal it, or
//! Seal every run whose Eval found nothing, one Seal each.

use std::path::Path;

use weft_core::eval_view::{EvalView, Kind};
use weft_core::words::{fill, word};

use super::SheetProps;
use super::team::{colour, model, now, toned};
use crate::action::{SheetAct, TeamAct};
use crate::daemon::Then;
use crate::gpui::{Element, div, edge_bar, palette};
use crate::team::{Repo, Run, Tone};
use crate::ui::{Size, Tone as Button, button};

fn line(text: impl Into<String>) -> Element {
    div()
        .style("white-space", "nowrap")
        .style("overflow", "hidden")
        .style("text-overflow", "ellipsis")
        .text(text)
}

/// A run's line under its title: `ready · Eval: ` and what it found.
fn eval_line(r: &Run) -> Element {
    let (ready, said, tone) = r.eval_said();
    div()
        .flex_row()
        .font_mono()
        .font_size(11)
        .color(palette::MUTED)
        .child(div().text(ready))
        .child(div().color(colour(tone)).text(said))
}

fn run_row(r: &Run, picked: bool) -> Element {
    let title = line(r.title.clone()).flex_1().style("min-width", "0px").font_size(13);
    let title = if picked { title.font_weight(600) } else { title };
    let top =
        div().self_stretch().flex_row().items_baseline().gap(6).child(title).child(
            div().shrink_0().font_mono().font_size(11).color(palette::DIM).text(r.when.clone()),
        );
    let row = div()
        .layer(format!("run {}", r.title))
        .on_click(TeamAct::Review(Some(r.item.clone())))
        .self_stretch()
        .flex_col()
        .gap(2)
        .style("padding", "7px 16px 7px 32px")
        .border_bottom(palette::LINE)
        .child(top)
        .child(eval_line(r));
    match picked {
        true => row.style("position", "relative").bg(palette::SELECTED_BG).child(edge_bar(
            "left",
            3,
            palette::BLUE_BORDER,
        )),
        false => row,
    }
}

/// A section's label and its box.
fn section(label: &str, top: u32, body: Element) -> Vec<Element> {
    let label = div()
        .style("padding", format!("{top}px 20px 4px"))
        .font_mono()
        .font_size(11)
        .font_weight(600)
        .color(palette::DIM)
        .text(label.to_string());
    let body = div()
        .flex_col()
        .gap(3)
        .style("padding", "12px 16px")
        .bg(palette::SURFACE)
        .border(palette::LINE)
        .child(body);
    // The box stands 20 px in from each side, as its label does.
    vec![label, div().self_stretch().flex_col().style("padding", "0 20px").child(body)]
}

/// A file's or a repo's line: its name, then its counts at the right.
fn counted(name: Element, parts: &[(String, Tone)]) -> Element {
    div()
        .self_stretch()
        .flex_row()
        .gap(10)
        .font_mono()
        .font_size(12)
        .child(name.flex_1().style("min-width", "0px"))
        .child(toned(parts).shrink_0())
}

/// One repository the run changed: its name and counts, then each file.
fn repo(r: &Repo) -> Element {
    let head = counted(div().font_weight(600).text(r.name.clone()), &r.said());
    div().layer(format!("repo {}", r.name)).self_stretch().flex_col().gap(6).child(head).children(
        r.files
            .iter()
            .map(|f| counted(div().color(palette::BLUE_BORDER).text(f.path.clone()), &f.said())),
    )
}

/// The run picked: its head, READY, CHANGES and EVAL.
fn run_pane(props: &SheetProps, project: &Path, r: &Run, zone: i64) -> Element {
    let waits = match r.eval {
        Some(_) => word("team.waits_seal"),
        None => word("team.waits_eval"),
    };
    let about = r.about();
    let head = div()
        .layer("run head")
        .self_stretch()
        .flex_col()
        .gap(4)
        .style("padding", "16px 20px 12px")
        .border_bottom(palette::LINE)
        .child(
            div()
                .self_stretch()
                .flex_row()
                .items_baseline()
                .gap(10)
                .child(line(r.title.clone()).flex_1().font_size(18).font_weight(600))
                .child(
                    div()
                        .shrink_0()
                        .font_mono()
                        .font_size(12)
                        .color(palette::AMBER)
                        .text(format!("■ {waits}")),
                ),
        )
        .child(div().font_size(12).color(palette::MUTED).text(about));
    let mut pane = div().flex_col().self_stretch().child(head);
    if let Some(said) = &r.said {
        let ready = div().flex_col().gap(3).child(div().font_size(14).text(said.clone())).child(
            div().font_size(12).color(palette::MUTED).text(format!("{} · {}", r.by, r.time)),
        );
        pane = pane.children(section(word("team.ready_label"), 12, ready));
    }
    let repos = props
        .client(project)
        .and_then(|c| c.read.get(&Then::Changes { unit: r.item.clone() }))
        .map(crate::team::changed_of)
        .unwrap_or_default();
    if !repos.is_empty() {
        let list = div().layer("changes").flex_col().gap(10).children(repos.iter().map(repo));
        pane = pane.children(section(word("team.changes"), 16, list));
    }
    let Some(judged) = &r.eval else { return pane };
    let view: Option<EvalView> = props
        .client(project)
        .and_then(|c| c.read.get(&Then::EvalView { eval: judged.eval.clone() }))
        .and_then(|v| serde_json::from_value(v.clone()).ok());
    let (_, said, tone) = r.eval_said();
    let first = view
        .as_ref()
        .and_then(|v| v.items.iter().find(|i| i.kind == Kind::Look))
        .map(|i| format!(" · {}", i.text));
    let read = judged.at.map(|at| {
        let settled = view.as_ref().map_or(0, EvalView::settled).to_string();
        let time = crate::tree_view::clock(at, zone);
        fill("team.read_settled", &[("time", &time), ("n", &settled)])
    });
    let open = SheetAct::EvalView { project: project.to_path_buf(), eval: judged.eval.clone() };
    let found = div()
        .self_stretch()
        .flex_row()
        .items_start()
        .gap(12)
        .child(
            div()
                .flex_1()
                .style("min-width", "0px")
                .flex_col()
                .gap(3)
                .child(
                    div()
                        .flex_row()
                        .child(div().shrink_0().color(colour(tone)).text(said))
                        .children(first.map(line)),
                )
                .children(read.map(|r| div().font_size(12).color(palette::MUTED).text(r))),
        )
        .child(
            div()
                .layer("Eval view")
                .on_click(open)
                .shrink_0()
                .font_size(13)
                .color(palette::BLUE_BORDER)
                .text(word("team.eval_view")),
        );
    pane.children(section(word("team.eval_label"), 16, found))
}

pub(super) fn render(
    props: &SheetProps,
    project: &Path,
    weave: &str,
    item: Option<&str>,
) -> Element {
    let page =
        div().layer("to review").flex_1().self_stretch().flex_row().style("min-height", "0px");
    let (Some(team), Some(c)) = (model(props, project, weave), props.client(project)) else {
        return page;
    };
    let title = |i: &str| c.units.iter().find(|u| u.ask_id == i).map(|u| u.title.clone());
    let judged = |i: &str| crate::team::judged_of(&c.work, i);
    let Some(view) = c.weaves.iter().find(|w| w["weave"] == weave) else { return page };
    let runs = crate::team::to_review(view, &title, &judged, now(), c.zone);
    let picked = runs.iter().position(|r| Some(r.item.as_str()) == item).unwrap_or(0);
    let back = TeamAct::Show { project: project.to_path_buf(), weave: weave.to_string() };
    let head = div()
        .self_stretch()
        .h(40)
        .flex_row()
        .items_center()
        .gap(10)
        .pad(0, 16)
        .border_bottom(palette::LINE)
        .child(
            div()
                .layer("review back")
                .on_click(back.clone())
                .font_size(13)
                .color(palette::BLUE_BORDER)
                .text(format!("‹ {}", team.title)),
        )
        .child(div().font_weight(600).text(word("team.to_review")))
        .child(div().flex_1())
        .child(
            div()
                .font_mono()
                .font_size(11)
                .color(colour(Tone::Amber))
                .text(format!("■ {}", runs.len())),
        );
    let list = div()
        .layer("runs")
        .w(340)
        .shrink_0()
        .self_stretch()
        .flex_col()
        .style("overflow-y", "auto")
        .border_right(palette::LINE)
        .child(head)
        .children(runs.iter().enumerate().map(|(i, r)| run_row(r, i == picked)));
    let clean = runs.iter().filter(|r| r.clean()).count();
    let mut foot = div()
        .self_stretch()
        .flex_row()
        .items_center()
        .gap(10)
        .style("padding", "10px 20px")
        .border_top(palette::LINE);
    let run = runs.get(picked);
    if let Some(r) = run {
        let seal =
            button("btn Seal", word("team.seal"), TeamAct::SealRun, Button::Primary, Size::Sheet);
        // With no Eval it cannot be sealed yet: the Eval stays the person's.
        foot = foot.child(match r.eval {
            Some(_) => seal,
            None => {
                let mut seal = seal.style("opacity", "0.45");
                seal.action = None;
                seal
            }
        });
    }
    foot = foot.child(div().flex_1());
    if clean > 0 {
        let said = fill("team.seal_clean", &[("n", &clean.to_string())]);
        foot = foot.child(button(
            format!("btn {said}"),
            said,
            TeamAct::SealClean,
            Button::Plain,
            Size::Sheet,
        ));
    }
    foot = foot.child(button("btn Close", word("team.close"), back, Button::Plain, Size::Sheet));
    let body = div()
        .flex_1()
        .self_stretch()
        .flex_col()
        .style("min-width", "0px")
        .child(
            div()
                .flex_1()
                .self_stretch()
                .flex_col()
                .style("min-height", "0px")
                .style("overflow-y", "auto")
                .children(run.map(|r| run_pane(props, project, r, c.zone))),
        )
        .child(foot);
    page.child(list).child(body)
}
