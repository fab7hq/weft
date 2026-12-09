//! A team's screen (cards 20.1, 20.7, 20.8): its head, its rows and its
//! work, what needs the person under the work it is about; a draft's (card
//! 20.10): its head, Delete and Change, and its rows alone; its Settings
//! (card 20.11); and the rows the panel beside a making pane draws too.

use std::path::Path;

use weft_core::words::{fill, word};

use super::SheetProps;
use crate::action::{Action, Focus, TeamAct, TeamSetting};
use crate::gpui::{Element, Run, div, edge_bar, palette, rich, svg_el, textarea_el};
use crate::team::{Line, Row, RowAct, Rows, Standing, Start, Team, Tone, Work};
use crate::team_lines::{Look, PAGE, PANEL};

/// The team the daemon last said, as its screen shows it.
pub(super) fn model(props: &SheetProps, project: &Path, weave: &str) -> Option<Team> {
    let client = props.client(project)?;
    let view = client.weaves.iter().find(|w| w["weave"] == weave)?;
    let title =
        |item: &str| client.units.iter().find(|u| u.ask_id == item).map(|u| u.title.clone());
    let mut team = Team::of(view, &title, now(), client.zone);
    team.judged(&|item| crate::team::judged_of(&client.work, item).is_some());
    Some(team)
}

pub(super) fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

pub(super) fn colour(tone: Tone) -> &'static str {
    match tone {
        Tone::Plain => palette::TEXT,
        Tone::Muted => palette::MUTED,
        Tone::Teal => palette::TEAL,
        Tone::Amber => palette::AMBER,
        Tone::Faint => palette::DIM,
        Tone::Orange => palette::ORANGE,
    }
}

