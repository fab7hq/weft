//! Settings: the machine's, for every project, in sections listed beside the
//! one shown. General holds the machine's name, Start Weft at login, Notify
//! me and how long finished sessions are kept; Eval who reads, how carefully,
//! and what it never does; Agent apps how each stands. Each is set through the
//! daemon and shows what it last said. While projects' own settings stop, what
//! that changes stands under Eval's until the person proceeds.

use serde_json::{Value, json};
use weft_core::models::Offers;
use weft_core::session::Named;
use weft_core::words::{fill, word};

use super::SheetProps;
use crate::action::{Action, Focus, Setting, SettingsTab, SheetAct, WindowAct};
use crate::gpui::{Element, div, edge_bar, input_el, palette};
use crate::ui::{Size, Tone, button, section_label};

/// What a setting takes.
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    /// A harness, or the agent's own.
    DebateHarness,
    /// An effort, or the judge's default.
    Effort,
    /// A model, picked or typed as the judges' harness takes one; empty is the
    /// session's.
    Model,
}

/// One of Eval's settings.
struct Entry {
    key: &'static [&'static str],
    /// Its name in a row's layer.
    name: String,
    label: String,
    what: Option<String>,
    kind: Kind,
}

const ROLES: [(&str, &str, &str); 2] = [
    ("read", "Read", "desktop.settings.read"),
    ("question", "Questions", "desktop.settings.question"),
];

/// Every one of Eval's settings, in their order.
fn entries() -> Vec<Entry> {
    let mut out = vec![Entry {
        key: &["eval", "debate", "harness"],
        name: word("desktop.settings.runs_in").to_string(),
        label: word("desktop.settings.runs_in").to_string(),
        what: Some(word("desktop.settings.runs_in_what").to_string()),
        kind: Kind::DebateHarness,
    }];
    for (role, name, key) in ROLES {
        let role_key: &'static [&'static str] = match role {
            "read" => &["eval", "debate", "read", "model"],
            _ => &["eval", "debate", "question", "model"],
        };
        let effort_key: &'static [&'static str] = match role {
            "read" => &["eval", "debate", "read", "effort"],
            _ => &["eval", "debate", "question", "effort"],
        };
        let shown = word(key);
        out.push(Entry {
            key: role_key,
            name: format!("{name} model"),
            label: fill("desktop.settings.model", &[("role", shown)]),
            what: None,
            kind: Kind::Model,
        });
        out.push(Entry {
            key: effort_key,
            name: format!("{name} effort"),
            label: fill("desktop.settings.effort", &[("role", shown)]),
            what: None,
            kind: Kind::Effort,
        });
    }
    out
}

pub(super) fn render(props: &SheetProps, tab: SettingsTab) -> Element {
    let stops = what_stops(props);
    let tab = if stops.is_some() { SettingsTab::Eval } else { tab };
    let body = match tab {
        SettingsTab::General => general(props),
        SettingsTab::Steps => super::steps::render(props),
        SettingsTab::Voice => super::voice::render(props),
        SettingsTab::Eval => eval(props),
        SettingsTab::Apps => super::harnesses::render(props),
    };
    let title = SECTIONS.iter().find(|(t, ..)| *t == tab).map_or("", |(_, _, key)| word(key));
    let shown = div()
        .layer(format!("settings section {title}"))
        .self_stretch()
        .flex_col()
        .child(div().font_weight(600).font_size(17).text(title.to_string()))
        .child(body);
    let page = div()
        .layer("sheet body")
        .self_stretch()
        .flex_1()
        .flex_row()
        .justify_center()
        .gap(48)
        .style("padding", "32px 16px 20px")
        .style("min-height", "0px")
        .children(stops.is_none().then(|| nav(props, tab)))
        .child(
            div()
                .layer("settings shown")
                .self_stretch()
                .flex_1()
                .style("max-width", "600px")
                .flex_col()
                .style("overflow-y", "auto")
                .child(shown),
        );
    div()
        .layer("sheet Settings")
        .flex_1()
        .self_stretch()
        .flex_col()
        .child(page)
        .children(super::harnesses::login(props))
        .children(stops)
}

