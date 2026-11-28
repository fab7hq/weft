//! New team (cards 20.4–20.6): ① what it should do, or a template; ② the
//! team, its trial round, changed by saying so; ③ ready, how the person
//! decides, then Start. ② and ③ also change a team that is there already.

use std::path::Path;

use weft_core::words::{fill, word};

use super::SheetProps;
use super::team::colour;
use super::team::{btn, model, picture};
use super::team_settings::{problem_line, you_decide};
use crate::action::{Focus, TeamAct};
use crate::gpui::{Element, div, input_el, palette, textarea_el};
use crate::team::{Tone, TrialRow, title_of, trial_rows};
use crate::team_edit::{NewTeam, TeamField, templates};

fn sec(text: &str, top: u32) -> Element {
    div()
        .self_stretch()
        .style("padding", format!("{top}px 0 {}px", if top >= 20 { 8 } else { 6 }))
        .font_mono()
        .font_size(11)
        .font_weight(600)
        .color(palette::DIM)
        .text(text.to_string())
}

fn foot(left: (&str, TeamAct), right: (&str, TeamAct)) -> Element {
    div()
        .self_stretch()
        .flex_row()
        .justify_end()
        .items_center()
        .gap(10)
        .style("padding-top", "16px")
        .child(btn(format!("btn {}", left.0), left.0, left.1, false, true))
        .child(btn(format!("btn {}", right.0), right.0, right.1, true, true))
}

/// The column the steps without a picture are laid in.
fn column(children: Vec<Element>) -> Element {
    div().self_stretch().flex_1().flex_row().justify_center().child(
        div()
            .self_stretch()
            .flex_col()
            .style("width", "100%")
            .style("max-width", "640px")
            .children(children),
    )
}

fn failed(n: &NewTeam) -> Option<Element> {
    n.failed.as_ref().filter(|f| !f.is_empty()).map(|why| {
        div()
            .layer("failed")
            .self_stretch()
            .style("padding-top", "12px")
            .font_size(13)
            .color(palette::AMBER)
            .text(why.clone())
    })
}

/// One of READY's rows: ✓ and what holds, ■ and what does not, or what is
/// still being done.
fn ready_row(layer: &str, mark: Option<bool>, title: &str, under: &str) -> Element {
    let (shape, colour) = match mark {
        Some(true) => ("✓", palette::TEAL),
        Some(false) => ("■", palette::AMBER),
        None => ("", palette::DIM),
    };
    div()
        .layer(layer.to_string())
        .self_stretch()
        .flex_row()
        .items_center()
        .gap(12)
        .pad(11, 0)
        .border_bottom(palette::LINE)
        .child(div().w(16).shrink_0().font_size(15).color(colour).text(shape))
        .child(
            div()
                .flex_1()
                .style("min-width", "0px")
                .flex_col()
                .gap(2)
                .child(div().font_size(15).text(title.to_string()))
                .children(
                    (!under.is_empty())
                        .then(|| div().font_size(13).color(palette::MUTED).text(under.to_string())),
                ),
        )
}

pub(super) fn render(props: &SheetProps, project: &Path) -> Element {
    let pane = div()
        .layer("new team")
        .flex_1()
        .self_stretch()
        .flex_col()
        .style("min-width", "0px")
        .style("overflow-y", "auto")
        .style("padding", "16px 24px");
    let Some(n) = props.team.new.as_ref() else { return pane };
    let mut title = div()
        .flex_1()
        .flex_row()
        .gap(6)
        .items_baseline()
        .child(div().font_size(18).font_weight(600).text(word("team.new_title")));
    if let (Some(name), true) = (&n.name, n.step > 1) {
        title = title
            .child(div().font_size(18).color(palette::MUTED).text(format!("· {}", title_of(name))));
    }
    let head = div().self_stretch().flex_row().items_center().child(title).child(
        div()
            .font_mono()
            .font_size(12)
            .color(palette::MUTED)
            .text(fill("team.step_of", &[("n", &n.step.to_string())])),
    );
    let pane = pane.child(head);
    match n.step {
        1 => pane.child(describe(props, project, n)),
        2 => pane.children(your_team(props, project, n)),
        _ => pane.child(start(props, project, n)),
    }
}

/// ① What it should do, or where it starts from.
fn describe(props: &SheetProps, project: &Path, n: &NewTeam) -> Element {
    let field = textarea_el(Focus::Team(TeamField::Describe))
        .layer("describe")
        .self_stretch()
        .h(96)
        .pad(12, 12)
        .bg(palette::SURFACE)
        .border(palette::BLUE_BORDER)
        .font_size(15)
        .text(props.team.fields.describe.text().to_string());
    let mut options = div().layer("start from").self_stretch().flex_row().gap(10);
    let installed = props.client(project).map_or(&[][..], |c| c.weave_templates.as_slice());
    // A template the words do not name is shown by its folder's name.
    let said = |key: String, or: &str| match word(&key) {
        w if w == key => or.to_string(),
        w => w.to_string(),
    };
    for t in templates(installed) {
        let on = n.template.as_deref() == Some(t.as_str());
        options = options.child(
            div()
                .layer(format!("template {t}"))
                .on_click(TeamAct::Template(t.clone()))
                .flex_1()
                .flex_col()
                .gap(4)
                .pad(12, 14)
                .bg(if on { palette::SELECTED_BG } else { palette::SURFACE })
                .border(if on { palette::BLUE_BORDER } else { palette::LINE })
                .child(
                    div()
                        .font_size(15)
                        .font_weight(600)
                        .color(if on { palette::BLUE_BORDER } else { palette::TEXT })
                        .text(said(format!("team.template.{t}"), &t)),
                )
                .child(
                    div()
                        .font_size(12)
                        .color(palette::MUTED)
                        .text(said(format!("team.template.{t}.what"), "")),
                ),
        );
    }
    let mut children =
        vec![sec(word("team.what_should"), 20), field, sec(word("team.or_start"), 20), options];
    children.extend(failed(n));
    // The foot sits at the column's end.
    children.push(div().flex_1());
    children.push(foot((word("act.cancel"), TeamAct::Cancel), (word("team.next"), TeamAct::Next)));
    column(children)
}