/// A button as the team's cards draw it: 32 px in a row, 38 in a foot.
pub(super) fn btn(
    layer: impl Into<String>,
    label: &str,
    act: impl Into<Action>,
    primary: bool,
    foot: bool,
) -> Element {
    let (h, pad, font) = if foot { (38, 18, 15) } else { (32, 14, 13) };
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

/// One line that ends in an ellipsis when it does not fit.
fn line(text: impl Into<String>) -> Element {
    div()
        .style("white-space", "nowrap")
        .style("overflow", "hidden")
        .style("text-overflow", "ellipsis")
        .text(text)
}

pub(super) fn small(text: impl Into<String>, colour: &'static str) -> Element {
    line(text).font_mono().font_size(11).color(colour)
}

/// A row's name: in the accent with ↗ when a click opens its pane, or when a
/// change touched it; faint while its agent is not written, or outside a
/// test round.
fn name(l: &Line) -> Element {
    let colour = match l {
        _ if l.missing || l.faint => palette::DIM,
        _ if l.pane.is_some() || l.changed => palette::BLUE_BORDER,
        _ => palette::TEXT,
    };
    let mut el = div()
        .flex_row()
        .gap(4)
        .items_baseline()
        .style("min-width", "0px")
        .font_size(14)
        .color(colour)
        .child(line(l.name.clone()));
    if l.pane.is_some() {
        el = el.child(div().shrink_0().font_size(12).text("↗"));
    }
    el
}

/// A row's app line, its note after it: faint while its agent is not
/// written, in the accent when a change touched it.
fn app_line(l: &Line) -> Element {
    let colour = match l {
        _ if l.changed => palette::BLUE_BORDER,
        _ if l.missing => palette::DIM,
        _ => palette::MUTED,
    };
    let said = match &l.note {
        Some(n) => format!("{} · {n}", l.app),
        None => l.app.clone(),
    };
    small(said, colour)
}

fn state(l: &Line) -> Element {
    match &l.state {
        Some((said, tone)) => small(said.clone(), colour(*tone)),
        None => div(),
    }
}

/// Words in parts, each in its tone, on one line that ends in an ellipsis.
pub(super) fn toned(parts: &[(String, Tone)]) -> Element {
    let mut text = String::new();
    let mut runs = Vec::new();
    for (said, tone) in parts {
        let at = text.len();
        text.push_str(said);
        runs.push((at..text.len(), Run { color: Some(colour(*tone)), ..Default::default() }));
    }
    rich(text, runs)
        .style("white-space", "nowrap")
        .style("overflow", "hidden")
        .style("text-overflow", "ellipsis")
}

/// A team's rows, on its page or, with `panel`, beside a making pane: the
/// lines and dots in their gutter, each row's name, app line and state,
/// then what starts the team. A click on a row with a pane puts it in front.
/// It is there to watch: what needs the person is in WORK.
pub(super) fn rows(
    project: &Path,
    rows: &Rows,
    starts: &[Start],
    panel: bool,
    accent: bool,
) -> Element {
    let look: Look = if panel { PANEL } else { PAGE };
    let gut = crate::team_lines::width(rows, look);
    let mut list = div().layer("rows").self_stretch().flex_col();
    for (i, l) in rows.lines.iter().enumerate() {
        let slice = crate::team_lines::slice(rows, look, i);
        let gutter = div()
            .w(gut as u32)
            .h(look.row as u32)
            .shrink_0()
            .child(svg_el(slice).w(gut as u32).h(look.row as u32));
        let mut row = div()
            .layer(format!("line {}", l.name))
            .self_stretch()
            .h(look.row as u32)
            .flex_row()
            .items_center()
            .child(gutter);
        row = if panel {
            let col = div().flex_1().style("min-width", "0px").flex_col().gap(2);
            row.child(col.child(name(l)).child(app_line(l)))
                .child(div().shrink_0().style("padding", "0 12px").child(state(l)))
        } else {
            let on = l.on.clone().map(|on| small(on, palette::MUTED));
            row.child(div().w(150).shrink_0().child(name(l)))
                .child(div().w(290).shrink_0().style("padding-right", "8px").child(app_line(l)))
                .child(div().w(150).shrink_0().style("padding-right", "8px").child(state(l)))
                .child(
                    div()
                        .flex_1()
                        .style("min-width", "0px")
                        .style("padding-right", "14px")
                        .children(on),
                )
        };
        if let Some(pane) = l.pane {
            row = row.on_click(TeamAct::OpenPane { project: project.to_path_buf(), pane });
        }
        list = list.child(row);
    }
    let mut team = div()
        .layer("team rows")
        .self_stretch()
        .flex_col()
        .bg(palette::SURFACE)
        .border(palette::LINE)
        .child(between(list));
    if !starts.is_empty() {
        let mut foot = div()
            .layer("starts")
            .self_stretch()
            .flex_row()
            .style("flex-wrap", "wrap")
            .gap(6)
            .pad(8, if panel { 12 } else { 14 })
            .border_top(palette::LINE);
        for (i, s) in starts.iter().enumerate() {
            if i > 0 {
                foot = foot.child(small("·", palette::DIM));
            }
            let c = match s.failed {
                true => palette::AMBER,
                false if accent => palette::BLUE_BORDER,
                false => palette::DIM,
            };
            foot = foot.child(small(s.said.clone(), c));
        }
        team = team.child(foot);
    }
    team
}

/// A list's children with a line between each.
fn between(list: Element) -> Element {
    let mut list = list;
    let children = std::mem::take(&mut list.children);
    let n = children.len();
    for (i, c) in children.into_iter().enumerate() {
        list = list.child(if i + 1 < n { c.border_bottom(palette::LINE) } else { c });
    }
    list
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
    // A team that waits for the person says so in the bell and its rows.
    let standing = match team.standing {
        _ if team.draft => Some(("○", word("team.draft"), palette::DIM)),
        Standing::Working => Some(("●", word("team.working"), palette::TEAL)),
        Standing::WaitsForYou => None,
        Standing::Held => Some(("■", word("team.held"), palette::AMBER)),
        Standing::Stopping => Some(("◌", word("team.stopping"), palette::MUTED)),
        Standing::Stopped => Some(("○", word("team.stopped"), palette::DIM)),
    };
    let b = |layer: &str, key: &str, act: TeamAct| btn(layer, word(key), act, false, false);
    // A team with a coach is changed on its coach's screen.
    let change = match team.coach {
        Some(_) => b("btn Coach", "team.coach", TeamAct::Coach),
        None => b("btn Change", "team.change", TeamAct::Change),
    };
    // A draft never runs: it is deleted or changed.
    let acts = match (team.draft, team.running) {
        (true, _) => vec![
            b("btn Delete", "team.delete", TeamAct::Delete),
            b("btn Change", "team.change", TeamAct::Change),
        ],
        (false, running) => vec![
            change,
            b("btn Settings", "team.settings", TeamAct::Settings),
            match running {
                true => b("btn Stop", "team.stop", TeamAct::Stop),
                false => b("btn Start", "act.start", TeamAct::Start),
            },
        ],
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
                .child(div().font_size(13).color(palette::MUTED).text(team.does.clone())),
        )
        .children(standing.map(|(mark, said, tone)| {
            div().shrink_0().font_mono().font_size(12).color(tone).text(format!("{mark} {said}"))
        }))
        .children(acts);
    let pane = pane.child(head);
    if team.draft {
        let team_rows = rows(project, &team.rows, &team.starts, false, false);
        return pane.child(eyebrow(word("team.team_label"), 16)).child(team_rows);
    }
    let team_rows = rows(project, &team.rows, &team.starts, false, false);
    let mut pane = pane.child(eyebrow(word("team.team_label"), 16)).child(team_rows);
    // WORK, a tree without lines: what is about no work shown first, then
    // each work and, under it, its leaves.
    let leaves = |at: Option<usize>| team.needs_you.iter().filter(move |r| r.work == at);
    let mut list: Vec<Element> = leaves(None).map(|r| item(props, r)).collect();
    for (i, w) in team.work.iter().enumerate() {
        list.push(work_row(w));
        list.extend(leaves(Some(i)).map(|r| item(props, r)));
    }
    if !list.is_empty() {
        pane = pane.child(eyebrow(word("team.work_label"), 16)).child(boxed("work", list));
    }
    // Opened from the bell: WORK, where its notice is, in view.
    let notice = props.team.notice.as_deref();
    match team.needs_you.iter().any(|r| Some(r.id.as_str()) == notice) {
        true => pane.shows(4),
        false => pane,
    }
}

/// A work on three lines: its title and how it stands, its stage and when
/// it started, the lead's latest word. One that waits for the person's
/// review has an amber edge and Review. What it needs of the person is under
/// it, with its act.
fn work_row(w: &Work) -> Element {
    let top = div()
        .self_stretch()
        .flex_row()
        .gap(16)
        .items_center()
        .child(line(w.title.clone()).flex_1().style("min-width", "0px"))
        .child(
            div().shrink_0().font_mono().font_size(12).color(colour(w.tone)).text(w.status.clone()),
        );
    let when = div().shrink_0().font_mono().font_size(11).color(palette::DIM).text(w.when.clone());
    let stage =
        toned(&w.stage).flex_1().style("min-width", "0px").font_mono().style("font-size", "11.5px");
    let said =
        w.said.clone().map(|said| line(said).style("font-size", "12.5px").color(palette::MUTED));
    let mut row = div()
        .layer(format!("work {}", w.title))
        .self_stretch()
        .flex_col()
        .gap(3)
        .pad(8, 14)
        .font_size(14)
        .child(top);
    if w.review {
        let review = TeamAct::Review(Some(w.item.clone()));
        let rest = div()
            .flex_1()
            .style("min-width", "0px")
            .flex_col()
            .gap(3)
            .child(stage.self_stretch())
            .children(said);
        let act = div().shrink_0().flex_row().items_center().gap(10).child(when).child(btn(
            format!("btn {}", word("team.review")),
            word("team.review"),
            review,
            true,
            false,
        ));
        row = row
            .style("position", "relative")
            .child(edge_bar("left", 2, palette::AMBER_BORDER))
            .child(div().self_stretch().flex_row().gap(16).items_center().child(rest).child(act));
    } else {
        row = row
            .child(div().self_stretch().flex_row().gap(16).items_center().child(stage).child(when))
            .children(said);
    }
    row
}

fn act_btn(act: RowAct, id: &str) -> Element {
    let on = TeamAct::Row { act, id: id.to_string() };
    let (key, primary) = match act {
        RowAct::Send => ("act.send", true),
        RowAct::Restart => ("team.restart", true),
        RowAct::Resume => ("team.resume", true),
        RowAct::Open => ("team.open", false),
        RowAct::Edit => ("team.edit", false),
        RowAct::Drop => ("team.drop", false),
        RowAct::Dismiss | RowAct::Show | RowAct::Work => ("team.dismiss", false),
    };
    btn(format!("btn {}", word(key)), word(key), on, primary, false)
}

/// What needs the person, a leaf of its work: its two lines (what, and when
/// and about) indented, and its actions in fixed places, the main one and ✕;
/// opened, a staged step's words, and what it offers then. Edit opens the
/// step's words, with Cancel and Send.
fn item(props: &SheetProps, r: &Row) -> Element {
    let mut row = div().layer(format!("row {}", r.id)).self_stretch().flex_row();
    if let Some(click) = r.click {
        row = row.on_click(TeamAct::Row { act: click, id: r.id.clone() });
    }
    row.child(item_body(props, r))
}

fn item_body(props: &SheetProps, r: &Row) -> Element {
    let editing = props.team.open.as_deref() == Some(r.id.as_str());
    let about = div()
        .flex_row()
        .gap(8)
        .items_baseline()
        .style("min-width", "0px")
        .child(div().shrink_0().font_mono().font_size(11).color(palette::DIM).text(r.when.clone()))
        .children((!r.about.is_empty()).then(|| {
            let about = r.about.split_whitespace().collect::<Vec<_>>().join(" ");
            line(about).font_size(13).color(palette::MUTED)
        }));
    let lab = div()
        .flex_1()
        .style("min-width", "0px")
        .flex_col()
        .gap(2)
        .child(line(r.title.clone()).font_size(14))
        .child(about);
    let mut first = div().self_stretch().flex_row().items_center().gap(8).child(lab);
    let body = div()
        .flex_1()
        .style("min-width", "0px")
        .flex_col()
        .gap(10)
        .style("padding", "8px 14px 8px 52px")
        // Read, it no longer counts: its edge goes grey.
        .style(
            "border-left",
            format!("2px solid {}", if r.read { palette::LINE } else { palette::AMBER_BORDER }),
        )
        .bg(palette::SURFACE_ALT);
    if editing {
        let field = textarea_el(Focus::TeamRow)
            .layer("change")
            .self_stretch()
            .pad(9, 12)
            .bg(palette::TERMINAL_BG)
            .border(palette::BLUE_BORDER)
            .font_size(14)
            .text(props.team.row.text().to_string());
        let acts = div()
            .self_stretch()
            .flex_row()
            .gap(10)
            .justify_end()
            .child(btn("btn Cancel", word("act.cancel"), TeamAct::CloseRow, false, false))
            .child(btn("btn Send", word("act.send"), TeamAct::SendRow, true, false));
        return body.child(first).child(field).child(acts);
    }
    // The main action and ✕ each in their own place, kept when absent, so
    // every row's buttons line up.
    let main = match r.button {
        Some(a) => act_btn(a, &r.id).w(96).justify_center(),
        None => div().w(96).shrink_0(),
    };
    let x = match r.dismiss {
        true => {
            let on = TeamAct::Row { act: RowAct::Dismiss, id: r.id.clone() };
            div()
                .layer("btn ✕")
                .on_click(on)
                .shrink_0()
                .w(32)
                .h(32)
                .flex_row()
                .items_center()
                .justify_center()
                .bg(palette::SURFACE)
                .border(palette::LINE)
                .font_size(14)
                .color(palette::MUTED)
                .text("✕")
        }
        false => div().w(32).shrink_0(),
    };
    first = first.child(main).child(x);
    let mut body = body.child(first);
    if props.team.shown.as_deref() == Some(r.id.as_str()) {
        let text = div()
            .layer("shown")
            .self_stretch()
            .pad(8, 12)
            .bg(palette::TERMINAL_BG)
            .border(palette::LINE)
            .font_mono()
            .font_size(12)
            .color(palette::MUTED)
            .text(r.text.clone());
        let more = div().self_stretch().flex_row().gap(10).justify_end();
        body = body.child(text).child(more.children(r.more.iter().map(|a| act_btn(*a, &r.id))));
    }
    body
}

/// A team's Settings (card 20.11): whether its run's Eval starts on its
/// own, and whether its coach changes it on its own. A switch says the team's own
/// setting; a click sets it the other way.
pub(super) fn render_settings(props: &SheetProps, project: &Path, weave: &str) -> Element {
    let page = div()
        .layer("team settings")
        .flex_1()
        .self_stretch()
        .flex_col()
        .style("min-width", "0px")
        .style("overflow-y", "auto")
        .style("padding", "16px 24px");
    let Some(team) = model(props, project, weave) else { return page };
    let back = div().layer("settings back").self_stretch().flex_row().justify_end().child(
        div()
            .on_click(TeamAct::Show { project: project.to_path_buf(), weave: weave.to_string() })
            .font_size(15)
            .color(palette::BLUE_BORDER)
            .text(format!("‹ {}", team.title)),
    );
    let switch = |setting: TeamSetting, on: bool, label: &str, about: &str| {
        super::settings::switch(
            label,
            TeamAct::Switch(setting),
            label,
            about,
            super::settings::toggle(on, false),
        )
        .style("padding", "11px 0")
        .border_bottom(palette::LINE)
    };
    let col = div()
        .w(600)
        .flex_col()
        .gap(4)
        .child(
            div()
                .font_size(18)
                .font_weight(600)
                .text(fill("team.settings_title", &[("team", &team.title)])),
        )
        .child(div().font_size(13).color(palette::MUTED).text(word("team.settings_about")))
        .child(eyebrow(word("team.after_each_run"), 20))
        .child(switch(
            TeamSetting::AutoEval,
            team.auto_eval,
            word("team.auto_eval"),
            word("team.auto_eval_about"),
        ))
        .child(eyebrow(word("team.learning"), 20))
        .child(switch(
            TeamSetting::AutoCoach,
            team.auto_coach,
            word("team.learn"),
            word("team.learn_about"),
        ));
    page.child(back).child(div().self_stretch().flex_row().justify_center().child(col))
}
