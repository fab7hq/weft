//! An Eval's page: what it read and how that work stands, its items in a
//! list on the left, the one picked in plain prose on the right, and under
//! them its session's own foot.

use std::path::Path;

use weft_core::eval_page::Head;
use weft_core::eval_view::{self, EvalView, Item, Kind, Light, Progress};
use weft_core::words::{fill, word};
use weft_core::work::Eval;

use super::SheetProps;
use crate::action::{SheetAct, TreeAct};
use crate::daemon::{PaneView, Then};
use crate::gpui::{Element, div, edge_bar, palette, rich, span, svg_el};
use crate::ui::{Size, Tone, button, note, row_list};

/// Asks in a box, each opening its Details.
pub(super) fn ask_rows(project: &Path, asks: &[weft_core::tree::Ask]) -> Element {
    row_list(
        asks.iter()
            .map(|a| {
                crate::ui::list_row()
                    .on_click(TreeAct::SelectAsk {
                        project: project.to_path_buf(),
                        unit: a.unit.clone(),
                    })
                    .child(div().flex_1().font_size(13).text(a.title.clone()))
                    .child(div().font_size(12).color(palette::MUTED).text(a.harness.clone()))
                    .child(div().font_size(12).color(palette::DIM).text("›"))
            })
            .collect(),
    )
}

/// An item's colour, on its shape and its dots only.
fn colour(kind: Kind) -> &'static str {
    match kind {
        Kind::Before => palette::TEAL,
        Kind::Look => palette::AMBER_BORDER,
        Kind::Unsettled => palette::BLUE_BORDER,
        Kind::Unchecked => palette::TEXT,
        Kind::Settled => palette::MUTED,
    }
}

/// How sure, one dot per reading, filled when it agrees.
fn dots(item: &Item) -> Element {
    let c = colour(item.kind);
    div().layer("dots").flex_row().gap(4).shrink_0().children(item.dots.iter().map(|on| {
        let dot = div().w(7).h(7).style("border-radius", "4px").border(c);
        if *on { dot.layer("dot on").bg(c) } else { dot.layer("dot") }
    }))
}

/// Its shape, in its colour.
fn mark(kind: Kind) -> Element {
    div()
        .layer("mark")
        .w(14)
        .shrink_0()
        .style("text-align", "center")
        .color(colour(kind))
        .text(kind.mark())
}

// ---- the Eval view ----------------------------------------------------------------

/// A section's name over its items.
fn section(text: &str) -> Element {
    div().color(palette::MUTED).style("padding", "8px 20px").text(text.to_string())
}

/// One line of the list: its shape, its text, and its dots or "reading again".
fn list_row(it: &Item, picked: bool) -> Element {
    let text = div()
        .flex_1()
        .style("min-width", "0")
        .style("white-space", "nowrap")
        .style("overflow", "hidden")
        .style("text-overflow", "ellipsis")
        .text(it.text.clone());
    let text = if picked {
        text.color(palette::TEXT).font_weight(600)
    } else {
        text.color(palette::MUTED)
    };
    let mut row = div()
        .layer(format!("eval item {}", it.key))
        .on_click(SheetAct::EvalOpen(it.key.clone()))
        .self_stretch()
        .flex_row()
        .gap(10)
        .items_center()
        .h(44)
        .style("position", "relative")
        .style("padding", "0 20px 0 17px")
        .child(mark(it.kind))
        .child(text);
    if picked {
        row = row
            .layer(format!("eval item {} picked", it.key))
            .bg(palette::SELECTED_BG)
            .child(edge_bar("left", 3, palette::BLUE_BORDER).layer("picked bar"));
    }
    if it.again {
        row = row.child(div().shrink_0().color(palette::DIM).text(word("eval_view.reading_again")));
    } else if !it.dots.is_empty() {
        row = row.child(dots(it));
    }
    row
}

