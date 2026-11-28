//! Team settings (card 20.2) and an agent's input, execution and output
//! (card 20.3). Advanced settings shows the sections marked ADVANCED; Save
//! writes the file over the text read, or says why it did not.

use std::path::Path;

use serde_json::Value;
use weft_core::words::word;

use super::SheetProps;
use super::team::{btn, colour};
use crate::action::{Action, Focus, SheetAct, TeamAct};
use crate::gpui::{Element, div, input_el, palette, textarea_el};
use crate::team::{Tone, title_of, trigger_label, when};
use crate::team_edit::{Refused, TeamField};

/// A pane of a team's settings: a blue line on top while Advanced settings
/// is on, its head, then a centred column.
fn frame(props: &SheetProps, layer: &str, weave: &str, title: &str, col: Element) -> Element {
    let mut head = div()
        .layer("settings head")
        .self_stretch()
        .flex_row()
        .items_center()
        .gap(12)
        .child(
            div()
                .layer("back")
                .on_click(TeamAct::Back)
                .font_size(14)
                .color(palette::BLUE_BORDER)
                .text(format!("‹ {}", title_of(weave))),
        )
        .child(div().font_size(18).font_weight(600).text(title.to_string()));
    if props.advanced {
        head = head.child(
            div()
                .layer("mode")
                .pad(3, 8)
                .bg(palette::BLUE_BORDER)
                .color(palette::CANVAS)
                .style("border-radius", "4px")
                .font_mono()
                .font_size(11)
                .font_weight(600)
                .text(word("settings.advanced_mark")),
        );
    }
    head = head.child(div().flex_1()).child(
        div()
            .layer("setting Advanced settings")
            .on_click(SheetAct::Advanced)
            .flex_row()
            .items_center()
            .gap(12)
            .child(div().font_size(13).color(palette::MUTED).text(word("settings.advanced")))
            .child(super::settings::toggle(props.advanced, false)),
    );
    let mut pane = div()
        .layer(layer.to_string())
        .flex_1()
        .self_stretch()
        .flex_col()
        .items_center()
        .style("min-width", "0px")
        .style("overflow-y", "auto")
        .style("padding", "16px 24px");
    if props.advanced {
        pane = pane.style("border-top", format!("2px solid {}", palette::BLUE_BORDER));
    }
    pane.child(head).child(
        div()
            .self_stretch()
            .flex_row()
            .justify_center()
            .child(col.style("width", "100%").style("max-width", "640px").flex_col()),
    )
}

/// A section's name, marked ADVANCED when only Advanced settings shows it,
/// and its one link.
fn sec(name: &str, advanced: bool, link: Option<Element>, top: u32) -> Element {
    let mut label = div()
        .flex_row()
        .items_center()
        .gap(8)
        .font_mono()
        .font_size(11)
        .font_weight(600)
        .color(palette::DIM)
        .child(div().text(name.to_string()));
    if advanced {
        label = label.child(pill());
    }
    div()
        .self_stretch()
        .flex_row()
        .items_baseline()
        .justify_between()
        .style("padding", format!("{top}px 0 {}px", if top >= 18 { 8 } else { 6 }))
        .child(label)
        .children(link)
}

fn pill() -> Element {
    div()
        .pad(1, 6)
        .border(palette::BLUE_BORDER)
        .font_mono()
        .font_size(10)
        .color(palette::BLUE_BORDER)
        .text(word("settings.advanced_mark"))
}

fn link(layer: &str, act: impl Into<Action>, text: &str) -> Element {
    div()
        .layer(layer.to_string())
        .on_click(act)
        .shrink_0()
        .font_size(13)
        .color(palette::BLUE_BORDER)
        .style("white-space", "nowrap")
        .text(text.to_string())
}

