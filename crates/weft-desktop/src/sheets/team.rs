//! A team's screen (cards 20.1, 20.7, 20.8): its head, what needs the
//! person, the team's picture and its work; and the pieces its settings and
//! New team share.

use std::path::Path;

use weft_core::words::word;

use super::SheetProps;
use crate::action::{Action, Focus, TeamAct};
use crate::gpui::{Element, div, palette, textarea_el};
use crate::team::{Node, Row, RowAct, Standing, Team, Tone};
use crate::team_edit::TeamField;

/// The team the daemon last said, as its screen shows it.
pub(super) fn model(props: &SheetProps, project: &Path, weave: &str) -> Option<Team> {
    let client = props.client(project)?;
    let view = client.weaves.iter().find(|w| w["weave"] == weave)?;
    let title =
        |item: &str| client.units.iter().find(|u| u.ask_id == item).map(|u| u.title.clone());
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64);
    Some(Team::of(view, &title, now, client.zone))
}

pub(super) fn colour(tone: Tone) -> &'static str {
    match tone {
        Tone::Plain => palette::TEXT,
        Tone::Muted => palette::MUTED,
        Tone::Teal => palette::TEAL,
        Tone::Amber => palette::AMBER,
    }
}

/// A button as the team's cards draw it: 32 px in a row, 34 in a foot.
pub(super) fn btn(
    layer: impl Into<String>,
    label: &str,
    act: impl Into<Action>,
    primary: bool,
    foot: bool,
) -> Element {
    let (h, pad, font) = if foot { (34, 16, 14) } else { (32, 14, 13) };
    let el = div()
        .layer(layer)
        .on_click(act)
        .shrink_0()
        .h(h)
        .flex_row()
        .items_center()
        .style("padding", format!("0 {pad}px"))
        .font_size(font)
        .font_weight(600)
        .style("white-space", "nowrap")
        .text(label.to_string());
    if primary {
        el.bg(palette::BLUE).border(palette::BLUE_BORDER).color(palette::CANVAS)
    } else {
        el.bg(palette::SURFACE).border(palette::LINE).color(palette::TEXT)
    }
}

/// A section's eyebrow over a box: `NEEDS YOU`, `TEAM`, `WORK`.
pub(super) fn eyebrow(text: &str, top: u32) -> Element {
    div()
        .self_stretch()
        .style("padding", format!("{top}px 0 6px"))
        .font_mono()
        .font_size(11)
        .font_weight(600)
        .color(palette::DIM)
        .text(text.to_string())
}

/// A box of rows, a line between each.
pub(super) fn boxed(layer: &str, rows: Vec<Element>) -> Element {
    let n = rows.len();
    let mut list =
        div().layer(layer).self_stretch().flex_col().bg(palette::SURFACE).border(palette::LINE);
    for (i, row) in rows.into_iter().enumerate() {
        list = list.child(if i + 1 < n { row.border_bottom(palette::LINE) } else { row });
    }
    list
}