/// The list: "To look at", "Not checked" and "Settled", a line between.
fn list_pane(v: &EvalView, crumb: &str, e: Option<&Eval>, picked: Option<&str>) -> Element {
    let n = e.map(|e| e.n);
    let mut pane = div()
        .layer("eval items")
        .w(340)
        .shrink_0()
        .flex_col()
        .border_right(palette::LINE)
        .style("padding-top", "20px")
        .style("overflow-y", "auto")
        .child(
            div()
                .self_stretch()
                .flex_row()
                .items_center()
                .style("padding", "0 20px 12px 20px")
                // The work's title is the agent's words: it ends in an ellipsis before Eval n.
                .child(
                    div()
                        .layer("eval crumb")
                        .on_click(SheetAct::Back)
                        .flex_1()
                        .style("min-width", "0")
                        .style("white-space", "nowrap")
                        .style("overflow", "hidden")
                        .style("text-overflow", "ellipsis")
                        .color(palette::BLUE_BORDER)
                        .text(format!("‹ {crumb}")),
                )
                .children(n.map(|_| div().w(12).shrink_0()))
                .children(n.map(|n| {
                    div()
                        .shrink_0()
                        .color(palette::DIM)
                        .text(fill("tree.eval", &[("n", &n.to_string())]))
                })),
        );
    let of = |f: fn(Kind) -> bool| v.items.iter().filter(|i| f(i.kind)).collect::<Vec<_>>();
    let look = of(Kind::to_look_at);
    if !look.is_empty() || v.waiting {
        pane = pane.child(section(word("eval_view.to_look_at")));
        for it in &look {
            pane = pane.child(list_row(it, picked == Some(it.key.as_str())));
        }
    }
    if v.waiting {
        pane = pane.child(
            div()
                .color(palette::DIM)
                .style("padding", "12px 20px")
                .text(word("eval_view.rest_later")),
        );
    }
    let parts = [
        ("eval_view.not_checked", of(|k| k == Kind::Unchecked)),
        ("eval_view.settled", of(|k| k == Kind::Settled)),
    ];
    let mut first = look.is_empty();
    for (name, items) in parts.iter().filter(|(_, items)| !items.is_empty()) {
        if !first {
            pane = pane.child(
                div()
                    .self_stretch()
                    .style("padding", "12px 20px")
                    .child(div().layer("divider").self_stretch().h(1).bg(palette::LINE)),
            );
        }
        first = false;
        pane = pane.child(section(word(name)));
        for it in items {
            pane = pane.child(list_row(it, picked == Some(it.key.as_str())));
        }
    }
    let not_read = e.and_then(|e| crate::skip_view::not_read(&e.not_read));
    pane.children(not_read.map(|n| n.style("padding", "16px 20px")))
}

/// The picked item, in plain prose.
fn detail_pane(project: &Path, it: &Item, reads_open: bool, quotes: bool) -> Element {
    let c = colour(it.kind);
    let mut pane = div()
        .layer("eval detail")
        .flex_1()
        .style("min-width", "0")
        .flex_col()
        .gap(14)
        .style("padding", "48px 48px 24px 48px")
        .style("overflow-y", "auto")
        .child(div().layer("detail head").color(c).font_weight(600).text(format!(
            "{} {}",
            it.kind.mark(),
            it.head
        )))
        .child(
            div()
                .layer("detail big")
                .self_stretch()
                .font_size(20)
                .font_weight(600)
                .style("line-height", "29px")
                .text(it.big.clone()),
        );
    if !it.gone.is_empty() {
        pane = pane.child(removed(&it.gone));
    }
    for w in &it.why {
        pane = pane.child(note(w.clone(), palette::MUTED).font_size(14));
    }
    // The rule of the project it goes against, or that explained it before.
    if let Some(rule) = &it.rule {
        pane = pane.child(crate::ui::rule_block(&rule.label, &rule.quote));
    }
    if !it.sure.is_empty() {
        pane = pane.child(
            div()
                .layer("how sure")
                .flex_row()
                .gap(8)
                .items_center()
                .child(dots(it))
                .child(span(it.sure.clone()).color(palette::DIM)),
        );
    }
    pane = pane.children(it.said.as_deref().map(agent_said));
    if let Some(check) = &it.check {
        pane = pane.child(note(check.clone(), palette::MUTED).font_size(14));
    }
    pane = pane.child(detail_links(project, it, reads_open, quotes));
    if reads_open {
        pane = pane.child(reads_of(it));
    }
    pane
}