/// One setting's row: its name, what it says under it, then its controls.
fn st(layer: impl Into<String>, label: Element, controls: Vec<Element>) -> Element {
    div()
        .layer(layer)
        .self_stretch()
        .flex_row()
        .items_center()
        .gap(12)
        .pad(10, 0)
        .border_bottom(palette::LINE)
        .child(label)
        .children(controls)
}

fn lab(name: &str, under: Option<(&str, &'static str, bool)>, marked: bool) -> Element {
    let mut b =
        div().flex_row().items_center().gap(0).font_size(15).child(div().text(name.to_string()));
    if marked {
        b = b.child(div().style("padding-left", "8px").child(pill()));
    }
    let mut col = div().flex_1().style("min-width", "0px").flex_col().gap(2).child(b);
    if let Some((text, colour, mono)) = under.filter(|(t, ..)| !t.is_empty()) {
        let el = div().font_size(if mono { 12 } else { 13 }).color(colour).text(text.to_string());
        col = col.child(if mono { el.font_mono() } else { el });
    }
    col
}

/// A pick: what it holds, and its arrow; it opens its choices.
fn pick(key: &str, shown: &str, wide: bool) -> Element {
    div()
        .layer(format!("pick {key}"))
        .on_click(TeamAct::Pick(key.to_string()))
        .shrink_0()
        .w(if wide { 150 } else { 100 })
        .flex_row()
        .items_center()
        .justify_between()
        .gap(8)
        .pad(6, 10)
        .bg(palette::SURFACE)
        .border(palette::LINE)
        .font_size(14)
        .child(div().style("white-space", "nowrap").text(shown.to_string()))
        .child(div().font_size(11).color(palette::DIM).text("▾"))
}

/// A pick's choices, when they are open: each taken into what is changed.
fn choices(
    props: &SheetProps,
    key: &str,
    options: Vec<(String, Option<String>)>,
) -> Option<Element> {
    if props.team.choice.as_deref() != Some(key) {
        return None;
    }
    let mut list = div()
        .layer(format!("choices {key}"))
        .self_stretch()
        .flex_col()
        .bg(palette::SURFACE_ALT)
        .border_bottom(palette::LINE);
    for (title, value) in options {
        list = list.child(
            div()
                .layer(format!("choice {title}"))
                .on_click(TeamAct::Choose { key: key.to_string(), value })
                .self_stretch()
                .pad(8, 32)
                .font_size(13)
                .text(title),
        );
    }
    Some(list)
}

fn periods(list: &[&str]) -> Vec<(String, Option<String>)> {
    list.iter().map(|p| (when(p), Some(p.to_string()))).collect()
}

fn numbers(range: std::ops::RangeInclusive<u64>) -> Vec<(String, Option<String>)> {
    range.map(|n| (n.to_string(), Some(n.to_string()))).collect()
}

fn harness_title(props: &SheetProps, id: Option<&str>) -> String {
    match id {
        Some(id) => props.harnesses.find(id).map_or(id.to_string(), |h| h.title.clone()),
        None => "—".to_string(),
    }
}

fn harness_choices(props: &SheetProps) -> Vec<(String, Option<String>)> {
    props.harnesses.iter().map(|h| (h.title.clone(), Some(h.name.clone()))).collect()
}

fn model_choices(
    props: &SheetProps,
    harness: Option<&str>,
    now: Option<&str>,
) -> Vec<(String, Option<String>)> {
    let mut out = vec![(word("team.sessions_model").to_string(), None)];
    let models = harness.and_then(|h| props.harnesses.find(h)).and_then(|h| h.eval.as_ref());
    let mut listed: Vec<String> = models.map(|e| e.models.clone()).unwrap_or_default();
    if let Some(now) = now.filter(|n| !listed.iter().any(|m| m == n)) {
        listed.insert(0, now.to_string());
    }
    out.extend(listed.into_iter().map(|m| (m.clone(), Some(m))));
    out
}

fn effort_choices() -> Vec<(String, Option<String>)> {
    let mut out = vec![("—".to_string(), None)];
    out.extend(["low", "medium", "high", "xhigh"].map(|e| (e.to_string(), Some(e.to_string()))));
    out
}

/// YOU DECIDE's two choices.
pub(super) fn you_decide(each_step: bool) -> Element {
    let opt = |on: bool, title: &str, what: &str, each: bool| {
        div()
            .layer(format!("option {title}"))
            .on_click(TeamAct::EachStep(each))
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
                    .text(title.to_string()),
            )
            .child(div().font_size(12).color(palette::MUTED).text(what.to_string()))
    };
    div()
        .layer("you decide")
        .self_stretch()
        .flex_row()
        .gap(10)
        .child(opt(each_step, word("team.each_step"), word("team.each_step_what"), true))
        .child(opt(!each_step, word("team.within_limits"), word("team.within_limits_what"), false))
}

