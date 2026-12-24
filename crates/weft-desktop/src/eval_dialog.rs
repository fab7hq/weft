//! Eval's dialog, docked at the window's foot: what would be read, against
//! what, and what can't be checked; who reads it, on which model. Proceed
//! starts it, and nothing else does.

use std::path::PathBuf;

use serde_json::Value;
use weft_core::session::Named;
use weft_core::words::{fill, word};

use crate::action::{BarAct, SheetAct};
use crate::daemon::{ProjectClient, Then};
use crate::gpui::{Element, div, edge_bar, palette, span};
use crate::ui::{PickRow, Size, Tone, button, pick_list};

/// An Eval the person is about to start.
#[derive(Debug, Clone, PartialEq)]
pub struct EvalAsk {
    pub project: PathBuf,
    /// `session:<id>` or `item:<id>`.
    pub unit: String,
    /// Names this one request: asked twice, it opens one Eval.
    pub request: String,
    /// What it would read, as weftd read it just now, or why it could not.
    pub reads: Option<Result<Value, String>>,
    /// What the person picked here; none of it is kept.
    pub harness: Option<String>,
    pub model: Option<String>,
    pub effort: Option<String>,
}

impl EvalAsk {
    /// What it would read, once that is known and there is some.
    fn review(&self) -> Option<&Value> {
        let read = self.reads.as_ref()?.as_ref().ok()?;
        Some(&read["review"]).filter(|r| r.is_object())
    }