/// The agent's own words on it, in quotes.
fn agent_said(q: &str) -> Element {
    let said = fill("eval_view.agent_said", &[("quote", q)]);
    let n = said.len();
    let italic =
        crate::gpui::Run { italic: true, color: Some(palette::MUTED), ..Default::default() };
    div().layer("agent said").self_stretch().child(rich(said, vec![(0..n, italic)]))
}

/// What the item leads to: its words quoted, the lines it is about, and what
/// each reading said.
fn detail_links(project: &Path, it: &Item, reads_open: bool, quotes: bool) -> Element {
    let mut links = div().flex_row().gap(24).font_size(13).style("line-height", "18px");
    if quotes {
        let quote = SheetAct::Quote { project: project.to_path_buf(), words: it.big.clone() };
        links = links.child(
            div()
                .layer("link quote")
                .on_click(quote)
                .color(palette::BLUE_BORDER)
                .text(word("eval.quote")),
        );
    }
    if !it.windows.is_empty() {
        links = links.child(
            div()
                .layer("link lines")
                .on_click(SheetAct::EvalOpen("lines".into()))
                .color(palette::BLUE_BORDER)
                .text(format!("{} ›", word("eval_view.lines"))),
        );
    }
    if !it.reads.is_empty() {
        let arrow = if reads_open { "⌄" } else { "›" };
        links = links.child(
            div()
                .layer("link reads")
                .on_click(if reads_open {
                    SheetAct::Back
                } else {
                    SheetAct::EvalOpen("reads".into())
                })
                .color(palette::BLUE_BORDER)
                .text(format!("{} {arrow}", word("eval_view.reads"))),
        );
    }
    links
}

/// What each reading said of the item.
fn reads_of(it: &Item) -> Element {
    let mut reads = div().layer("reads").self_stretch().flex_col();
    for r in &it.reads {
        let who = format!("{} · ", r.who);
        let n = who.len();
        let faint = crate::gpui::Run { color: Some(palette::DIM), ..Default::default() };
        reads = reads.child(
            div()
                .self_stretch()
                .pad(10, 0)
                .border_top(palette::LINE)
                .child(rich(format!("{who}{}", r.said), vec![(0..n, faint)])),
        );
    }
    reads
}

/// The checks a change took out, as its lines.
fn removed(lines: &[String]) -> Element {
    div()
        .layer("removed")
        .self_stretch()
        .shrink_0()
        .style("padding", "12px 14px")
        .bg(palette::TERMINAL_BG)
        .style("border-radius", "4px")
        .font_mono()
        .style("line-height", "22px")
        .style("white-space", "pre")
        .style("overflow-x", "auto")
        .color(palette::MUTED)
        .text(lines.iter().map(|l| format!("- {l}")).collect::<Vec<_>>().join("\n"))
}

/// It ended with nothing read: why, in the place of what it found.
fn failed_pane(failed: &eval_view::Failed) -> Element {
    let big = div()
        .layer("detail big")
        .self_stretch()
        .font_size(20)
        .font_weight(600)
        .style("line-height", "29px")
        .text(word("eval_view.failed"));
    div()
        .layer("eval detail")
        .flex_1()
        .style("min-width", "0")
        .flex_col()
        .gap(14)
        .style("padding", "48px 48px 24px 48px")
        .style("overflow-y", "auto")
        .child(
            div()
                .layer("detail head")
                .color(palette::RED)
                .font_weight(600)
                .text(format!("■ {}", word("eval_view.kind.failed"))),
        )
        .child(big)
        .children(failed.said.iter().map(|l| note(l.clone(), palette::MUTED).font_size(14)))
}