/// What stops with projects' own settings, as the daemon says it, until the
/// person proceeds: their old tables are then taken out.
fn what_stops(props: &SheetProps) -> Option<Element> {
    let config = props.links().find_map(|c| c.config.as_ref())?;
    config["retired"].as_array().filter(|r| !r.is_empty())?;
    let row = |r: &Value| {
        let said = |key: &str| r[key].as_str().unwrap_or_default().to_string();
        div()
            .self_stretch()
            .flex_row()
            .gap(12)
            .pad(9, 0)
            .border_top(palette::LINE)
            .font_size(13)
            .child(div().w(154).shrink_0().color(palette::MUTED).text(said("name")))
            .child(div().flex_1().style("min-width", "0").text(said("said")))
    };
    let every = fill("settings.review.every", &[("machine", props.machine)]);
    let head = div()
        .self_stretch()
        .flex_row()
        .items_baseline()
        .gap(8)
        .style("padding-bottom", "8px")
        .child(div().font_weight(600).font_size(15).text(word("settings.review.title")))
        .child(div().font_size(13).color(palette::MUTED).text(every));
    let close = button("btn Close", word("act.close"), SheetAct::Back, Tone::Plain, Size::Sheet);
    let proceed = SheetAct::RetireProjects;
    let proceed = button("btn Proceed", word("act.proceed"), proceed, Tone::Primary, Size::Sheet);
    let why = word("settings.review.why");
    Some(
        div()
            .layer("project settings stop")
            .self_stretch()
            .shrink_0()
            .flex_col()
            .style("position", "relative")
            .style("padding", "14px 20px")
            .bg(palette::SURFACE_ALT)
            .child(edge_bar("top", 2, palette::BLUE_BORDER))
            .child(head)
            .child(
                div()
                    .self_stretch()
                    .flex_col()
                    .style("max-height", "240px")
                    .style("overflow-y", "auto")
                    .children(config["what_stops"].as_array().into_iter().flatten().map(row)),
            )
            .child(
                div()
                    .self_stretch()
                    .flex_row()
                    .items_center()
                    .gap(10)
                    .child(div().flex_1().font_size(13).color(palette::MUTED).text(why))
                    .child(close)
                    .child(proceed),
            ),
    )
}

/// The sections, in their order: each by its name in a layer, and its word.
const SECTIONS: [(SettingsTab, &str, &str); 5] = [
    (SettingsTab::General, "General", "settings.general"),
    (SettingsTab::Steps, "Steps", "settings.steps"),
    (SettingsTab::Voice, "Voice", "settings.voice"),
    (SettingsTab::Eval, "Eval", "settings.eval"),
    (SettingsTab::Apps, "Agent apps", "settings.apps"),
];

/// The sections listed beside the one shown.
fn nav(props: &SheetProps, shown: SettingsTab) -> Element {
    let needing = super::harnesses::needing(props);
    let mut list =
        div().layer("settings sections").w(210).self_stretch().shrink_0().flex_col().gap(2).child(
            div()
                .style("padding", "0 0 14px 0")
                .font_weight(600)
                .font_size(19)
                .text(word("web.settings.title")),
        );
    for (tab, name, key) in SECTIONS {
        let on = tab == shown;
        let mut item = div()
            .layer(format!("settings tab {name}"))
            .on_click(SheetAct::SettingsTab(tab))
            .self_stretch()
            .flex_row()
            .items_center()
            .pad(8, 10)
            .font_size(14)
            .style("line-height", "18px")
            .font_weight(if on { 600 } else { 400 })
            .color(if on { palette::TEXT } else { palette::MUTED })
            .bg(if on { palette::SELECTED_BG } else { "transparent" })
            .style(
                "border-left",
                format!("2px solid {}", if on { palette::BLUE_BORDER } else { "transparent" }),
            )
            .child(div().flex_1().text(word(key)));
        if tab == SettingsTab::Apps && needing > 0 {
            item = item.child(
                div()
                    .layer("apps needing")
                    .font_size(12)
                    .font_weight(600)
                    .color(palette::AMBER)
                    .text(format!("■ {needing}")),
            );
        }
        list = list.child(item);
    }
    list
}

/// A switch, as the cards draw it: a track, its knob at the right when on.
pub(super) fn toggle(on: bool) -> Element {
    let track = if on { palette::BLUE } else { palette::LINE };
    let knob = div()
        .layer(if on { "switch on" } else { "switch off" })
        .w(14)
        .h(14)
        .bg("#ffffff")
        .style("border-radius", format!("{}px", palette::RADIUS_CONTROL));
    let mut el = div()
        .layer("setting switch")
        .shrink_0()
        .w(32)
        .h(22)
        .pad(4, 3)
        .flex_row()
        .items_center()
        .bg(track)
        .panel_corners()
        .child(knob);
    if on {
        el = el.justify_end();
    }
    el
}