    /// Whether Proceed may open it: it was read, and there are files in it.
    pub fn ready(&self) -> bool {
        self.review().is_some_and(|r| r["to_read"]["files"].as_u64().unwrap_or(0) > 0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EvalMenu {
    Readers,
    Models,
    Efforts,
}

/// Who would read it, as shown and as sent.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Reader {
    pub harness: String,
    pub title: String,
    pub model: Option<Named>,
    pub effort: Option<Named>,
    /// The lists its own app gave, where a session of it has said them.
    pub models: Vec<Named>,
    pub efforts: Vec<Named>,
    /// Settings say what it runs on: nothing is sent unless it is picked.
    pub set: bool,
}

/// A harness that could read it.
#[derive(Debug, Clone, PartialEq)]
pub struct Choice {
    pub harness: String,
    pub title: String,
    pub ready: bool,
    /// The one whose work it is.
    pub own: bool,
}

pub struct Props<'a> {
    pub ask: &'a EvalAsk,
    /// Its list that is open.
    pub menu: Option<EvalMenu>,
    pub client: &'a ProjectClient,
    /// What its project is called, and its agent.
    pub project: &'a str,
    pub agent: &'a str,
    pub reader: Reader,
    pub choices: Vec<Choice>,
    pub now: i64,
    pub zone: i64,
}

fn n(key: &str, n: u64) -> String {
    let key = if n == 1 { format!("{key}_one") } else { key.to_string() };
    fill(&key, &[("n", &n.to_string())])
}

fn strings(v: &Value) -> Vec<String> {
    let all = v.as_array().into_iter().flatten();
    all.filter_map(|s| s.as_str().map(String::from)).collect()
}

/// One row: its name, then what stands out and the rest of its sentence.
pub(crate) fn row(name: &str, strong: Element, rest: String) -> Element {
    div()
        .layer(format!("eval {name}"))
        .self_stretch()
        .flex_row()
        .items_baseline()
        .gap(12)
        .font_size(13)
        .child(div().w(80).shrink_0().color(palette::MUTED).text(word(name)))
        .child(
            div()
                .flex_1()
                .flex_row()
                .items_baseline()
                .gap(4)
                .style("min-width", "0")
                .style("flex-wrap", "wrap")
                .child(strong)
                .children((!rest.is_empty()).then(|| span(rest).color(palette::MUTED))),
        )
}

/// What it would read, against what, and what can't be checked.
fn rows(p: &Props, read: &Value) -> Vec<Element> {
    let review = &read["review"];
    let count = |v: &Value| v.as_u64().unwrap_or(0);
    let cutoff = review["cutoff"].as_str().and_then(weft_core::turns::millis);
    let at = cutoff.map(|t| weft_core::sessions::when(t, p.now, p.zone)).unwrap_or_default();
    let since = match (review["start"]["from"].as_str(), p.ask.unit.starts_with("item:")) {
        (Some("eval"), _) => "dialog.eval.since_eval",
        (_, true) => "dialog.eval.since_item",
        _ => "dialog.eval.since_began",
    };
    let files = weft_core::eval_page::files(count(&review["to_read"]["files"]) as usize);
    let mut out =
        vec![row("dialog.eval.reads", span(files).font_mono(), fill(since, &[("at", &at)]))];
    let skip = serde_json::from_value(review["skip"].clone()).unwrap_or_default();
    out.extend(crate::skip_view::offered(&p.ask.project, &p.ask.unit, p.client, skip));
    let (messages, decisions) = (count(&review["messages"]), count(&review["decisions"]));
    let said = match messages {
        0 => word("dialog.eval.no_messages").to_string(),
        _ => n("dialog.eval.messages", messages),
    };
    let earlier = (decisions > 0).then(|| {
        let key =
            if decisions == 1 { "dialog.eval.decisions_one" } else { "dialog.eval.decisions" };
        fill(key, &[("n", &decisions.to_string()), ("project", p.project)])
    });
    out.push(row("dialog.eval.against", span(said), earlier.unwrap_or_default()));
    let nobody: Vec<String> = strings(&review["unattributed"]);
    let mut cant: Vec<(String, String)> =
        strings(&review["gaps"]).into_iter().map(|g| (g, String::new())).collect();
    if !nobody.is_empty() {
        cant.push((nobody.join(", "), word("dialog.eval.nobody").into()));
    }
    let many = cant.len();
    for (i, (what, why)) in cant.into_iter().enumerate() {
        let row = row("dialog.eval.cant", span(what), why);
        out.push(if i == 0 { row } else { row.layer(format!("eval cant {} of {many}", i + 1)) });
    }
    out
}

/// `Read by`, the harness, its model and its effort, each with its list.
fn read_by(p: &Props) -> Element {
    let r = &p.reader;
    let menu = p.menu;
    let open = |m: EvalMenu| BarAct::EvalMenu(m);
    let harness = div()
        .layer("eval reader")
        .role("button")
        .on_click(open(EvalMenu::Readers))
        .h(34)
        .flex_row()
        .items_center()
        .gap(8)
        .pad(0, 14)
        .border(if menu == Some(EvalMenu::Readers) { palette::BLUE_BORDER } else { palette::LINE })
        .panel_corners()
        .bg(palette::SURFACE)
        .font_size(13)
        .font_weight(600)
        .child(span(r.title.clone()))
        .child(span("▾").font_size(10).color(palette::DIM));
    let pick = |layer: &'static str, named: &Named, m: EvalMenu, some: bool| -> Element {
        let el = div().layer(layer).pad(8, 8).font_size(13).text(named.name.clone());
        if some { el.role("button").on_click(open(m)) } else { el }
    };
    let model =
        r.model.as_ref().map(|m| pick("eval model", m, EvalMenu::Models, !r.models.is_empty()));
    let default = Named { id: String::new(), name: word("desktop.settings.default").into() };
    let effort = (!r.efforts.is_empty()).then(|| {
        let effort = r.effort.as_ref().unwrap_or(&default);
        pick("eval effort", effort, EvalMenu::Efforts, true).color(palette::MUTED)
    });
    let list = menu.map(|m| {
        let named = |all: &[Named], now: &Option<Named>, act: fn(String) -> BarAct| {
            all.iter()
                .map(|n| PickRow {
                    name: n.name.clone(),
                    note: String::new(),
                    picked: now.as_ref().is_some_and(|m| m.id == n.id),
                    act: Some(act(n.id.clone()).into()),
                })
                .collect::<Vec<_>>()
        };
        let rows = match m {
            EvalMenu::Readers => p
                .choices
                .iter()
                .map(|c| PickRow {
                    name: c.title.clone(),
                    note: if !c.ready {
                        word("dialog.eval.not_ready").into()
                    } else if c.own {
                        word("dialog.eval.own").into()
                    } else {
                        String::new()
                    },
                    picked: c.harness == r.harness,
                    act: c.ready.then(|| BarAct::EvalReader(c.harness.clone()).into()),
                })
                .collect(),
            EvalMenu::Models => named(&r.models, &r.model, BarAct::EvalModel),
            EvalMenu::Efforts => named(&r.efforts, &r.effort, BarAct::EvalEffort),
        };
        div()
            .style("position", "absolute")
            .style("bottom", "100%")
            .style("right", "28px")
            .style("padding-bottom", "8px")
            .child(pick_list(None, 280, rows))
    });
    div()
        .layer("eval read by")
        .style("position", "relative")
        .shrink_0()
        .flex_row()
        .items_center()
        .gap(6)
        .child(span(word("dialog.eval.read_by")).font_size(13).color(palette::MUTED))
        .child(div().w(8))
        .child(harness)
        .children(model)
        .children(effort)
        .children(list)
}