/// Why the last Save wrote nothing, above what was being changed.
fn refused(props: &SheetProps) -> Option<Element> {
    let r = props.team.refused.as_ref()?;
    let mut el = div()
        .layer("not saved")
        .self_stretch()
        .flex_col()
        .gap(6)
        .pad(10, 14)
        .bg(palette::AMBER_BG)
        .border(palette::AMBER_BORDER)
        .font_size(13);
    el = match r {
        Refused::Stale { text } => el
            .child(div().color(palette::AMBER).text(word("team.stale")))
            .child(div().font_mono().font_size(12).color(palette::MUTED).text(text.clone())),
        Refused::Check { problems } => {
            el = el.child(div().color(palette::AMBER).text(word("team.would_not_read")));
            for p in problems {
                el = el.child(div().color(palette::TEXT).text(problem_line(p)));
            }
            el
        }
        Refused::Other(why) => el.child(div().color(palette::AMBER).text(why.clone())),
    };
    Some(div().self_stretch().flex_col().style("padding-top", "16px").child(el))
}

/// A problem a check found, as one line: where, what, and its fix.
pub(super) fn problem_line(p: &Value) -> String {
    let at = match p["line"].as_u64() {
        Some(n) => format!("{}:{n}", p["file"].as_str().unwrap_or_default()),
        None => p["file"].as_str().unwrap_or_default().to_string(),
    };
    format!(
        "{at} {} — {}",
        p["why"].as_str().unwrap_or_default(),
        p["fix"].as_str().unwrap_or_default()
    )
}

fn foot() -> Element {
    div()
        .self_stretch()
        .flex_row()
        .justify_end()
        .gap(10)
        .style("padding-top", "20px")
        .child(btn("btn Cancel", word("act.cancel"), TeamAct::Cancel, false, true))
        .child(btn("btn Save", word("team.save"), TeamAct::Save, true, true))
}

fn input_box(which: TeamField, text: &str) -> Element {
    input_el(Focus::Team(which))
        .self_stretch()
        .pad(8, 12)
        .bg(palette::SURFACE)
        .border(palette::LINE)
        .font_size(15)
        .text(text.to_string())
}

fn area_box(which: TeamField, text: &str) -> Element {
    textarea_el(Focus::Team(which))
        .self_stretch()
        .pad(10, 12)
        .bg(palette::SURFACE)
        .border(palette::LINE)
        .font_size(14)
        .text(text.to_string())
}

/// A row being added to a list: what it is, typed.
fn adding(props: &SheetProps, list: &str) -> Option<Element> {
    (props.team.adding.as_deref() == Some(list)).then(|| {
        div()
            .layer(format!("adding {list}"))
            .self_stretch()
            .pad(10, 0)
            .border_bottom(palette::LINE)
            .child(input_box(TeamField::Add, props.team.fields.add.text()))
    })
}