/// A section's group of rows: its name in the eyebrow's capitals, and its one
/// act on the right.
pub(super) fn group(name: impl Into<String>, act: Option<Element>) -> Element {
    div()
        .self_stretch()
        .flex_row()
        .items_center()
        .style("padding", "20px 0 6px")
        .child(div().flex_1().child(section_label(name)))
        .children(act)
}

/// One row: its name and what it does, then its controls; a line under it.
pub(super) fn line_row(layer: impl Into<String>, label: &str, what: Option<&str>) -> Element {
    row_of(layer, label_col(label, what))
}

/// One row around what names it; a line under it.
pub(super) fn row_of(layer: impl Into<String>, named: Element) -> Element {
    div()
        .layer(layer)
        .self_stretch()
        .flex_row()
        .gap(12)
        .pad(10, 0)
        .items_center()
        .border_bottom(palette::LINE)
        .child(named)
}

/// A link that acts: `+ Add`, Reset, Edit, Remove.
pub(super) fn link(layer: &str, act: impl Into<Action>, text: &str) -> Element {
    div()
        .layer(layer)
        .on_click(act)
        .font_size(12)
        .color(palette::BLUE_BORDER)
        .text(text.to_string())
}

/// General: appearance, the machine's name, Start Weft at login, Notify me,
/// how long finished sessions stay.
fn general(props: &SheetProps) -> Element {
    let config = props.links().find_map(|c| c.config.as_ref());
    let notify = config.and_then(|c| c["machine"]["notify"].as_bool());
    let start_at_login = props.links().any(|c| c.start_at_login);
    let switched = |name: &str, act: Action, label: &str, what: &str, on: bool| {
        line_row(format!("setting {name}"), label, Some(what)).on_click(act).child(toggle(on))
    };
    div()
        .self_stretch()
        .flex_col()
        .child(appearance_row(props))
        .child(name_row(props))
        .child(switched(
            "Start at login",
            WindowAct::ToggleStartAtLogin.into(),
            word("settings.login"),
            word("settings.login_what"),
            start_at_login,
        ))
        .child(switched(
            "Notifications",
            SheetAct::Toggle(Setting::Notify).into(),
            word("settings.notify"),
            word("settings.notify_what"),
            notify != Some(false),
        ))
        .child(keep_row(props, "sessions", "settings.keep"))
        .child(keep_row(props, "files", "settings.keep_files"))
}

/// One of a few choices that stand side by side.
pub(super) struct Segment {
    pub layer: String,
    pub name: &'static str,
    pub on: bool,
    pub act: Action,
}

pub(super) fn segments(name: &str, options: impl IntoIterator<Item = Segment>) -> Element {
    let options = options.into_iter().enumerate().map(|(i, o)| {
        let opt = div()
            .layer(o.layer)
            .role("radio")
            .aria_selected(o.on)
            .on_click(o.act)
            .h(34)
            .pad(0, 13)
            .flex_row()
            .items_center()
            .font_size(13)
            .font_weight(if o.on { 600 } else { 400 })
            .bg(if o.on { palette::SELECTED_BG } else { "transparent" })
            .color(if o.on { palette::BLUE_BORDER } else { palette::MUTED })
            .text(o.name);
        match i {
            0 => opt,
            _ => opt.style("border-left", format!("1px solid {}", palette::LINE)),
        }
    });
    div()
        .role("radiogroup")
        .aria_label(name)
        .shrink_0()
        .flex_row()
        .style("overflow", "hidden")
        .bg(palette::SURFACE)
        .border(palette::LINE)
        .children(options)
}

/// Appearance: System, Light or Dark, stored on this device only.
fn appearance_row(props: &SheetProps) -> Element {
    use weft_core::state::Appearance;
    let choices = [
        (Appearance::System, "settings.appearance.system"),
        (Appearance::Light, "settings.appearance.light"),
        (Appearance::Dark, "settings.appearance.dark"),
    ];
    let options = choices.map(|(choice, key)| Segment {
        layer: format!("appearance {}", word(key)),
        name: word(key),
        on: props.appearance == choice,
        act: WindowAct::SetAppearance(choice).into(),
    });
    let seg = segments(word("settings.appearance"), options).layer("setting appearance options");
    line_row(
        "setting Appearance",
        word("settings.appearance"),
        Some(word("settings.appearance_what")),
    )
    .child(seg)
}

