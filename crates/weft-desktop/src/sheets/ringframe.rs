//! Settings › Rules: what the person works on, and each practice's rules,
//! switched on and off; with Advanced settings, the core rules per phase,
//! each rule's tier and a preview of the Rules block a route gets. Also
//! Eval's "While reading, Eval never". Every project's; a project's own are
//! in its settings.

use serde_json::Value;
use weft_core::words::{fill, word};

use super::SheetProps;
use super::settings::{group, line_row, link};
use crate::action::{Focus, SheetAct};
use crate::daemon::Then;
use crate::gpui::{Element, div, input_el, palette};

fn key(parts: &[&str]) -> Vec<String> {
    parts.iter().map(|p| p.to_string()).collect()
}

/// A field for one setting, typed in place while it is being edited.
fn field(props: &SheetProps, k: Vec<String>, shown: String) -> Element {
    let editing = props.setting_editing.is_some_and(|(p, e)| p.is_none() && *e == k);
    let boxed = div()
        .layer("setting value")
        .flex_1()
        .pad(5, 8)
        .bg(palette::SURFACE_ALT)
        .border(palette::LINE)
        .font_size(12);
    if editing {
        boxed.child(input_el(Focus::Setting).text(props.setting_text.to_string()).font_size(12))
    } else {
        boxed
            .on_click(SheetAct::EditSetting { project: None, key: k })
            .color(palette::MUTED)
            .text(shown)
    }
}

/// What a Settings read shows until RingFrame answers: that it is asked,
/// breathing, or why RingFrame would not say, with Try again.
pub(super) fn unanswered(refused: Option<&String>, then: Then) -> Element {
    match refused {
        Some(why) => {
            let again = SheetAct::TryAgain { project: Default::default(), then };
            crate::waiting::failed(
                fill("desktop.settings.refused", &[("why", why)]),
                Some(again.into()),
            )
        }
        None => crate::waiting::busy_line(word("desktop.settings.asking"), palette::MUTED),
    }
}

/// RingFrame's rules, every project's, once the daemon has said them.
fn rules_read<'a>(props: &'a SheetProps) -> Option<&'a Value> {
    props.links().find_map(|c| c.read.get(&Then::Rules))
}

/// What shows until RingFrame's rules are said.
fn rules_waiting(props: &SheetProps) -> Element {
    let then = Then::Rules;
    let refused = props.links().find_map(|c| c.refused.get(&then));
    unanswered(refused, then.clone())
}

/// The machine's RingFrame layer, as the daemon last said it.
fn layer_of(props: &SheetProps) -> Value {
    props
        .links()
        .find_map(|c| c.config.as_ref())
        .map_or(Value::Null, |c| c["machine"]["ringframe"].clone())
}

/// One row: its name, what it is, and its controls; a line under it.
fn line(layer: impl Into<String>, label: &str, what: &str) -> Element {
    line_row(layer, label, (!what.is_empty()).then_some(what))
}

/// While reading, Eval never: the machine's list, else RingFrame's own, each
/// with Remove; `+ Add` types one.
pub(super) fn eval_never(props: &SheetProps) -> Element {
    let deny_add = key(&["ringframe", "eval", "deny", "+"]);
    let add = link(
        "add deny",
        SheetAct::EditSetting { project: None, key: deny_add.clone() },
        word("desktop.settings.add"),
    );
    let mut el = div().layer("eval never").self_stretch().flex_col().child(group(
        word("settings.eval.never"),
        false,
        Some(add),
    ));
    let Some(rules) = rules_read(props) else {
        return el.child(rules_waiting(props));
    };
    let layer = layer_of(props);
    let deny = layer["eval"]["deny"].as_array().cloned();
    let shipped = deny.is_none();
    let listed = deny.or_else(|| rules["judges"]["deny"].as_array().cloned());
    if props.setting_editing.is_some_and(|(p, k)| p.is_none() && *k == deny_add) {
        el = el.child(div().self_stretch().flex_row().pad(8, 0).child(field(
            props,
            deny_add,
            String::new(),
        )));
    }
    for (i, rule) in listed.iter().flatten().enumerate() {
        el = el.child(
            line(format!("deny {i}"), rule.as_str().unwrap_or_default(), "")
                .children(shipped.then(|| {
                    div()
                        .font_mono()
                        .font_size(10)
                        .color(palette::DIM)
                        .text(word("settings.eval.built_in"))
                }))
                .child(link(
                    "remove",
                    SheetAct::Choose {
                        project: None,
                        key: key(&["ringframe", "eval", "deny", &i.to_string()]),
                        value: None,
                    },
                    word("desktop.settings.remove"),
                )),
        );
    }
    el
}