/// Edit files: `team.md` whole, saved over the text read.
fn file_editor(props: &SheetProps) -> Option<Element> {
    let read = props.team.file.as_ref()?;
    Some(
        div()
            .child(
                div()
                    .self_stretch()
                    .style("padding", "20px 0 8px")
                    .font_mono()
                    .font_size(12)
                    .color(palette::DIM)
                    .text(read.file.clone()),
            )
            .child(
                area_box(TeamField::File, props.team.fields.file.text()).font_mono().font_size(13),
            )
            .children(refused(props))
            .child(foot()),
    )
}

/// Team settings (card 20.2).
pub(super) fn render(props: &SheetProps, _project: &Path, weave: &str) -> Element {
    let title = word("team.settings_title");
    if let Some(files) = file_editor(props) {
        return frame(props, "team settings", weave, title, files);
    }
    let Some(d) = props.team.team.as_ref() else {
        return frame(props, "team settings", weave, title, div());
    };
    let now = &d.now;
    let mut col = div().children(refused(props));
    col = col
        .child(sec(word("team.what_it_does"), false, None, 20))
        .child(input_box(TeamField::Does, props.team.fields.does.text()).layer("description"))
        .child(sec(word("team.you_decide"), false, None, 20))
        .child(you_decide(now.each_step))
        .child(sec(
            word("team.looks_for_work"),
            false,
            Some(link("add on", TeamAct::Add("on".into()), word("desktop.settings.add"))),
            20,
        ));
    for (i, t) in now.on.iter().enumerate() {
        let key = format!("on.{i}");
        let every = t["every"].as_str().unwrap_or_default();
        col = col.child(st(
            format!("trigger {i}"),
            lab(&trigger_label(t), None, false),
            vec![
                pick(&key, &when(every), false),
                link(
                    "remove",
                    TeamAct::Remove { list: "on".into(), at: i },
                    word("desktop.settings.remove"),
                ),
            ],
        ));
        col = col.children(choices(props, &key, periods(&["5m", "10m", "15m", "30m", "1h", "1d"])));
    }
    col = col.children(adding(props, "on"));
    if props.advanced {
        col = col
            .child(sec(word("team.every_agent_uses"), true, None, 20))
            .child(st(
                "agent app",
                lab(
                    word("team.agent_app"),
                    Some((word("team.unless_own"), palette::MUTED, false)),
                    false,
                ),
                vec![pick("harness", &harness_title(props, now.harness.as_deref()), true)],
            ))
            .children(choices(props, "harness", harness_choices(props)))
            .child(st(
                "model and effort",
                lab(word("team.model_effort"), None, false),
                vec![
                    pick(
                        "model",
                        now.model.as_deref().unwrap_or(word("team.sessions_model")),
                        true,
                    ),
                    pick("effort", now.effort.as_deref().unwrap_or("—"), false),
                ],
            ))
            .children(choices(
                props,
                "model",
                model_choices(props, now.harness.as_deref(), now.model.as_deref()),
            ))
            .children(choices(props, "effort", effort_choices()))
            .child(sec(word("team.its_limits"), true, None, 20))
            .child(
                st(
                    "starts work",
                    lab(
                        word("team.starts_work"),
                        Some((word("team.within_only"), palette::MUTED, false)),
                        false,
                    ),
                    vec![super::settings::toggle(now.starts_work, false)],
                )
                .on_click(TeamAct::Toggle("starts_work".into())),
            )
            .child(st(
                "at once",
                lab(word("team.at_once"), None, false),
                vec![pick("agents_at_once", &now.agents_at_once.to_string(), false)],
            ))
            .children(choices(props, "agents_at_once", numbers(1..=6)))
            .child(st(
                "steps per item",
                lab(word("team.steps_per_item"), None, false),
                vec![pick("steps_per_item", &now.steps_per_item.to_string(), false)],
            ))
            .children(choices(props, "steps_per_item", numbers(1..=10)))
            .child(st(
                "silent after",
                lab(word("team.silent_after"), None, false),
                vec![pick("silent_after", &when(&now.silent_after), false)],
            ))
            .children(choices(props, "silent_after", periods(&["5m", "10m", "15m", "30m", "1h"])))
            .child(sec(word("team.its_files"), true, None, 20))
            .child(st(
                "its files",
                lab(&format!(".fab7/weaves/{weave}"), None, false),
                vec![link("edit files", TeamAct::EditFiles, word("team.edit_files"))],
            ));
    }
    frame(props, "team settings", weave, title, col.child(foot()))
}