/// A setting's value in its box: a field while it is typed, else what it
/// says, which opens it.
fn boxed_field(props: &SheetProps, key: Vec<String>, said: String, width: u32) -> Element {
    let editing = props.setting_editing.is_some_and(|k| *k == key);
    let field = div()
        .layer("setting value")
        .w(width)
        .pad(6, 10)
        .bg(palette::SURFACE_ALT)
        .border(palette::LINE)
        .font_size(13)
        .style("min-width", "0px");
    if editing {
        field.child(input_el(Focus::Setting).text(props.setting_text.to_string()).font_size(13))
    } else {
        field
            .on_click(SheetAct::EditSetting(key))
            .color(palette::TEXT)
            .style("white-space", "nowrap")
            .style("overflow", "hidden")
            .style("text-overflow", "ellipsis")
            .text(said)
    }
}

/// The machine's name: what Weft and the person's devices call it, typed
/// in its field and kept on Enter. Of any length, it ends in an ellipsis.
fn name_row(props: &SheetProps) -> Element {
    let field = boxed_field(props, vec!["name".to_string()], props.machine.to_string(), 220);
    line_row("setting Name", word("desktop.settings.name"), Some(word("settings.name_what")))
        .child(field)
}

/// The choices of how long something is kept: a number of days and its word; 0 keeps
/// them all.
const KEEP: [(u64, &str); 4] = [
    (3, "settings.keep.3"),
    (7, "settings.keep.7"),
    (30, "settings.keep.30"),
    (0, "settings.keep.forever"),
];

/// Where the daemon says how many days apply of a setting that is a number of
/// them; none for any other.
pub fn days_of(key: &[String]) -> Option<&'static str> {
    match key {
        [of, days] if days == "keep_days" => match of.as_str() {
            "sessions" => Some("keep_days"),
            "files" => Some("keep_files_days"),
            _ => None,
        },
        _ => None,
    }
}

/// How long something is kept: 3 days, a week, a month, Custom or Keep
/// forever. Custom shows a field of days beside the choice, kept on Enter.
fn keep_row(props: &SheetProps, of: &str, name: &'static str) -> Element {
    let key = vec![of.to_string(), "keep_days".to_string()];
    let days = props
        .links()
        .find_map(|c| c.config.as_ref()?["effective"][days_of(&key)?].as_u64())
        .unwrap_or(weft_core::config::KEEP_DAYS);
    let preset = KEEP.iter().find(|(d, _)| *d == days).filter(|_| props.keep_custom != Some(&key));
    let said = preset.map_or(word("settings.keep.custom"), |(_, w)| word(w));
    let dotted = key.join(".");
    let pick = div()
        .layer("setting value")
        .on_click(SheetAct::OpenChoice(key.clone()))
        .w(150)
        .pad(6, 10)
        .bg(palette::SURFACE_ALT)
        .border(palette::LINE)
        .font_size(13)
        .text(format!("{said} ▾"));
    let mut row = line_row(
        format!("setting {}", word(name)),
        word(name),
        Some(word(&format!("{name}_what"))),
    )
    .child(pick);
    if preset.is_none() {
        row = row
            .child(boxed_field(props, key.clone(), days.to_string(), 70).layer("setting days"))
            .child(div().font_size(13).color(palette::DIM).text(word("settings.days")));
    }
    let list = (props.choice == Some(dotted.as_str())).then(|| {
        let mut list = div()
            .layer(format!("choices {dotted}"))
            .self_stretch()
            .flex_col()
            .bg(palette::SURFACE_ALT)
            .border_bottom(palette::LINE);
        let option = |title: &str, act: SheetAct| {
            div()
                .layer(format!("choice {title}"))
                .on_click(act)
                .self_stretch()
                .pad(8, 16)
                .font_size(13)
                .text(title.to_string())
        };
        for (d, w) in &KEEP[..3] {
            let act = SheetAct::Choose { key: key.clone(), value: Some(json!(d)) };
            list = list.child(option(word(w), act));
        }
        list = list.child(option(word("settings.keep.custom"), SheetAct::KeepCustom(key.clone())));
        let forever = SheetAct::Choose { key: key.clone(), value: Some(json!(0)) };
        list.child(option(word("settings.keep.forever"), forever))
    });
    div().self_stretch().flex_col().child(row).children(list)
}

