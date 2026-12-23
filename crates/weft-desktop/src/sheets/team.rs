//! A team's screen: its head, its rows, its files and its work, what needs
//! the person under the work it is about; a draft's: its head, Delete and
//! Continue, its rows and files alone; a file opened from it beside it; its
//! Settings; and the rows the panel beside a making pane draws too.

use std::path::Path;

use weft_core::words::{fill, word};

use super::SheetProps;
use crate::action::{Action, FileAct, Focus, TeamAct, TeamSetting};
use crate::files::SHEET;
use crate::gpui::{Element, Run, div, palette, rich, svg_el, textarea_el};
use crate::icons::Icon;
use crate::team::{Line, Row, RowAct, Rows, Standing, Start, Team, Tone, Work};
use crate::team_lines::{Look, PAGE, PANEL};
use crate::ui::icon_only;
use weft_core::files::{FileKind, Ref, kind_named};

/// The team the daemon last said, as its screen shows it.
pub(super) fn model(props: &SheetProps, project: &Path, weave: &str) -> Option<Team> {
    let client = props.client(project)?;
    let view = client.weaves.iter().find(|w| w["weave"] == weave)?;
    Some(crate::team::shown(client, view, now()))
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
        Tone::Red => palette::RED,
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
        .style("padding", format!("{top}px 0 8px"))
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
/// change touched it; faint while its agent is not written.
fn name(project: &Path, l: &Line) -> Element {
    let colour = match l {
        _ if l.missing => palette::DIM,
        _ if l.pane.is_some() || l.changed => palette::BLUE_BORDER,
        _ => palette::TEXT,
    };
    let mut el = div()
        .flex_row()
        .gap(4)
        .items_baseline()
        .style("min-width", "0px")
        .color(colour)
        .child(line(l.name.clone()));
    if let Some(pane) = l.pane {
        el = el
            .child(div().shrink_0().font_size(12).text("↗"))
            .on_click(crate::action::SheetAct::OpenAgent(Box::new(
                TeamAct::OpenPane { project: project.to_path_buf(), pane }.into(),
            )))
            .layer(format!("pane of {}", l.name));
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

/// A team's rows, on its page or, in two lines, beside a making pane: the
/// lines and dots in their gutter, each row's name, app line and state,
/// then what starts the team. A click on a name with a pane puts it in
/// front; elsewhere on the row of the team `weave`, it opens the agent's
/// page. It is there to watch: what needs the person is in WORK.
pub(super) fn rows(
    project: &Path,
    weave: Option<&str>,
    rows: &Rows,
    starts: &[Start],
    look: Look,
    accent: bool,
) -> Element {
    let panel = look.row == PANEL.row;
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
            row.child(col.child(name(project, l).font_size(14)).child(app_line(l)))
                .child(div().shrink_0().style("padding", "0 12px").child(state(l)))
        } else {
            let on = l.on.clone().map(|on| small(on, palette::MUTED));
            row.child(div().w(150).shrink_0().child(name(project, l)))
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
        if let Some(weave) = weave.filter(|_| !l.missing) {
            row = row.on_click(TeamAct::Agent {
                project: project.to_path_buf(),
                weave: weave.to_string(),
                agent: l.name.clone(),
            });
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
        // Each start on its own line.
        let mut foot = div()
            .layer("starts")
            .self_stretch()
            .flex_col()
            .gap(2)
            .pad(8, if panel { 12 } else { 14 })
            .border_top(palette::LINE);
        for s in starts {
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

/// A button whose sign says it.
pub(super) fn sign(layer: &str, key: &str, which: Icon, act: TeamAct) -> Element {
    icon_only(layer, which, word(key)).bg(palette::SURFACE).border(palette::LINE).on_click(act)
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
    let zone = props.client(project).map_or(0, |c| c.zone);
    let next = team.next.map(|n| {
        let now = crate::tree_view::now_millis();
        fill("team.ready_next", &[("when", &weft_core::sessions::next_day_time(n, now, zone))])
    });
    let ready = next.unwrap_or_else(|| word("team.ready").to_string());
    let standing = match team.standing {
        _ if team.draft => Some(("○", word("team.draft").to_string(), palette::DIM)),
        Standing::Working => Some(("●", word("team.working").to_string(), palette::TEAL)),
        Standing::Ready => Some(("○", ready, palette::TEAL)),
        Standing::WaitsForYou => None,
        Standing::Held => Some(("■", word("team.held").to_string(), palette::AMBER)),
        Standing::Stopping => Some(("◌", word("team.stopping").to_string(), palette::MUTED)),
        Standing::Stopped => Some(("○", word("team.stopped").to_string(), palette::DIM)),
    };
    // A button that waits for Weft says so under its word.
    let now = std::time::Instant::now();
    let waits = |verb: &str| {
        crate::waiting::waits(props.client(project), &props.team.refused, project, verb, weave)
    };
    let waiting = |el: Element, verb: &str, primary: bool| {
        let colour = if primary { palette::CANVAS } else { palette::TEXT };
        crate::waiting::waiting_button(el, &waits(verb), colour, now)
    };
    let b = |layer: &str, key: &str, act: TeamAct| btn(layer, word(key), act, false, false);
    // Change changes the team; Coach, there when it has a coach, opens its
    // coach; Delete, after asking, takes it out. A draft never runs: it is
    // deleted, or made on with Continue.
    let change = sign("btn Change", "team.change", Icon::Edit, TeamAct::Change);
    // Run now while nothing of it is at work; Stop ends the run at work.
    let at_work = matches!(
        team.standing,
        Standing::Working | Standing::Held | Standing::Stopping | Standing::WaitsForYou
    );
    let acts = match team.draft {
        true => vec![
            waiting(sign("btn Delete", "team.delete", Icon::Bin, TeamAct::Delete), "delete", false),
            waiting(
                btn("btn Continue", word("team.continue"), TeamAct::Continue, true, false),
                "make",
                true,
            ),
        ],
        false => [change]
            .into_iter()
            .chain(team.coach.as_ref().map(|_| b("btn Coach", "team.coach", TeamAct::Coach)))
            .chain([
                sign("btn Settings", "team.settings", Icon::Settings, TeamAct::Settings),
                waiting(
                    sign("btn Delete", "team.delete", Icon::Bin, TeamAct::Delete),
                    "delete",
                    false,
                ),
                match at_work {
                    true => sign("btn Stop", "team.stop", Icon::Stop, TeamAct::Stop),
                    false => waiting(
                        btn("btn Run now", word("team.run_now"), TeamAct::RunNow, true, false),
                        "run",
                        true,
                    ),
                },
            ])
            .collect(),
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
    let team_rows = rows(project, Some(weave), &team.rows, &team.starts, PAGE, false);
    let pane = pane.child(eyebrow(word("team.team_label"), 16)).child(team_rows);
    let files = props.client(project).and_then(|c| c.weaves.iter().find(|w| w["weave"] == weave));
    let mut pane = pane.children(files.map(|view| files_box(project, view)));
    if team.draft {
        return with_file(props, project, pane);
    }
    // WORK, a tree without lines: what is about no work shown first, then
    // each work and, under it, its leaves; the older ones folded away.
    let leaves = |at: Option<usize>| team.needs_you.iter().filter(move |r| r.work == at);
    let mut list: Vec<Element> = leaves(None).map(|r| item(props, r)).collect();
    let earlier = if props.team.earlier { Vec::new() } else { team.earlier() };
    for (i, w) in team.work.iter().enumerate().filter(|(i, _)| !earlier.contains(i)) {
        list.push(work_row(w));
        list.extend(leaves(Some(i)).map(|r| item(props, r)));
    }
    if !earlier.is_empty() {
        let said = fill("team.n_earlier", &[("n", &earlier.len().to_string())]);
        let row = div().layer("earlier work").on_click(TeamAct::Earlier).self_stretch();
        list.push(row.pad(8, 14).font_size(14).color(palette::BLUE_BORDER).text(said));
    }
    if !list.is_empty() {
        pane = pane.child(eyebrow(word("team.work_label"), 16)).child(boxed("work", list));
    }
    // Opened from the bell: WORK, where its notice is, in view.
    let notice = props.team.notice.as_deref();
    let pane = match team.needs_you.iter().any(|r| Some(r.id.as_str()) == notice) {
        true => pane.shows(4),
        false => pane,
    };
    with_file(props, project, pane)
}

/// FILES: each of the team's files, `team.md` first, which opens beside
/// the page.
fn files_box(project: &Path, view: &serde_json::Value) -> Element {
    let folder = view["folder"].as_str().unwrap_or_default();
    let names = view["files"].as_array().into_iter().flatten().filter_map(|f| f["file"].as_str());
    let rows: Vec<Element> = names
        .map(|name| {
            let path = format!("{folder}/{name}");
            let kind = kind_named(&path).unwrap_or(FileKind::Other);
            let file = Ref { path, kind, size: 0, modified: 0 };
            let open = FileAct::Open { project: project.to_path_buf(), pane: SHEET, file };
            div()
                .layer(format!("file {name}"))
                .on_click(open)
                .self_stretch()
                .h(32)
                .flex_row()
                .items_center()
                .gap(10)
                .pad(0, 12)
                .font_mono()
                .font_size(12)
                .child(line(name.to_string()).flex_1().style("min-width", "0px"))
                .child(div().shrink_0().color(palette::DIM).text("›"))
        })
        .collect();
    div()
        .self_stretch()
        .flex_col()
        .child(eyebrow(word("team.files_label"), 16))
        .child(boxed("files", rows))
}

/// The page with the file opened from it beside it, the divider between.
fn with_file(props: &SheetProps, project: &Path, page: Element) -> Element {
    let Some(file) = props.files.of(project, SHEET) else { return page };
    let width = props.files.width;
    let viewer = crate::gpui::viewer_el(file.id, props.covered)
        .layer("file page")
        .self_stretch()
        .flex_1()
        .style("min-width", "0");
    div()
        .layer("team with file")
        .self_stretch()
        .flex_1()
        .flex_row()
        .style("min-height", "0")
        .child(
            div()
                .layer("page beside")
                .self_stretch()
                .shrink_0()
                .flex_col()
                .style("width", format!("{width:.0}px"))
                .child(page),
        )
        .child(
            crate::gpui::divider_el(width)
                .layer("divider")
                .self_stretch()
                .shrink_0()
                .w(5)
                .bg(palette::LINE),
        )
        .child(viewer)
}

/// A work on two lines: its title and how it stands, its stage and what was
/// decided on it and when it started. A click opens the work's own screen.
/// What it needs of the person is under it, with its act.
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
    let when = toned(&w.ended()).shrink_0().font_mono().font_size(11);
    let stage =
        toned(&w.stage).flex_1().style("min-width", "0px").font_mono().style("font-size", "11.5px");
    let open = TeamAct::Work(w.item.clone());
    div()
        .layer(format!("work {}", w.title))
        .on_click(open)
        .self_stretch()
        .flex_col()
        .gap(3)
        .pad(8, 14)
        .font_size(14)
        .child(top)
        .child(div().self_stretch().flex_row().gap(16).items_center().child(stage).child(when))
}

/// A row ends with ✕, which puts it away, and Proceed, which does what
/// its title says is next; a staged step's words may be changed or dropped.
fn act_btn(act: RowAct, id: &str) -> Element {
    let on = TeamAct::Row { act, id: id.to_string() };
    if act == RowAct::Dismiss {
        return sign("btn Close", "act.close", Icon::Close, on);
    }
    let (key, primary) = match act {
        RowAct::Edit => ("team.edit", false),
        RowAct::Drop => ("team.drop", false),
        _ => ("request.proceed", true),
    };
    btn(format!("btn {}", word(key)), word(key), on, primary, false)
}

/// What needs the person, a leaf of its work: its two lines (what, and when
/// and about) indented, and its ✕ and Proceed; opened, a staged step's
/// words, and what it offers then. Edit opens the step's words, with Cancel
/// and Send.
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
        .child(
            line(match r.click {
                Some(_) => format!("{} ›", r.title),
                None => r.title.clone(),
            })
            .font_size(14),
        )
        .child(about);
    let mut first = div().self_stretch().flex_row().items_center().gap(8).child(lab);
    let body = div()
        .flex_1()
        .style("min-width", "0px")
        .flex_col()
        .gap(10)
        .style("padding", "8px 14px 8px 62px")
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
    first = first
        .children(r.dismiss.then(|| act_btn(RowAct::Dismiss, &r.id)))
        .children(r.button.map(|a| act_btn(a, &r.id)));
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

/// A team's Settings, a sheet beside the tree: whether its
/// run's Eval starts on its own, and whether its coach changes it on its own.
/// A switch says the team's own setting; a click sets it the other way. ✕
/// goes back to the team's page.
pub(super) fn render_settings(props: &SheetProps, project: &Path, weave: &str) -> Element {
    let Some(team) = model(props, project, weave) else {
        return div().layer("team settings").flex_1().self_stretch();
    };
    let switch = |setting: TeamSetting, on: bool, label: &str, about: &str| {
        super::settings::switch(
            label,
            TeamAct::Switch(setting),
            label,
            about,
            super::settings::toggle(on),
        )
        .style("padding", "11px 0")
        .border_bottom(palette::LINE)
    };
    let body = div()
        .layer("sheet body")
        .flex_1()
        .self_stretch()
        .flex_col()
        .gap(4)
        .style("overflow-y", "auto")
        .style("min-width", "0px")
        .pad(18, 24)
        .child(div().font_size(13).color(palette::MUTED).text(word("team.settings_about")))
        .child(eyebrow(word("team.when_done"), 20))
        .child(switch(
            TeamSetting::AutoEval,
            team.auto_eval,
            word("team.auto_eval"),
            word("team.auto_eval_about"),
        ))
        .child(eyebrow(word("team.when_wrong"), 20))
        .child(switch(
            TeamSetting::AutoCoach,
            team.auto_coach,
            word("team.learn"),
            word("team.learn_about"),
        ));
    let close = icon_only("btn Close", Icon::Close, word("team.close"))
        .on_click(TeamAct::Show { project: project.to_path_buf(), weave: weave.to_string() });
    let title = fill("team.settings_title", &[("team", &team.title)]);
    let head = div()
        .self_stretch()
        .shrink_0()
        .flex_row()
        .items_center()
        .style("padding", "16px 20px 0 20px")
        .child(div().flex_1().font_size(18).font_weight(600).text(title))
        .child(close);
    div()
        .layer("team settings")
        .flex_1()
        .self_stretch()
        .flex_col()
        .style("min-width", "0px")
        .child(head)
        .child(body)
}
