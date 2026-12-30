//! Settings › Steps: the rules each step of the ring sends under a message,
//! the command each agent app gets before it, and all of it as it goes.

use serde_json::json;
use weft_core::steps::{Rule, STEPS, Set, of_config};
use weft_core::words::{fill, word};

use super::SheetProps;
use super::settings::{group, link, toggle};
use crate::action::{Focus, SheetAct};
use crate::gpui::{Element, div, input_el, palette, span};
use crate::session_view::step_colour;

pub(super) fn render(props: &SheetProps) -> Element {
    let sets = props.links().find_map(|c| c.config.as_ref()).map(of_config).unwrap_or_default();
    let page = div().layer("steps settings").self_stretch().flex_col().child(tabs(props));
    let Some(set) = sets.into_iter().find(|s| s.step == props.step) else { return page };
    let key = |part: &str, of: &str| -> Vec<String> {
        ["steps", set.step.id(), part, of].map(String::from).to_vec()
    };
    let add = key("rules", &set.rules.len().to_string());
    let adding = props.setting_editing == Some(&add);
    let rows = set.rules.iter().enumerate().map(|(n, rule)| {
        let key = key("rules", &n.to_string());
        let turn = SheetAct::Choose { key: key.clone(), value: Some(json!(!rule.on)) };
        let mut switch = toggle(rule.on);
        switch = switch.role("switch").aria_label(rule.text.clone()).aria_selected(rule.on);
        let row = row(format!("rule {n}")).child(switch.on_click(turn));
        if props.setting_editing == Some(&key) {
            return row.child(typed(props));
        }
        let ink = if rule.on { palette::TEXT } else { palette::DIM };
        let text = div().flex_1().style("min-width", "0").font_size(15).color(ink);
        row.child(text.style("line-height", "19px").text(rule.text.clone()))
            .child(link("edit rule", SheetAct::EditSetting(key), word("team.edit")).shrink_0())
    });
    let rows: Vec<Element> = rows.collect();
    let new = adding.then(|| row("rule new".into()).child(typed(props)));
    let page = page
        .child(group(
            word("steps.rules_head"),
            Some(link("add rule", SheetAct::EditSetting(add), word("desktop.settings.add"))),
        ))
        .children(rows)
        .children(new)
        .child(group(word("steps.command"), None));

    let picked = |h: &&weft_core::harness::Harness| Some(h.name.as_str()) == props.step_app;
    let app = props.harnesses.iter().find(picked).or(props.harnesses.iter().next());
    let Some(app) = app else { return page };
    page.children(command(props, &set, app, key("commands", &app.name)))
        .child(group(word("steps.gets"), None))
        .child(gets(props, set.clone(), &app.name))
        .children(set.changed.then(|| {
            let step = ["steps", set.step.id()].map(String::from).to_vec();
            let reset = SheetAct::Choose { key: step, value: None };
            let reset = link("reset step", reset, word("steps.reset"));
            div().self_stretch().flex_row().pad(12, 0).child(reset)
        }))
}

fn tabs(props: &SheetProps) -> Element {
    let tabs = STEPS.iter().enumerate().map(|(n, step)| {
        let on = *step == props.step;
        let tab = div()
            .layer(format!("step tab {}", step.id()))
            .role("tab")
            .aria_selected(on)
            .on_click(SheetAct::StepShown(*step))
            .pad(7, 14)
            .font_size(13)
            .font_weight(if on { 600 } else { 400 })
            .color(if on { step_colour(*step) } else { palette::TEXT })
            .bg(if on { palette::SELECTED_BG } else { "transparent" })
            .border(if on { step_colour(*step) } else { palette::LINE })
            .style("border-radius", "0")
            .text(step.name());
        if n == 0 { tab } else { tab.style("margin-left", "-1px") }
    });
    div()
        .layer("step tabs")
        .role("tablist")
        .self_stretch()
        .flex_row()
        .style("padding", "14px 0 4px")
        .children(tabs)
}

fn row(layer: String) -> Element {
    div()
        .layer(layer)
        .self_stretch()
        .flex_row()
        .items_center()
        .gap(12)
        .pad(12, 0)
        .border_bottom(palette::LINE)
}

