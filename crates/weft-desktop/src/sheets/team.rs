//! A team's screen (cards 20.1, 20.7, 20.8): its head, what needs the
//! person, its rows and its work; a draft's (card 20.10): its head, Delete
//! and Change, and its rows alone; its Settings (card 20.11); and the rows
//! the panel beside a making pane draws too.

use std::path::Path;

use weft_core::words::{fill, word};

use super::SheetProps;
use crate::action::{Action, Focus, TeamAct, TeamSetting};
use crate::gpui::{Element, div, palette, svg_el, textarea_el};
use crate::team::{Line, Row, RowAct, Rows, Standing, Start, Team, Tone, Under};
use crate::team_lines::{Look, PAGE, PANEL};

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
        Tone::Faint => palette::DIM,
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

/// A team's rows, on its page or, with `panel`, beside a making pane: the
/// lines and dots in their gutter, each row's name, app line and state,
/// then what starts the team. A click on a row with a pane puts it in front.
/// On its page, what needs the person sits under the row or the trigger it
/// is about, the lines going on beside it.
pub(super) fn rows(
    project: &Path,
    rows: &Rows,
    starts: &[Start],
    panel: bool,
    accent: bool,
    needs: Option<(&SheetProps, &[Row])>,
) -> Element {
    let look: Look = if panel { PANEL } else { PAGE };
    let gut = crate::team_lines::width(rows, look);
    let under = |at: Under| -> Vec<Element> {
        let Some((props, needs)) = needs else { return Vec::new() };
        let lines = match at {
            Under::Line(i) => crate::team_lines::crossing(rows, look, i),
            _ => Vec::new(),
        };
        needs.iter().filter(|r| r.under == Some(at)).map(|r| item(props, r, &lines, gut)).collect()
    };
    let mut list = div().layer("rows").self_stretch().flex_col();
    // A row with nothing to sit under: first, before every row.
    if let Some((props, needs)) = needs {
        for r in needs.iter().filter(|r| r.under.is_none()) {
            list = list.child(item(props, r, &[], gut));
        }
    }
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
            row.style("padding-right", "14px")
                .child(div().w(150).shrink_0().child(name(l)))
                .child(div().w(220).shrink_0().style("padding-right", "8px").child(app_line(l)))
                .child(div().flex_1().style("min-width", "0px").child(state(l)))
        };
        if let Some(pane) = l.pane {
            row = row.on_click(TeamAct::OpenPane { project: project.to_path_buf(), pane });
        }
        list = list.child(row);
        list = list.children(under(Under::Line(i)));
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
        for i in 0..starts.len() {
            team = team.children(under(Under::Start(i)));
        }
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

/// A section's head: its label and, where what needs the person first sits,
/// Dismiss all.
fn section(label: &str, team: &Team, here: bool) -> Element {
    let mut head = div()
        .self_stretch()
        .flex_row()
        .items_center()
        .gap(10)
        .style("padding", "16px 0 8px")
        .child(
            div()
                .flex_1()
                .font_mono()
                .font_size(11)
                .font_weight(600)
                .color(palette::DIM)
                .text(label.to_string()),
        );
    if here && team.dismiss_all {
        head = head.child(btn(
            "btn Dismiss all",
            word("team.dismiss_all"),
            TeamAct::DismissAll,
            false,
            false,
        ));
    }
    head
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
        Standing::Stopped => Some(("○", word("team.stopped"), palette::DIM)),
    };
    let b = |layer: &str, key: &str, act: TeamAct| btn(layer, word(key), act, false, false);
    // A draft never runs: it is deleted or changed.
    let acts = match (team.draft, team.running) {
        (true, _) => vec![
            b("btn Delete", "team.delete", TeamAct::Delete),
            b("btn Change", "team.change", TeamAct::Change),
        ],
        (false, running) => vec![
            b("btn Change", "team.change", TeamAct::Change),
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
        let team_rows = rows(project, &team.rows, &team.starts, false, false, None);
        return pane.child(eyebrow(word("team.team_label"), 16)).child(team_rows);
    }
    let team_rows =
        rows(project, &team.rows, &team.starts, false, false, Some((props, &team.needs_you)));
    // Dismiss all heads the section where the first unread one sits.
    let in_team =
        team.needs_you.iter().any(|r| !r.read && !matches!(r.under, Some(Under::Work(_))));
    let mut pane = pane.child(section(word("team.team_label"), &team, in_team)).child(team_rows);
    if !team.work.is_empty() {
        let mut list = Vec::new();
        for (i, w) in team.work.iter().enumerate() {
            list.push(work_row(w));
            let here = team.needs_you.iter().filter(|r| r.under == Some(Under::Work(i)));
            list.extend(here.map(|r| item(props, r, &[], 0.0).style("margin-left", "24px")));
        }
        pane = pane
            .child(section(word("team.work_label"), &team, !in_team))
            .child(boxed("work", list));
    }
    // Opened from the bell: the box its notice is in, in view.
    let notice = props.team.notice.as_deref();
    match team.needs_you.iter().find(|r| Some(r.id.as_str()) == notice) {
        Some(r) if matches!(r.under, Some(Under::Work(_))) => pane.shows(4),
        Some(_) => pane.shows(2),
        None => pane,
    }
}