/// One switch: its name and what it does, and its badge; the row turns it.
pub(super) fn switch(
    name: &str,
    act: impl Into<Action>,
    label: &str,
    what: &str,
    badge: Element,
) -> Element {
    div()
        .layer(format!("setting {name}"))
        .on_click(act)
        .self_stretch()
        .flex_row()
        .gap(12)
        .pad(11, 16)
        .items_center()
        .child(label_col(label, Some(what)))
        .child(badge)
}

fn label_col(label: &str, what: Option<&str>) -> Element {
    let mut col = div()
        .flex_1()
        .flex_col()
        .gap(2)
        .style("min-width", "0px")
        .child(div().font_size(14).text(label.to_string()));
    if let Some(what) = what {
        col = col.child(div().font_size(12).color(palette::MUTED).text(what.to_string()));
    }
    col
}

/// Eval: which agent app reads, how carefully, each reader's own model and
/// effort when they are opened, and what it never does.
fn eval(props: &SheetProps) -> Element {
    let all = entries();
    let row_of = |e: &Entry, named: Option<(&str, &str)>| {
        let (label, what) = named.map_or((e.label.clone(), e.what.clone()), |(l, w)| {
            (word(l).into(), Some(word(w).into()))
        });
        div()
            .self_stretch()
            .flex_col()
            .child(
                line_row(format!("setting {}", e.name), &label, what.as_deref())
                    .child(control(props, e)),
            )
            .children(choices(props, e))
    };
    let mut body = div()
        .self_stretch()
        .flex_col()
        .child(row_of(&all[0], Some(("settings.eval.read_by", "settings.eval.read_by_what"))))
        .child(group(word("settings.eval.care"), None))
        .child(care(props));
    // The work's own app is another for each work: it reads as it starts.
    let one_app = judges_harness(props).is_some();
    if one_app {
        body = body.child(
            line_row("setting Each reader", word("settings.eval.each"), None)
                .on_click(SheetAct::EachReader)
                .style("padding-top", "16px")
                .child(div().font_size(11).color(palette::MUTED).text(if props.each_reader {
                    "▾"
                } else {
                    "▸"
                })),
        );
    }
    if one_app && props.each_reader {
        // Each reader on one row: its model and its effort.
        for (i, (_, name, key)) in ROLES.iter().enumerate() {
            let (model, effort) = (&all[1 + 2 * i], &all[2 + 2 * i]);
            let what = word(&format!("{key}_what")).to_string();
            body = body.child(
                div()
                    .layer(format!("setting {name}"))
                    .self_stretch()
                    .flex_col()
                    .child(
                        line_row(format!("reader {name}"), word(key), Some(&what))
                            .child(
                                div()
                                    .layer(format!("setting {}", model.name))
                                    .child(control(props, model)),
                            )
                            .child(
                                div()
                                    .layer(format!("setting {}", effort.name))
                                    .child(control(props, effort)),
                            ),
                    )
                    .children(choices(props, model))
                    .children(choices(props, effort)),
            );
        }
    }
    body.child(super::ringframe::eval_never(props))
}

/// How carefully Eval reads: Quick, Balanced or Thorough for every reader,
/// or Custom once a reader is set on its own.
fn care(props: &SheetProps) -> Element {
    let on = how_hard_now(props);
    let mut cards = div().layer("setting How hard").self_stretch().flex_row().gap(10);
    let options = [
        ("quick", "desktop.settings.quick", "settings.eval.quick_what"),
        ("balanced", "desktop.settings.balanced", "settings.eval.balanced_what"),
        ("thorough", "desktop.settings.thorough", "settings.eval.thorough_what"),
        ("custom", "desktop.settings.custom", "settings.eval.custom_what"),
    ];
    for (how, name, what) in options.into_iter().filter(|(h, ..)| *h != "custom" || on == "custom")
    {
        let chosen = on == how;
        let mut card = div()
            .layer(if chosen { "how hard on".to_string() } else { format!("how hard {how}") })
            .flex_1()
            .flex_col()
            .gap(3)
            .pad(10, 12)
            .bg(if chosen { palette::SELECTED_BG } else { palette::SURFACE })
            .border(if chosen { palette::BLUE_BORDER } else { palette::LINE })
            .child(
                div()
                    .font_size(14)
                    .font_weight(600)
                    .color(if chosen { palette::BLUE_BORDER } else { palette::TEXT })
                    .text(word(name)),
            )
            .child(div().font_size(11).color(palette::MUTED).text(word(what)));
        if !chosen && how != "custom" {
            card = card.on_click(SheetAct::HowHard(how.to_string()));
        }
        cards = cards.child(card);
    }
    cards
}