/// The trial round's rows of the team being made or changed.
fn rows_of(props: &SheetProps, project: &Path, n: &NewTeam) -> Vec<TrialRow> {
    let view = props.client(project).and_then(|c| {
        let name = n.name.as_deref()?;
        c.weaves.iter().find(|w| w["weave"] == name)
    });
    view.map(trial_rows).unwrap_or_default()
}

/// ② The team, its trial round, and a change said.
fn your_team(props: &SheetProps, project: &Path, n: &NewTeam) -> Vec<Element> {
    let mut out = vec![sec(word("team.your_team"), 18)];
    let rows = rows_of(props, project, n);
    let team = n.name.as_deref().and_then(|name| model(props, project, name));
    if let Some(mut team) = team {
        team.mark_trial(&rows);
        out.push(picture(&team, true));
    }
    if let Some(p) = n.problems.as_ref().and_then(|p| p.first()) {
        out.push(div().h(10).shrink_0());
        out.push(
            div()
                .layer("the problem")
                .self_stretch()
                .flex_col()
                .gap(2)
                .pad(10, 14)
                .bg(palette::AMBER_BG)
                .border(palette::AMBER_BORDER)
                .child(div().font_size(15).text(p["why"].as_str().unwrap_or_default().to_string()))
                .child(
                    div()
                        .font_size(13)
                        .color(palette::MUTED)
                        .text(p["fix"].as_str().unwrap_or_default().to_string()),
                ),
        );
    }
    out.push(sec(word("team.trial_label"), 18));
    let mut trial = div()
        .layer("trial round")
        .self_stretch()
        .flex_col()
        .bg(palette::SURFACE)
        .border(palette::LINE);
    if rows.is_empty() && matches!(&n.trial, Some(Ok(v)) if v.is_null()) {
        trial = trial.child(trial_line("", Tone::Muted, "", word("team.trial_starting")));
    }
    if let Some(Err(why)) = &n.trial {
        trial = trial.child(trial_line("■", Tone::Amber, "", why));
    }
    for r in &rows {
        trial = trial.child(trial_line(r.mark, r.tone, &r.agent, &r.said));
    }
    trial = trial.child(div().self_stretch().flex_row().justify_end().pad(8, 14).child(btn(
        "btn Run it again",
        word("team.run_again"),
        TeamAct::RunAgain,
        false,
        true,
    )));
    out.push(trial);
    out.push(div().h(16).shrink_0());
    out.push(
        div()
            .layer("say a change")
            .self_stretch()
            .flex_row()
            .gap(10)
            .child(
                input_el(Focus::Team(TeamField::Say))
                    .flex_1()
                    .h(34)
                    .pad(0, 12)
                    .bg(palette::SURFACE)
                    .border(palette::LINE)
                    .font_size(14)
                    .placeholder(word("team.say_placeholder"))
                    .text(props.team.fields.say.text().to_string()),
            )
            .child(btn("btn Say it", word("team.say_it"), TeamAct::SayIt, false, true)),
    );
    out.extend(failed(n));
    out.push(div().flex_1());
    out.push(foot((word("team.back"), TeamAct::BackStep), (word("team.next"), TeamAct::Next)));
    out
}

/// One line of the trial round: its mark, the agent, and what it said.
fn trial_line(mark: &str, tone: Tone, agent: &str, said: &str) -> Element {
    div()
        .layer(format!("trial {agent}"))
        .self_stretch()
        .flex_row()
        .items_center()
        .gap(10)
        .pad(8, 14)
        .border_bottom(palette::LINE)
        .font_size(14)
        .child(div().shrink_0().color(colour(tone)).text(mark.to_string()))
        .child(div().w(80).shrink_0().font_weight(600).text(agent.to_string()))
        .child(
            div().flex_1().style("min-width", "0px").color(palette::MUTED).text(said.to_string()),
        )
}

/// ③ Ready, the trial round, how the person decides, and Start.
fn start(props: &SheetProps, project: &Path, n: &NewTeam) -> Element {
    let checked = match &n.problems {
        None => ready_row("checked", None, word("team.checking"), ""),
        Some(p) if p.is_empty() => {
            ready_row("checked", Some(true), word("team.in_place"), word("team.in_place_what"))
        }
        Some(p) => {
            let first = &p[0];
            ready_row(
                "checked",
                Some(false),
                first["why"].as_str().unwrap_or_default(),
                &problem_line(first),
            )
        }
    };
    let rows = rows_of(props, project, n);
    let trial = match rows.iter().find(|r| r.mark != "✓") {
        _ if rows.is_empty() => None,
        None => Some(ready_row(
            "trial round",
            Some(true),
            word("team.trial_worked"),
            word("team.trial_what"),
        )),
        Some(r) if r.mark == "■" => {
            Some(ready_row("trial round", Some(false), &r.said, &r.agent))
        }
        Some(_) => Some(ready_row("trial round", None, word("team.trial_starting"), "")),
    };
    let mut children = vec![sec(word("team.ready_label"), 20), checked];
    children.extend(trial);
    children.push(sec(word("team.you_decide"), 20));
    children.push(you_decide(n.each_step));
    children.extend(failed(n));
    children.push(div().flex_1());
    children.push(foot((word("team.back"), TeamAct::BackStep), (word("act.start"), TeamAct::Next)));
    column(children)
}