/// A work: its title and what was last decided of it, how it stands over
/// when it started. What it needs of the person is under it, with its act.
fn work_row(w: &crate::team::Work) -> Element {
    let status = match w.tone {
        Tone::Amber => format!("■ {}", w.status),
        _ => w.status.clone(),
    };
    let main = div()
        .flex_1()
        .style("min-width", "0px")
        .flex_col()
        .gap(3)
        .child(line(w.title.clone()))
        .children(w.said.clone().map(|said| line(said).font_size(13).color(palette::MUTED)));
    let right = div()
        .shrink_0()
        .flex_col()
        .w(120)
        .gap(3)
        .style("text-align", "right")
        .font_mono()
        .font_size(12)
        .child(div().color(colour(w.tone)).text(status))
        .child(div().font_size(11).color(palette::DIM).text(w.when.clone()));
    div()
        .layer(format!("work {}", w.title))
        .self_stretch()
        .flex_row()
        .gap(12)
        .pad(9, 14)
        .font_size(14)
        .child(main)
        .child(right)
}

fn act_btn(act: RowAct, id: &str) -> Element {
    let on = TeamAct::Row { act, id: id.to_string() };
    let (key, primary) = match act {
        RowAct::Send => ("act.send", true),
        RowAct::Eval => ("act.eval", true),
        RowAct::Accept => ("team.accept", true),
        RowAct::Restart => ("team.restart", true),
        RowAct::Open => ("team.open", false),
        RowAct::Edit => ("team.edit", false),
        RowAct::Drop | RowAct::DropProposal => ("team.drop", false),
        RowAct::Dismiss | RowAct::Show | RowAct::Work => ("team.dismiss", false),
    };
    btn(format!("btn {}", word(key)), word(key), on, primary, false)
}

/// What needs the person, under what it is about: the lines that go on
/// past it in its gutter, then its two lines (what, and when and about) and
/// its actions in fixed places, the main one and ✕; opened, a staged step's
/// words or a change's diff, and what it offers then. Edit opens the step's
/// words, with Cancel and Send.
fn item(props: &SheetProps, r: &Row, lines: &[(f32, bool)], gut: f32) -> Element {
    let mut gutter = div().w(gut as u32).shrink_0().self_stretch().style("position", "relative");
    for (x, _) in lines {
        gutter = gutter.child(
            div()
                .style("position", "absolute")
                .style("left", format!("{}px", x - 0.75))
                .style("top", "0")
                .style("bottom", "0")
                .style("width", "1.5px")
                .bg(palette::DIM),
        );
    }
    let body = item_body(props, r);
    let mut row = div().layer(format!("row {}", r.id)).self_stretch().flex_row();
    if let Some(click) = r.click {
        row = row.on_click(TeamAct::Row { act: click, id: r.id.clone() });
    }
    match r.under {
        // Under a work: indented by its list, no gutter.
        Some(Under::Work(_)) => row.child(body),
        _ => row.child(gutter).child(body),
    }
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
        .style("padding", "8px 14px 8px 12px")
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
/// own, and whether it learns from Seals. A switch says the team's own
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
            TeamSetting::Learn,
            team.learn,
            word("team.learn"),
            word("team.learn_about"),
        ));
    page.child(back).child(div().self_stretch().flex_row().justify_center().child(col))
}