/// One change's lines as read through the daemon: its text, still coming,
/// or why it could not be read.
enum Lines {
    Read(String),
    Coming,
    Failed(String),
    Unread,
}

/// The lines that show an item, the ones a reading quoted brighter.
fn lines_pane(
    project: &Path,
    eval: &str,
    v: &EvalView,
    it: &Item,
    texts: &dyn Fn(&str) -> Lines,
) -> Element {
    let mut pane = div()
        .layer("eval lines")
        .flex_1()
        .style("min-width", "0")
        .flex_col()
        .gap(14)
        .style("padding", "48px 48px 24px 48px")
        .style("overflow-y", "auto")
        .child(div().color(colour(it.kind)).font_weight(600).text(format!(
            "{} {}",
            it.kind.mark(),
            fill("eval_view.lines_of", &[("kind", it.kind.words())])
        )))
        .child(
            div()
                .layer("lines back")
                .on_click(SheetAct::Back)
                .color(palette::BLUE_BORDER)
                .text(format!("‹ {}", it.text)),
        );
    for id in &it.windows {
        let w = v.window(id);
        let mut code = div()
            .layer(format!("lines {id}"))
            .self_stretch()
            .flex_col()
            .style("padding", "12px 14px")
            .bg(palette::TERMINAL_BG)
            .style("border-radius", "4px")
            .font_mono()
            .style("line-height", "22px")
            .style("white-space", "pre")
            .style("overflow", "hidden")
            .child(div().color(palette::DIM).text(w.map_or(id.clone(), |w| w.path.clone())));
        match texts(id) {
            Lines::Unread => {
                code = code.child(div().color(palette::MUTED).text(word("desktop.eval.no_lines")))
            }
            Lines::Coming => code = code.child(crate::waiting::loading(&[420, 520, 300])),
            Lines::Failed(why) => {
                let then = Then::Window { eval: eval.to_string(), window: id.clone() };
                let again = SheetAct::TryAgain { project: project.to_path_buf(), then };
                code = code.child(crate::waiting::failed(
                    crate::waiting::could_not_read(&why),
                    Some(again.into()),
                ))
            }
            Lines::Read(t) => {
                let quotes = w.map_or(&[][..], |w| &w.quotes);
                for l in eval_view::numbered(&t, quotes) {
                    let n = l.n.map_or_else(String::new, |n| n.to_string());
                    let text = span(l.text.clone());
                    let text = if l.lit {
                        text.color(palette::TEXT).font_weight(600)
                    } else {
                        text.color(palette::MUTED)
                    };
                    code = code.child(
                        div()
                            .layer(if l.lit { "line lit" } else { "line" })
                            .flex_row()
                            .child(span(n).w(32).shrink_0().color(palette::DIM))
                            .child(text),
                    );
                }
            }
        }
        pane = pane.child(code);
    }
    pane.child(div().color(palette::DIM).text(word("eval_view.quoted")))
}

/// One arc of the ring, as SVG: the `i`th of three.
fn arc_svg(i: usize, colour: &str) -> String {
    format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="150" height="150" viewBox="0 0 150 150"><g transform="rotate(-87 75 75)"><circle cx="75" cy="75" r="64" fill="none" stroke="{colour}" stroke-width="8" stroke-dasharray="122 280" stroke-dashoffset="{offset}"/></g></svg>"#,
        offset = -(134 * i as i64),
    )
}