/// What a skill or an MCP server of the agent says of itself, as the
/// daemon read it: ready, or not set up yet with its guide.
fn readiness<'a>(
    props: &'a SheetProps,
    project: &Path,
    weave: &str,
    agent: &str,
    list: &str,
    name: &str,
) -> Option<&'a Value> {
    let view = props.client(project)?.weaves.iter().find(|w| w["weave"] == weave)?;
    let a = view["agents"].as_array()?.iter().find(|a| a["name"] == agent)?;
    a["input"][list].as_array()?.iter().find(|x| x["name"] == name)
}

/// An agent's block, 16 px under what is above it: its name and what it is
/// for, then its rows.
fn block(layer: &str, name: &str, what: &str, rows: Vec<Element>) -> Element {
    let block = div()
        .layer(layer.to_string())
        .self_stretch()
        .flex_col()
        .style("padding", "4px 16px 8px")
        .bg(palette::SURFACE_ALT)
        .border(palette::LINE)
        .child(
            div()
                .self_stretch()
                .flex_row()
                .items_baseline()
                .gap(10)
                .style("padding", "10px 0 4px")
                .child(div().font_mono().font_size(12).font_weight(600).text(name.to_string()))
                .child(div().font_size(13).color(palette::MUTED).text(what.to_string())),
        )
        .children(rows);
    div().self_stretch().flex_col().style("padding-top", "16px").child(block)
}