pub fn render(p: &Props) -> Element {
    let item = p.ask.unit.starts_with("item:");
    let title = word(if item { "dialog.eval.title" } else { "dialog.eval.title_session" });
    let read = p.ask.reads.as_ref();
    let scope = p.ask.review().map(|r| {
        let at = r["cutoff"].as_str().and_then(weft_core::turns::millis);
        let at = at.map(|t| weft_core::sessions::when(t, p.now, p.zone)).unwrap_or_default();
        let files = r["to_read"]["files"].as_u64().unwrap_or(0) as usize;
        let work = fill("eval.scope", &[("agent", p.agent), ("at", &at)]);
        format!("{work} · {}", weft_core::eval_page::files(files))
    });
    let body = match read {
        None => vec![crate::waiting::busy_line(word("wait.opening_eval_line"), palette::MUTED)],
        Some(Err(why)) => {
            let then = Then::Review { unit: p.ask.unit.clone() };
            let again = SheetAct::TryAgain { project: p.ask.project.clone(), then };
            vec![crate::waiting::failed(crate::waiting::could_not_read(why), Some(again.into()))]
        }
        Some(Ok(r)) if !r["review"].is_object() => {
            vec![span(word("evline.nothing")).font_size(13).color(palette::MUTED)]
        }
        Some(Ok(r)) => rows(p, r),
    };
    let act = BarAct::EvalProceed;
    let mut go = button("btn Proceed", word("act.proceed"), act, Tone::Primary, Size::Sheet);
    if !p.ask.ready() {
        go = go.style("opacity", "0.45");
        go.action = None;
    }
    div()
        .layer("Eval dialog")
        .self_stretch()
        .shrink_0()
        .flex_col()
        .gap(8)
        .style("position", "relative")
        .style("padding", "12px 20px 10px")
        .bg(palette::SURFACE_ALT)
        // A border would be drawn over the list that opens from here.
        .child(edge_bar("top", 2, palette::BLUE_BORDER))
        .child(
            div()
                .self_stretch()
                .flex_row()
                .items_center()
                .gap(8)
                .child(div().shrink_0().font_weight(600).font_size(15).text(title))
                .child(
                    div()
                        .layer("eval scope")
                        .flex_1()
                        .style("min-width", "0")
                        .style("white-space", "nowrap")
                        .style("overflow", "hidden")
                        .style("text-overflow", "ellipsis")
                        .font_size(13)
                        .color(palette::MUTED)
                        .text(scope.unwrap_or_default()),
                )
                .child(read_by(p)),
        )
        .child(
            div()
                .layer("eval reads")
                .self_stretch()
                .flex_col()
                .gap(8)
                .style("max-height", "240px")
                .style("overflow-y", "auto")
                .children(body),
        )
        .child(
            div()
                .self_stretch()
                .flex_row()
                .justify_end()
                .gap(10)
                .style("padding-bottom", "4px")
                .child(button(
                    "btn Close",
                    word("act.close"),
                    BarAct::Cancel,
                    Tone::Plain,
                    Size::Sheet,
                ))
                .child(go),
        )
}