/// The record's steps, as the steps of a wait show: ✓ done and muted, the
/// one under way with its dot, those to come faint.
fn lit_steps(steps: &[weft_core::eval_view::Lit]) -> Element {
    let rows = steps.iter().map(|s| {
        let (layer, mark, colour) = match s.light {
            Light::Done => {
                ("step done", div().font_mono().color(palette::TEAL).text("✓"), palette::MUTED)
            }
            Light::Now => ("step now", crate::waiting::dot(), palette::TEXT),
            Light::Next => {
                ("step next", div().font_mono().color(palette::DIM).text("○"), palette::DIM)
            }
        };
        div()
            .layer(layer)
            .self_stretch()
            .flex_row()
            .gap(10)
            .items_center()
            .child(div().w(14).shrink_0().flex_row().justify_center().child(mark))
            .child(div().layer("step said").color(colour).text(s.name.clone()))
    });
    div().layer("steps").self_stretch().flex_col().gap(10).children(rows)
}

/// While it runs: one ring with an arc per reading, the one under way
/// breathing, and its steps: as the machine says them, with their times
/// and how many reads are in, else as the record has them.
fn progress_pane(
    project: &Path,
    p: &Progress,
    judges: &[&PaneView],
    job: Option<&crate::waiting::Progress>,
) -> Element {
    let now = std::time::Instant::now();
    let mut ring =
        div().layer("progress ring").style("position", "relative").w(150).h(150).shrink_0();
    for (i, a) in p.arcs.iter().enumerate() {
        let c = if *a == Light::Next { palette::LINE } else { palette::BLUE_BORDER };
        let mut arc = div()
            .layer(match a {
                Light::Done => format!("arc {i} done"),
                Light::Now => format!("arc {i} now"),
                Light::Next => format!("arc {i} next"),
            })
            .style("position", "absolute")
            .style("top", "0")
            .style("left", "0")
            .child(svg_el(arc_svg(i, c)).w(150).h(150));
        if *a == Light::Now {
            arc = arc.style("animation", "pulse");
        }
        ring = ring.child(arc);
    }
    ring = ring.child(
        div()
            .layer("ring label")
            .style("position", "absolute")
            .style("top", "0")
            .style("left", "0")
            .w(150)
            .h(150)
            .flex_col()
            .items_center()
            .justify_center()
            .child(div().font_size(20).font_weight(600).text(p.label.clone()))
            .child(div().color(palette::DIM).text(p.note.clone())),
    );
    let steps = match job.filter(|j| !j.job.steps.is_empty()) {
        Some(j) => crate::waiting::steps(j, now, true).font_size(14).gap(7),
        None => lit_steps(&p.steps),
    };
    let steps =
        div().flex_1().style("min-width", "0").style("max-width", "520px").flex_col().child(steps);
    let mut more =
        div().flex_col().gap(10).style("padding-top", "14px").style("padding-left", "24px");
    for j in judges {
        // How long the readers have read, once the machine says.
        let said = match job {
            Some(p) => format!(
                "{} · {} · {}",
                fill("wait.reading", &[("harness", &j.harness)]),
                crate::waiting::elapsed(p.since, now),
                word("eval_view.watch")
            ),
            None => format!(
                "{} · {}",
                fill("eval_view.is_reading", &[("harness", &j.harness)]),
                word("eval_view.watch")
            ),
        };
        more = more.child(
            div()
                .layer(format!("judge {}", j.id))
                .on_click(SheetAct::WatchJudge { project: project.to_path_buf(), pane: j.id })
                .color(palette::DIM)
                .text(said),
        );
    }
    div()
        .layer("eval progress")
        .flex_1()
        .style("min-width", "0")
        .flex_row()
        .gap(40)
        .items_start()
        .style("padding", "56px 48px 24px 48px")
        .child(ring)
        .child(steps.child(more))
}