/// An agent (card 20.3): what it does, its input, its execution, its output.
pub(super) fn render_agent(
    props: &SheetProps,
    project: &Path,
    weave: &str,
    agent: &str,
) -> Element {
    if let Some(files) = file_editor(props) {
        return frame(props, "team agent", weave, agent, files);
    }
    let Some(d) = props.team.agent.as_ref() else {
        return frame(props, "team agent", weave, agent, div());
    };
    let now = &d.now;
    let f = &props.team.fields;
    let mut input: Vec<Element> = Vec::new();
    let prompt = match props.team.prompt_open {
        true => area_box(TeamField::Prompt, f.prompt.text()),
        false => div()
            .layer("prompt")
            .self_stretch()
            .pad(10, 12)
            .bg(palette::SURFACE)
            .border(palette::LINE)
            .font_size(14)
            .text(f.prompt.text().to_string()),
    };
    input.push(sec(
        word("team.prompt"),
        false,
        Some(link("edit prompt", TeamAct::EditPrompt, word("team.edit"))),
        14,
    ));
    input.push(prompt);
    let lists: [(&str, &str, &Vec<String>, bool); 3] = [
        ("skills", word("team.skills"), &now.skills, false),
        ("tools", word("team.tools"), &now.tools, true),
        ("mcp", word("team.mcp"), &now.mcp, true),
    ];
    for (list, name, items, advanced) in lists {
        if advanced && !props.advanced {
            continue;
        }
        let add =
            link(&format!("add {list}"), TeamAct::Add(list.into()), word("desktop.settings.add"));
        input.push(sec(name, advanced, Some(add), 14));
        for (i, item) in items.iter().enumerate() {
            let said = readiness(props, project, weave, agent, list, item);
            let ready = said.and_then(|r| r["ready"].as_bool());
            let under = match (list, ready) {
                ("tools", _) | (_, None) => None,
                (_, Some(true)) => Some((word("team.ready"), colour(Tone::Teal), false)),
                (_, Some(false)) => Some((word("team.not_set_up"), colour(Tone::Amber), false)),
            };
            let mut controls = Vec::new();
            let guide = said.and_then(|r| r["guides"].as_array()?.first()?.as_str());
            if let (Some(false), Some(guide)) = (ready, guide) {
                controls.push(link(
                    "guide",
                    SheetAct::OpenGuide(guide.to_string()),
                    word("team.how_set_up"),
                ));
            }
            controls.push(link(
                "remove",
                TeamAct::Remove { list: list.into(), at: i },
                word("desktop.settings.remove"),
            ));
            input.push(st(format!("{list} {item}"), lab(item, under, false), controls));
        }
        input.extend(adding(props, list));
    }

    let mut execution = vec![st(
        "agent app",
        lab(word("team.agent_app"), None, false),
        vec![pick("harness", &harness_title(props, Some(&now.harness)), true)],
    )];
    execution.extend(choices(props, "harness", harness_choices(props)));
    if !d.lead {
        execution.push(
            st(
                "needs me",
                lab(word("team.waits_send"), None, false),
                vec![super::settings::toggle(now.needs_me, false)],
            )
            .on_click(TeamAct::Toggle("needs_me".into())),
        );
    }
    if props.advanced {
        execution.push(st(
            "model and effort",
            lab(word("team.model_effort"), None, true),
            vec![
                pick("model", now.model.as_deref().unwrap_or(word("team.sessions_model")), true),
                pick("effort", now.effort.as_deref().unwrap_or("—"), false),
            ],
        ));
        execution.extend(choices(
            props,
            "model",
            model_choices(props, Some(&now.harness), now.model.as_deref()),
        ));
        execution.extend(choices(props, "effort", effort_choices()));
        if !d.lead {
            let routes: [(&str, Option<&str>); 4] = [
                ("team.route.best", None),
                ("team.route.direct", Some("direct")),
                ("team.route.goal", Some("goal")),
                ("team.route.plan", Some("plan")),
            ];
            let mut seg = div().layer("route").shrink_0().flex_row().border(palette::LINE);
            for (key, route) in routes {
                let on = now.route.as_deref() == route;
                seg = seg.child(
                    div()
                        .layer(format!("route {}", word(key)))
                        .on_click(TeamAct::Route(route.map(str::to_string)))
                        .pad(6, 12)
                        .font_size(13)
                        .font_weight(if on { 600 } else { 400 })
                        .bg(if on { palette::SELECTED_BG } else { "transparent" })
                        .color(if on { palette::BLUE_BORDER } else { palette::MUTED })
                        .text(word(key).to_string()),
                );
            }
            execution.push(st("how weft asks", lab(word("team.how_asks"), None, true), vec![seg]));
            let repo = now.repos.first().cloned().unwrap_or_else(|| ".".into());
            let row = match props.team.repo_open {
                true => st(
                    "where it works",
                    lab(word("team.where_works"), None, true),
                    vec![
                        input_box(TeamField::Repo, f.repo.text())
                            .w(240)
                            .style("align-self", "auto"),
                    ],
                ),
                false => st(
                    "where it works",
                    lab(word("team.where_works"), Some((&repo, palette::DIM, true)), true),
                    vec![link("change repo", TeamAct::ChangeRepo, word("team.change"))],
                ),
            };
            execution.push(row);
        }
    }

    let output = vec![
        sec(word("team.expected"), false, None, 14),
        area_box(TeamField::Expect, f.expect.text()),
        div().h(8).shrink_0(),
    ];
    let col = div()
        .children(refused(props))
        .child(sec(word("team.what_it_does"), false, None, 18))
        .child(input_box(TeamField::Does, f.does.text()).layer("description"))
        .child(block("input", word("team.input"), word("team.input_what"), input))
        .child(block("execution", word("team.execution"), word("team.execution_what"), execution))
        .child(block("output", word("team.output"), word("team.output_what"), output))
        .child(foot());
    frame(props, "team agent", weave, agent, col)
}