/// A row's two lines: what it is, and what about.
pub(super) fn lab(title: &str, about: Option<(&str, &'static str)>) -> Element {
    let mut col = div()
        .flex_1()
        .style("min-width", "0px")
        .flex_col()
        .gap(2)
        .child(div().font_size(15).text(title.to_string()));
    if let Some((about, colour)) = about.filter(|(a, _)| !a.is_empty()) {
        col = col.child(div().font_size(13).color(colour).text(about.to_string()));
    }
    col
}

/// One line that ends in an ellipsis when it does not fit.
fn line(text: impl Into<String>) -> Element {
    div()
        .style("white-space", "nowrap")
        .style("overflow", "hidden")
        .style("text-overflow", "ellipsis")
        .text(text)
}

/// The lead or an agent: its name, its app and state, what it hands back.
/// Its box opens it. `stacked`, its state has a line of its own under the
/// app, as New team draws the team it makes.
pub(super) fn node(n: &Node, width: Option<u32>, stacked: bool) -> Element {
    let border = if n.waits() {
        palette::AMBER_BORDER
    } else if n.lead {
        palette::BLUE_BORDER
    } else {
        palette::LINE
    };
    let mut name =
        div().flex_row().gap(4).items_baseline().child(div().font_weight(600).text(n.name.clone()));
    if n.panes > 1 && !n.lead {
        name = name.child(div().color(palette::MUTED).text(format!("×{}", n.panes)));
    }
    let mut d = div()
        .flex_row()
        .gap(4)
        .style("min-width", "0px")
        .child(line(n.app.clone()).font_mono().font_size(11).color(palette::MUTED));
    let state = n
        .state
        .as_ref()
        .map(|(state, tone)| line(state.clone()).font_mono().font_size(11).color(colour(*tone)));
    let mut under = None;
    match state {
        Some(state) if stacked => under = Some(state),
        Some(state) => {
            d = d
                .child(div().font_mono().font_size(11).color(palette::MUTED).text("·"))
                .child(state);
        }
        None => {}
    }
    let mut el = div()
        .layer(format!("node {}", n.name))
        .on_click(TeamAct::Agent(n.name.clone()))
        .flex_col()
        .gap(2)
        .pad(7, 10)
        .style("min-width", "0px")
        .bg(palette::SURFACE_ALT)
        .border(border)
        .font_size(13)
        .child(name)
        .child(d)
        .children(under);
    if !n.expect.is_empty() {
        el = el.child(line(format!("→ {}", n.expect)).font_size(12).color(palette::TEXT));
    }
    match width {
        Some(w) => el.w(w).shrink_0(),
        None => el.flex_1(),
    }
}

/// The team's picture: what starts its work, its lead, and its agents two
/// by two; a team of one agent has no lead. `stacked`: each state on a line
/// of its own ([`node`]).
pub(super) fn picture(team: &Team, stacked: bool) -> Element {
    let mut starts = div().layer("what starts work").w(160).shrink_0().flex_col().gap(6);
    for s in &team.starts {
        let colour = if s.failed { palette::AMBER } else { palette::MUTED };
        starts = starts.child(
            div()
                .flex_col()
                .gap(2)
                .pad(7, 10)
                .bg(palette::SURFACE_ALT)
                .border(if s.failed { palette::AMBER_BORDER } else { palette::LINE })
                .font_size(13)
                .child(div().text(s.label.clone()))
                .child(line(s.when.clone()).font_mono().font_size(11).color(colour)),
        );
    }
    let arrow = || div().shrink_0().font_mono().color(palette::DIM).text("──▶");
    let mut pic = div()
        .layer("team diagram")
        .self_stretch()
        .flex_row()
        .items_center()
        .gap(12)
        .pad(14, 14)
        .bg(palette::SURFACE)
        .border(palette::LINE)
        .child(starts)
        .child(arrow());
    match &team.lead {
        Some(lead) => {
            let mut grid =
                div().layer("agents").flex_1().style("min-width", "0px").flex_col().gap(6);
            for pair in team.agents.chunks(2) {
                let mut row = div().self_stretch().flex_row().gap(6);
                for a in pair {
                    row = row.child(node(a, None, stacked));
                }
                if pair.len() == 1 {
                    row = row.child(div().flex_1());
                }
                grid = grid.child(row);
            }
            pic = pic.child(node(lead, Some(200), stacked)).child(arrow()).child(grid);
        }
        None => {
            for a in &team.agents {
                pic = pic.child(node(a, Some(220), stacked));
            }
            pic = pic.child(div().flex_1());
        }
    }
    pic
}

/// The team's screen.
pub(super) fn render(props: &SheetProps, project: &Path, weave: &str) -> Element {
    let pane = div()
        .layer("team")
        .flex_1()
        .self_stretch()
        .flex_col()
        .style("min-width", "0px")
        .style("overflow-y", "auto")
        .style("padding", "16px 24px");
    let Some(team) = model(props, project, weave) else { return pane };
    let (mark, said, tone) = match team.standing {
        Standing::Working => ("●", word("team.working"), palette::TEAL),
        Standing::WaitsForYou => ("■", word("team.waits"), palette::AMBER),
        Standing::Stopped => ("○", word("team.stopped"), palette::DIM),
    };
    let stop_or_start = if team.running {
        btn("btn Stop", word("team.stop"), TeamAct::Stop, false, false)
    } else {
        btn("btn Start", word("act.start"), TeamAct::Start, false, false)
    };
    let head = div()
        .layer("team head")
        .self_stretch()
        .flex_row()
        .items_center()
        .gap(12)
        .style("padding-bottom", "4px")
        .child(
            div()
                .flex_1()
                .style("min-width", "0px")
                .flex_col()
                .gap(2)
                .child(div().font_size(18).font_weight(600).text(team.title.clone()))
                .child(div().font_size(13).color(palette::MUTED).text(team.head())),
        )
        .child(
            div().shrink_0().font_mono().font_size(12).color(tone).text(format!("{mark} {said}")),
        )
        .child(btn("btn Settings", word("team.settings"), TeamAct::Settings, false, false))
        .child(stop_or_start);
    let mut pane = pane.child(head);
    if !team.rows.is_empty() {
        let label = div()
            .self_stretch()
            .flex_row()
            .gap(6)
            .style("padding", "16px 0 6px")
            .font_mono()
            .font_size(11)
            .font_weight(600)
            .color(palette::DIM)
            .child(div().color(palette::AMBER).text("■"))
            .child(div().text(word("team.needs_you_label")));
        let rows = team.rows.iter().map(|r| needs_you_row(props, r)).collect();
        pane = pane.child(label).child(boxed("needs you", rows));
    }
    pane = pane.child(eyebrow(word("team.team_label"), 16)).child(picture(&team, false));
    if !team.work.is_empty() {
        let rows = team
            .work
            .iter()
            .map(|w| {
                div()
                    .layer(format!("work {}", w.title))
                    .self_stretch()
                    .h(36)
                    .flex_row()
                    .items_center()
                    .gap(12)
                    .style("padding", "0 14px")
                    .font_size(14)
                    .child(line(w.title.clone()).flex_1())
                    .child(
                        div()
                            .shrink_0()
                            .font_mono()
                            .font_size(12)
                            .color(palette::DIM)
                            .text(w.agent.clone()),
                    )
                    .child(
                        div()
                            .shrink_0()
                            .w(80)
                            .style("text-align", "right")
                            .font_mono()
                            .font_size(12)
                            .color(colour(w.tone))
                            .text(w.status.clone()),
                    )
            })
            .collect();
        pane = pane.child(eyebrow(word("team.work_label"), 16)).child(boxed("work", rows));
    }
    pane
}

/// A NEEDS YOU row: its two lines and its acts; Edit and Change open its
/// field, with Cancel and Send.
fn needs_you_row(props: &SheetProps, r: &Row) -> Element {
    let open = props.team.open.as_ref().filter(|(id, _)| *id == r.id);
    let mut first = div().self_stretch().flex_row().items_center().gap(10);
    first = match r.acts.contains(&RowAct::ReadPlan) {
        // A plan's second line reads it.
        true => first.child(
            div()
                .flex_1()
                .style("min-width", "0px")
                .flex_col()
                .gap(2)
                .child(div().font_size(15).text(r.title.clone()))
                .child(
                    div()
                        .layer("read the plan")
                        .on_click(TeamAct::Row { act: RowAct::ReadPlan, id: r.id.clone() })
                        .font_size(13)
                        .color(palette::BLUE_BORDER)
                        .text(word("team.read_plan").to_string()),
                ),
        ),
        false => first.child(lab(&r.title, Some((&r.about, palette::MUTED)))),
    };
    let row = div().layer(format!("row {}", r.id)).self_stretch().flex_col().gap(10).pad(10, 14);
    if open.is_some() {
        let field = textarea_el(Focus::Team(TeamField::Row))
            .layer("change")
            .self_stretch()
            .pad(9, 12)
            .bg(palette::TERMINAL_BG)
            .border(palette::BLUE_BORDER)
            .font_size(14)
            .text(props.team.fields.row.text().to_string());
        let acts = div()
            .self_stretch()
            .flex_row()
            .gap(10)
            .justify_end()
            .child(btn("btn Cancel", word("act.cancel"), TeamAct::CloseRow, false, false))
            .child(btn("btn Send", word("act.send"), TeamAct::SendRow, true, false));
        return row.child(first).child(field).child(acts);
    }
    for act in &r.acts {
        let id = r.id.clone();
        let on = TeamAct::Row { act: *act, id };
        let el = match act {
            RowAct::ReadPlan => continue,
            RowAct::Drop | RowAct::DropProposal => {
                btn("btn Drop", word("team.drop"), on, false, false)
            }
            RowAct::Edit => btn("btn Edit", word("team.edit"), on, false, false),
            RowAct::Send => btn("btn Send", word("act.send"), on, true, false),
            RowAct::Eval => btn("btn Eval", word("act.eval"), on, false, false),
            RowAct::Seal => btn("btn Seal", word("act.seal"), on, false, false),
            RowAct::Change => btn("btn Change", word("team.change"), on, false, false),
            RowAct::Build => btn("btn Build", word("team.build"), on, true, false),
            RowAct::Accept => btn("btn Accept", word("team.accept"), on, true, false),
            RowAct::StartAgain => btn("btn Start again", word("team.start_again"), on, true, false),
            RowAct::Open => btn("btn Open", word("team.open"), on, false, false),
            RowAct::SeeChange | RowAct::Dismiss => {
                let key = if *act == RowAct::Dismiss { "team.dismiss" } else { "team.see_change" };
                div()
                    .layer(format!("link {}", word(key)))
                    .on_click(on)
                    .shrink_0()
                    .font_size(13)
                    .color(palette::MUTED)
                    .text(word(key).to_string())
            }
        };
        first = first.child(el);
    }
    let mut row = row.child(first);
    if props.team.shown.as_deref() == Some(r.id.as_str()) {
        row = row.child(
            div()
                .layer("the change")
                .self_stretch()
                .pad(8, 12)
                .bg(palette::TERMINAL_BG)
                .border(palette::LINE)
                .font_mono()
                .font_size(12)
                .color(palette::MUTED)
                .text(r.text.clone()),
        );
    }
    row
}