/// An Eval opening: the page it will be, with nothing found yet and the steps
/// the machine says, until it has an id.
pub(super) fn render_opening(
    props: &SheetProps,
    project: &Path,
    unit: &str,
    title: &str,
) -> Element {
    let opens = |j: &weft_proto::Job| j.kind == "eval_open" && j.on.work.as_deref() == Some(unit);
    let job = props.client(project).and_then(|c| c.job(opens));
    let line = word("wait.opening_eval_line").to_string();
    let p = Progress {
        arcs: vec![Light::Now, Light::Next, Light::Next],
        label: word("eval_view.opening").to_string(),
        steps: vec![weft_core::eval_view::Lit {
            name: line,
            light: Light::Now,
            key: String::new(),
        }],
        note: String::new(),
        reads: (0, 0),
    };
    let head = Head {
        eval: word("eval_view.opening").to_string(),
        reading: true,
        seal: word("eval.no_seal").to_string(),
        ..Head::default()
    };
    let list = EvalView { waiting: true, ..EvalView::default() };
    let panes = div()
        .self_stretch()
        .flex_1()
        .style("min-height", "0")
        .flex_row()
        .child(list_pane(&list, title, None, None))
        .child(progress_pane(project, &p, &[], job));
    div()
        .layer("sheet EvalOpening")
        .flex_1()
        .self_stretch()
        .flex_col()
        .child(page_head(project, "", Some(title.to_string()), &head))
        .child(panes.font_size(14).style("line-height", "21px"))
        .children(props.foot.clone())
}

pub(super) fn render_view(
    props: &SheetProps,
    project: &Path,
    eval_id: &str,
    at: &[String],
) -> Element {
    let client = props.client(project);
    let view: Option<EvalView> = client
        .and_then(|c| c.read.get(&Then::EvalView { eval: eval_id.to_string() }))
        .and_then(|v| serde_json::from_value(v.clone()).ok());
    let eval = client.and_then(|c| c.work.record.evals.iter().find(|e| e.id == eval_id));
    let crumb = view
        .as_ref()
        .map(|v| v.title.clone())
        .filter(|t| !t.is_empty())
        .unwrap_or_else(|| props.back.unwrap_or(word("web.detail.title")).to_string());
    let runs = view.as_ref().is_some_and(|v| v.running().is_some());
    let panes = match &view {
        None => {
            // Not read, it has no record to show; else it is still to come.
            let judged = client.is_some_and(|c| {
                c.work.record.evals.iter().any(|e| e.id == eval_id && e.completed())
            });
            let said = if judged { "desktop.eval.no_record" } else { "desktop.eval.not_judged" };
            // Still being read: lines that breathe; not read: why, and Try again.
            let then = Then::EvalView { eval: eval_id.to_string() };
            let shown = match client {
                Some(c) if c.owes(&then) => crate::waiting::loading(&[520, 600, 360, 460]),
                Some(c) if c.refused.contains_key(&then) => {
                    let why = c.refused.get(&then).cloned().unwrap_or_default();
                    let again = SheetAct::TryAgain { project: project.to_path_buf(), then };
                    crate::waiting::failed(crate::waiting::could_not_read(&why), Some(again.into()))
                }
                _ => note(word(said), palette::MUTED),
            };
            div().self_stretch().flex_1().flex_col().style("padding", "20px").gap(12).children([
                div()
                    .layer("eval crumb")
                    .on_click(SheetAct::Back)
                    .color(palette::BLUE_BORDER)
                    .text(format!("‹ {crumb}")),
                shown,
            ])
        }
        Some(v) => {
            // The item picked, else the first one; none while it runs and
            // nothing is picked, so its progress shows.
            let picked = at
                .first()
                .and_then(|k| v.item(k))
                .or_else(|| if runs { None } else { v.items.first() });
            let right = match (picked, at.get(1).map(String::as_str)) {
                (Some(it), Some("lines")) => {
                    let texts = |w: &str| {
                        let then =
                            Then::Window { eval: eval_id.to_string(), window: w.to_string() };
                        let Some(c) = client else { return Lines::Unread };
                        match c.read.get(&then).and_then(|t| t["text"].as_str()) {
                            Some(t) => Lines::Read(t.to_string()),
                            None if c.owes(&then) => Lines::Coming,
                            None => match c.refused.get(&then) {
                                Some(why) => Lines::Failed(why.clone()),
                                None => Lines::Unread,
                            },
                        }
                    };
                    lines_pane(project, eval_id, v, it, &texts)
                }
                (Some(it), more) => {
                    detail_pane(project, it, more == Some("reads"), props.foot.is_some())
                }
                (None, _) => match v.running() {
                    Some(p) => {
                        let judges = client.map(|c| c.judges(eval_id)).unwrap_or_default();
                        let job = client.and_then(|c| {
                            c.job(|j| j.kind == "readers" && j.on.eval.as_deref() == Some(eval_id))
                        });
                        progress_pane(project, p, &judges, job)
                    }
                    None => v.failed.as_ref().map_or_else(|| div().flex_1(), failed_pane),
                },
            };
            div()
                .self_stretch()
                .flex_1()
                .style("min-height", "0")
                .flex_row()
                .child(list_pane(v, &crumb, eval, picked.map(|i| i.key.as_str())))
                .child(right)
        }
    };
    let title = view.as_ref().map(|v| v.title.clone()).filter(|t| !t.is_empty());
    div()
        .layer("sheet EvalView")
        .flex_1()
        .self_stretch()
        .flex_col()
        .children(props.eval_head.map(|h| page_head(project, eval_id, title, h)))
        .children(props.note_failed.filter(|(of, _)| of == eval_id).map(|(_, (what, why))| {
            // A Seal that is recorded without the Git note it asked for.
            let mark = span("■").color(palette::AMBER);
            crate::ui::note_over("note failed", mark, what, why, SheetAct::NoteSeen)
        }))
        .child(panes.font_size(14).style("line-height", "21px"))
        .children(props.foot.clone())
}