fn typed(props: &SheetProps) -> Element {
    div()
        .layer("setting value")
        .flex_1()
        .style("min-width", "0")
        .pad(6, 10)
        .bg(palette::SURFACE)
        .border(palette::BLUE_BORDER)
        .font_size(13)
        .child(input_el(Focus::Setting).text(props.setting_text.to_string()).font_size(13))
}

/// The command that goes before the words in one app, and which app's.
fn command(
    props: &SheetProps,
    set: &Set,
    app: &weft_core::harness::Harness,
    key: Vec<String>,
) -> Vec<Element> {
    const PICK: &str = "steps.app";
    let now = set.commands.get(&app.name).cloned().unwrap_or_default();
    let pick = div()
        .layer("step app")
        .on_click(SheetAct::OpenChoice(vec![PICK.to_string()]))
        .shrink_0()
        .pad(7, 10)
        .bg(palette::SURFACE)
        .border(palette::LINE)
        .font_size(14)
        .text(format!("{} ▾", app.title));
    let field = if props.setting_editing == Some(&key) {
        typed(props)
    } else {
        div()
            .layer("step command")
            .role("textbox")
            .aria_label(word("steps.command"))
            .on_click(SheetAct::EditSetting(key))
            .flex_1()
            .style("min-width", "0")
            .h(34)
            .flex_row()
            .items_center()
            .pad(0, 10)
            .bg(palette::SURFACE)
            .border(palette::LINE_HOVER)
            .font_mono()
            .font_size(13)
            .text(now.command.clone())
    };
    let choices = (props.choice == Some(PICK)).then(|| {
        let of = |h: &weft_core::harness::Harness| {
            div()
                .layer(format!("choice {}", h.title))
                .on_click(SheetAct::StepApp(h.name.clone()))
                .self_stretch()
                .pad(8, 16)
                .font_size(13)
                .text(h.title.clone())
        };
        div()
            .layer(format!("choices {PICK}"))
            .self_stretch()
            .flex_col()
            .bg(palette::SURFACE_ALT)
            .border_bottom(palette::LINE)
            .children(props.harnesses.iter().map(of))
    });
    let only = (!now.only.is_empty()).then(|| {
        let commands = now.only.join(", ");
        let said = fill("steps.only", &[("harness", &app.title), ("commands", &commands)]);
        let said = div().layer("step command only").self_stretch().pad(8, 0).text(said);
        said.font_size(13).color(palette::AMBER)
    });
    let row = row("step command row".into()).child(pick).child(field);
    [Some(row), choices, only].into_iter().flatten().collect()
}

/// What the app gets, with what is typed in a field here in its place.
fn gets(props: &SheetProps, mut set: Set, app: &str) -> Element {
    let typing = props.setting_editing.map(Vec::as_slice);
    if let Some([_, step, part, of]) = typing
        && step == set.step.id()
    {
        let text = props.setting_text.trim().to_string();
        match (part.as_str(), of.parse::<usize>()) {
            ("rules", Ok(n)) => match set.rules.get_mut(n) {
                Some(rule) => rule.text = text,
                None if !text.is_empty() => set.rules.push(Rule { text, on: true }),
                None => {}
            },
            _ => {
                if let Some(c) = set.commands.get_mut(of).filter(|c| c.command != text) {
                    // The rule that goes with the command goes with no other.
                    (c.command, c.adds) = (text, None);
                }
            }
        }
        set.rules.retain(|r| !r.text.is_empty());
    }
    let sent = set.sent(app);
    let message = div()
        .pad(1, 6)
        .border_dashed(palette::LINE_HOVER)
        .style("border-radius", "3px")
        .color(palette::MUTED)
        .text(word("steps.message"));
    let command =
        (!sent.command.is_empty()).then(|| span(sent.command.clone()).color(step_colour(set.step)));
    let first = div().flex_row().items_center().gap(8).children(command).child(message);
    let rules = sent.rules.iter().map(|r| div().self_stretch().text(r.clone()));
    let rules = (!sent.rules.is_empty())
        .then(|| div().self_stretch().flex_col().style("padding-top", "19px").children(rules));
    div()
        .layer("step gets")
        .self_stretch()
        .flex_col()
        .pad(10, 12)
        .bg(palette::CANVAS)
        .border(palette::LINE)
        .font_mono()
        .font_size(12)
        .style("line-height", "19px")
        .child(first)
        .children(rules)
}