/// The choice the three judges' efforts make: `quick`, `balanced`,
/// `thorough`, or `custom`.
fn how_hard_now(props: &SheetProps) -> &'static str {
    let set: Vec<Value> =
        ROLES.iter().map(|(role, _, _)| now(props, &["eval", "debate", role, "effort"])).collect();
    let all = |v: Value| set.iter().all(|x| *x == v);
    if all(Value::Null) || all(json!(weft_core::eval_stages::BALANCED)) {
        "balanced"
    } else if all(json!("low")) {
        "quick"
    } else if all(json!("high")) {
        "thorough"
    } else {
        "custom"
    }
}

/// The harness Eval's judges run in: the debate's, else Eval's.
fn judges_harness<'a>(props: &'a SheetProps) -> Option<&'a weft_core::harness::Harness> {
    let set = now(props, &["eval", "debate", "harness"]);
    let set = if set.is_null() { now(props, &["routing", "eval"]) } else { set };
    let name = set.as_str()?;
    props.harnesses.iter().find(|h| h.name == name)
}

/// What a judge in that harness takes, from its harness file.
fn judge<'a>(props: &'a SheetProps) -> Option<&'a weft_core::harness::Eval> {
    judges_harness(props)?.eval.as_ref()
}

/// What that harness's app says a judge can run on; None until it has said.
fn offers(props: &SheetProps) -> Option<Offers> {
    let harness = judges_harness(props)?;
    let config = props.links().find_map(|c| c.config.as_ref())?;
    Offers::of(config, &harness.name).filter(|o| !o.models.is_empty())
}

/// The efforts of the model a judge is set to, else of the one its app starts
/// on, where the app said them.
fn efforts_said(props: &SheetProps, role: &str) -> Option<Vec<Named>> {
    let offers = offers(props)?;
    let set = now(props, &["eval", "debate", role, "model"]);
    offers.efforts(set.as_str().unwrap_or(&offers.model)).map(<[_]>::to_vec)
}

/// A setting of the machine's, as the daemon last said it.
fn now(props: &SheetProps, key: &[&str]) -> Value {
    let config = props.links().find_map(|c| c.config.as_ref());
    let mut v = config.map_or(&Value::Null, |c| &c["machine"]);
    for k in key {
        v = &v[*k];
    }
    v.clone()
}

/// The reader a setting's key is about: `read` or `question`.
fn key_role<'a>(key: &[&'a str]) -> &'a str {
    key.get(2).copied().unwrap_or_default()
}

/// What a reader of `role` runs on with nothing set: its app's model, where
/// the app said it, and Balanced's effort, unless its app said the model has
/// none such.
fn starts_on(props: &SheetProps, kind: Kind, role: &str) -> Option<Named> {
    let balanced = weft_core::eval_stages::BALANCED;
    let Some(offers) = offers(props) else {
        let effort = Named { id: balanced.into(), name: balanced.into() };
        return (kind == Kind::Effort).then_some(effort);
    };
    if kind == Kind::Model {
        return offers.named().into_iter().find(|m| m.id == offers.model);
    }
    let set = now(props, &["eval", "debate", role, "model"]);
    let model = set.as_str().unwrap_or(&offers.model);
    let named = offers.efforts(model).and_then(|e| e.iter().find(|e| e.id == balanced));
    named.or_else(|| offers.effort_on(model)).cloned()
}

/// What a value of `kind` (at `key`) reads as: a harness by its title, and
/// nothing set by what applies then.
fn shown(props: &SheetProps, kind: Kind, key: &[&str], v: &Value) -> String {
    match (kind, v.as_str()) {
        (Kind::DebateHarness, None) => word("desktop.settings.where_eval_runs").to_string(),
        (Kind::Effort | Kind::Model, None) => starts_on(props, kind, key_role(key))
            .map_or(word("desktop.settings.default").to_string(), |n| n.name),
        (Kind::DebateHarness, Some(h)) => {
            props.harnesses.iter().find(|x| x.name == h).map_or(h.to_string(), |x| x.title.clone())
        }
        (Kind::Model, Some(id)) => {
            let models = offers(props).map(|o| o.named()).unwrap_or_default();
            models.into_iter().find(|m| m.id == id).map_or(id.to_string(), |m| m.name)
        }
        (Kind::Effort, Some(s)) => s.to_string(),
    }
}