/// What stands over the page: the work it read, and how its agent, the Eval
/// and the person's decision stand, each apart.
fn page_head(project: &Path, eval: &str, title: Option<String>, h: &Head) -> Element {
    let title = div()
        .self_stretch()
        .flex_row()
        .items_baseline()
        .gap(8)
        .children(title.map(|t| {
            div()
                .layer("eval title")
                .style("min-width", "0")
                .style("white-space", "nowrap")
                .style("overflow", "hidden")
                .style("text-overflow", "ellipsis")
                .font_size(16)
                .style("line-height", "24px")
                .font_weight(600)
                .text(t)
        }))
        .child(
            span(h.scope.clone())
                .layer("eval scope")
                .shrink_0()
                .font_size(12)
                .color(palette::MUTED),
        );
    let fact = |name: &str, said: Element| {
        div()
            .layer(format!("fact {name}"))
            .flex_row()
            .items_baseline()
            .gap(8)
            .font_size(12)
            .style("line-height", "18px")
            .child(span(word(name)).font_mono().font_size(10).font_weight(600).color(palette::DIM))
            .child(said)
    };
    let eval_said = if h.reading {
        span(format!("● {}", h.eval)).color(palette::TEAL)
    } else if h.failed {
        span(h.eval.clone()).color(palette::RED)
    } else {
        span(h.eval.clone())
    };
    let facts = div()
        .layer("eval facts")
        .flex_row()
        .gap(28)
        .children(h.agent.clone().map(|a| fact("eval.agent", span(a))))
        .child(fact("eval.eval", eval_said))
        .child(fact("eval.seal", span(h.seal.clone())));
    let seal = h.may_seal.then(|| {
        let act = SheetAct::Seal { project: project.to_path_buf(), eval: eval.to_string() };
        button("btn Seal", word("act.seal"), act, Tone::Plain, Size::Bar)
    });
    let undo = h.may_undo.then(|| {
        let act = SheetAct::Undo { project: project.to_path_buf(), eval: eval.to_string() };
        button("btn Undo", format!("{}…", word("offer.undo")), act, Tone::Plain, Size::Bar)
    });
    div()
        .layer("eval head")
        .self_stretch()
        .shrink_0()
        .flex_row()
        .items_start()
        .gap(16)
        .pad(14, 20)
        .border_bottom(palette::LINE)
        .child(div().flex_1().style("min-width", "0").flex_col().gap(4).child(title).child(facts))
        .children(seal)
        .children(undo)
}