/// A setting's control: what it says now; a choice opens its list, a model
/// its field.
fn control(props: &SheetProps, e: &Entry) -> Element {
    let key: Vec<String> = e.key.iter().map(|k| k.to_string()).collect();
    let v = match e.kind {
        Kind::DebateHarness => judges_harness(props).map_or(Value::Null, |h| json!(h.name)),
        _ => now(props, e.key),
    };
    let editing = props.setting_editing.is_some_and(|k| *k == key);
    let boxed = div()
        .layer("setting value")
        .w(if e.kind == Kind::Effort { 160 } else { 190 })
        .pad(6, 10)
        .bg(palette::SURFACE_ALT)
        .border(palette::LINE)
        .font_size(13)
        .style("white-space", "nowrap")
        .style("overflow", "hidden")
        .style("text-overflow", "ellipsis");
    let judge = judge(props);
    let said = offers(props).is_some();
    let typed = !said && judge.is_none_or(|j| j.model_typed);
    if e.kind == Kind::Model && !typed && !said && judge.is_some_and(|j| j.models.is_empty()) {
        // A judge here always runs on the session's model.
        return boxed.color(palette::DIM).text(shown(props, e.kind, e.key, &v));
    }
    if e.kind == Kind::Model && typed {
        if editing {
            return boxed.child(
                input_el(Focus::Setting).text(props.setting_text.to_string()).font_size(13),
            );
        }
        let colour = if v.is_null() { palette::DIM } else { palette::TEXT };
        return boxed
            .on_click(SheetAct::EditSetting(key))
            .color(colour)
            .text(shown(props, e.kind, e.key, &v));
    }
    boxed
        .on_click(SheetAct::OpenChoice(key))
        .color(palette::TEXT)
        .text(format!("{} ▾", shown(props, e.kind, e.key, &v)))
}

/// A setting's choices, when they are open: each sets it.
fn choices(props: &SheetProps, e: &Entry) -> Option<Element> {
    let dotted = e.key.join(".");
    if props.choice != Some(dotted.as_str()) {
        return None;
    }
    let judge = judge(props);
    let none = shown(props, e.kind, e.key, &Value::Null);
    let mut options: Vec<(String, Option<Value>)> = vec![(none, None)];
    // Named already: what applies with nothing set.
    let starts = match e.kind {
        Kind::DebateHarness => None,
        _ => starts_on(props, e.kind, key_role(e.key)),
    };
    let other = |id: &str| starts.as_ref().is_none_or(|s| s.id != id);
    match e.kind {
        Kind::DebateHarness => {
            options.extend(props.harnesses.iter().map(|h| (h.title.clone(), Some(json!(h.name)))))
        }
        Kind::Effort => {
            let common = ["low", "medium", "high", "xhigh"].map(String::from);
            let efforts = judge.map_or(&common[..], |j| &j.efforts[..]);
            match efforts_said(props, key_role(e.key)) {
                Some(said) => {
                    let said = said.into_iter().filter(|n| other(&n.id));
                    options.extend(said.map(|n| (n.name, Some(json!(n.id)))))
                }
                None => options.extend(efforts.iter().map(|x| (x.clone(), Some(json!(x))))),
            }
        }
        Kind::Model => {
            let models = judge.map(|j| &j.models[..]).unwrap_or_default();
            match offers(props) {
                Some(said) => {
                    let said = said.models.into_iter().filter(|m| other(&m.id));
                    options.extend(said.map(|m| (m.name, Some(json!(m.id)))))
                }
                None => options.extend(models.iter().map(|x| (x.clone(), Some(json!(x))))),
            }
        }
    }
    let key: Vec<String> = e.key.iter().map(|k| k.to_string()).collect();
    let mut list = div()
        .layer(format!("choices {dotted}"))
        .self_stretch()
        .flex_col()
        .bg(palette::SURFACE_ALT)
        .border_top(palette::LINE);
    for (title, value) in options {
        list = list.child(
            div()
                .layer(format!("choice {title}"))
                .on_click(SheetAct::Choose { key: key.clone(), value })
                .self_stretch()
                .pad(8, 32)
                .font_size(13)
                .text(title),
        );
    }
    Some(list)
}
